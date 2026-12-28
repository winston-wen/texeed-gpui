//! The workspace only holds the registration identity. Resolve a fresh bearer
//! for each HTTP attempt and refuse changes to the active registration.
mod protocol;
use super::*;
use anyhow::{Context as _, ensure};
use std::{
    fs::File,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
pub(super) const RESOURCE: &str = "https://api.openai.com/v1";
#[derive(Default, Clone)]
pub(super) struct Cancel(Arc<AtomicU8>);
impl Cancel {
    pub fn stop(&self) -> bool {
        self.0
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    fn commit(&self) -> Result<()> {
        ensure!(
            self.0
                .compare_exchange(0, 2, Ordering::AcqRel, Ordering::Acquire)
                .is_ok(),
            "登录已取消。"
        );
        Ok(())
    }
    fn check(&self) -> Result<()> {
        ensure!(self.0.load(Ordering::Acquire) == 0, "登录已取消。");
        Ok(())
    }
}
#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Account {
    sub: String,
    email: String,
    client: String,
    access: String,
    refresh: String,
    scope: String,
    expires: i64,
}
impl Account {
    fn apply(&mut self, data: &Value) -> Result<()> {
        let scope = data["scope"].as_str().unwrap_or(&self.scope);
        ensure!(
            scope
                .split_ascii_whitespace()
                .any(|s| s == "chatgpt.tokens.use.direct"),
            "未授权使用 ChatGPT 额度，请重新授权。"
        );
        ensure!(
            data.get("token_type").is_none()
                || text(&data["token_type"]).eq_ignore_ascii_case("Bearer"),
            "不支持的登录令牌类型。"
        );
        let access = text(&data["access_token"]);
        ensure!(
            !access.is_empty() && access.bytes().all(|b| b.is_ascii_graphic()),
            "缺少有效的登录凭据。"
        );
        let seconds = data["expires_in"]
            .as_f64()
            .filter(|s| *s >= 1.0 && s.is_finite())
            .context("缺少令牌有效期。")?;
        let expires = time::OffsetDateTime::now_utc()
            .unix_timestamp()
            .checked_add(seconds as i64)
            .context("有效期超出范围。")?;
        self.expires = expires;
        self.scope = scope.to_owned();
        self.access = access.to_owned();
        if let Some(refresh) = data["refresh_token"].as_str() {
            self.refresh = refresh.into()
        }
        Ok(())
    }
    fn binding(p: &Value) -> String {
        format!(
            "TeXeed ChatGPT\n{}\n{}\n{RESOURCE}",
            text(&p["Id"]),
            text(&p["Registration"])
        )
    }
    fn read(p: &Value) -> Result<Self> {
        ensure!(
            p["Kind"] == "chatgpt" && !text(&p["Registration"]).is_empty(),
            "请登录 ChatGPT。"
        );
        let bytes: Vec<u8> = serde_json::from_value(p["ProtectedAccount"].clone())?;
        Ok(serde_json::from_slice(&profiles::secret(
            &bytes,
            &Self::binding(p),
            false,
        )?)?)
    }
    fn store(&self, p: &mut Value) -> Result<()> {
        p["ProtectedAccount"] = json!(profiles::secret(
            &serde_json::to_vec(self)?,
            &Self::binding(p),
            true
        )?);
        Ok(())
    }
}
pub(super) fn ready(p: &Value) -> bool {
    Account::read(p).is_ok_and(|a| !a.access.is_empty())
}
pub(super) fn description(p: &Value) -> String {
    match Account::read(p) {
        Ok(a) if !a.access.is_empty() => format!("已登录 {}", a.email),
        _ => "尚未登录 ChatGPT".into(),
    }
}
fn registration_lock(id: &str) -> Result<File> {
    // Competition with another process is limited to this registration.
    let name = format!("account-{}.lock", marks::revision(id));
    profiles::lock(&name, Duration::from_secs(65))
}
fn profile<'a>(data: &'a Value, id: &str) -> Option<&'a Value> {
    array(&data["Profiles"]).iter().find(|p| p["Id"] == id)
}
fn active(data: &Value, id: &str, registration: &str) -> Result<Account> {
    let p = profile(data, id).context("连接已删除。")?;
    ensure!(
        data["ActiveProfileId"] == id && p["Registration"] == registration,
        "连接账号已改变，本次提交已停止。"
    );
    let a = Account::read(p)?;
    ensure!(!a.access.is_empty(), "请重新登录 ChatGPT。");
    Ok(a)
}
pub(super) fn bearer(id: &str, registration: &str) -> Result<String> {
    let valid = |a: &Account| a.expires > time::OffsetDateTime::now_utc().unix_timestamp() + 120;
    let a = active(&profiles::read()?, id, registration)?;
    if valid(&a) {
        return Ok(a.access);
    }
    let _gate = registration_lock(id)?;
    let mut a = active(&profiles::read()?, id, registration)?;
    if valid(&a) {
        return Ok(a.access);
    }
    let old = a.refresh.clone();
    protocol::refresh(&mut a)?;
    let _file = profiles::writer()?;
    let mut data = profiles::read()?;
    let p = data["Profiles"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["Id"] == id)
        .context("连接已删除。")?;
    ensure!(
        p["Registration"] == registration && Account::read(p)?.refresh == old,
        "刷新期间该连接的授权已改变。"
    );
    a.store(p)?;
    profiles::store(&data)?;
    ensure!(
        data["ActiveProfileId"] == id,
        "已切换连接，本次提交已停止。"
    );
    Ok(a.access)
}
pub(super) fn host(data: &mut Value) {
    if text(&data["HostId"]).is_empty() {
        data["HostId"] = json!(format!("urn:uuid:{}", uuid::Uuid::new_v4()))
    }
}
pub(super) fn login(
    item: Value,
    host: String,
    cancel: Cancel,
    open: impl FnOnce(url::Url) -> Result<()>,
) -> Result<Value> {
    let id = text(&item["Id"]);
    let previous = if item["ProtectedAccount"].is_null() {
        None
    } else {
        Some(Account::read(&item)?)
    };
    let a = protocol::login(&host, previous.as_ref(), &cancel, open)?;
    cancel.check()?;
    let _gate = registration_lock(id)?;
    let _file = profiles::writer()?;
    cancel.check()?;
    let mut data = profiles::read()?;
    ensure!(data["HostId"] == host, "注册信息已改变，请重试。");
    let mut saved = item.clone();
    saved["Registration"] = json!(uid());
    a.store(&mut saved)?;
    let list = data["Profiles"].as_array_mut().unwrap();
    if let Some(p) = list.iter_mut().find(|p| p["Id"] == id) {
        ensure!(
            p["Kind"] == "chatgpt" && p["ProtectedAccount"] == item["ProtectedAccount"],
            "该连接的授权已改变。"
        );
        p["Registration"] = saved["Registration"].take();
        p["ProtectedAccount"] = saved["ProtectedAccount"].take();
    } else {
        ensure!(previous.is_none(), "该连接已删除。");
        list.push(saved)
    }
    cancel.commit()?;
    profiles::store(&data)?;
    Ok(data)
}
pub(super) fn logout(
    id: &str,
    registration: &str,
) -> Result<(Value, impl FnOnce() -> String + Send + use<>)> {
    let _gate = registration_lock(id)?;
    let _file = profiles::writer()?;
    let mut data = profiles::read()?;
    let p = data["Profiles"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["Id"] == id)
        .context("连接已删除。")?;
    ensure!(p["Registration"] == registration, "该连接的授权已改变。");
    let mut a = Account::read(p)?;
    let old = std::mem::take(&mut a.refresh);
    a.access.clear();
    p["Registration"] = json!(uid());
    a.store(p)?;
    if data["ActiveProfileId"] == id {
        data["ActiveProfileId"] = Value::Null
    }
    profiles::store(&data)?;
    a.refresh = old;
    Ok((data, move || {
        if protocol::revoke(&a).is_ok() {
            "已退出 ChatGPT".to_owned()
        } else {
            "已清除本机登录，未能确认远端撤销。可在 ChatGPT 设置中断开 TeXeed。".to_owned()
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn account_isolation_and_sign_out() -> Result<()> {
        // Never direct a credential test at the interactive user's settings.
        if std::env::var_os("TEXEED_OAUTH_CHILD").is_none() {
            let tmp = tempfile::tempdir()?;
            let result = std::process::Command::new(std::env::current_exe()?)
                .env("TEXEED_GPUI_HOME", tmp.path())
                .env("TEXEED_OAUTH_CHILD", "1")
                .args([
                    "--exact",
                    "ai::oauth::tests::account_isolation_and_sign_out",
                    "--nocapture",
                ])
                .output()?;
            ensure!(
                result.status.success()
                    && String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "子进程失败。{}",
                String::from_utf8_lossy(&result.stderr)
            );
            return Ok(());
        }
        ensure!(
            std::env::var_os("TEXEED_GPUI_HOME").is_some() && !storage::home().join("ai").exists(),
            "需要独立测试目录。"
        );
        let a = Account {
            sub: "fixture".into(),
            access: "fake-bearer".into(),
            refresh: "fake-refresh".into(),
            expires: i64::MAX,
            ..Default::default()
        };
        let mut p = json!({"Id":"a","Kind":"chatgpt","Name":"A","Registration":"reg"});
        a.store(&mut p)?;
        assert!(!p.to_string().contains("fake-bearer"));
        assert!(!p.to_string().contains("fake-refresh"));
        let mut other = p.clone();
        other["Id"] = json!("b");
        assert!(Account::read(&other).is_err());
        a.store(&mut other)?;
        let mut v = json!({"Profiles":[p,other],"ActiveProfileId":"a"});
        host(&mut v);
        let lock = profiles::writer()?;
        assert!(profiles::lock("profiles.lock", Duration::ZERO).is_err());
        profiles::store(&v)?;
        drop(lock);
        let before = send::Connection::read()?.unwrap();
        assert_eq!(before.endpoint()?.1, "fake-bearer");
        v["ActiveProfileId"] = json!("b");
        profiles::store(&v)?;
        assert!(before.endpoint().is_err());
        let after = send::Connection::read()?.unwrap();
        let (saved, _) = logout("a", "reg")?;
        assert_eq!(saved["ActiveProfileId"], "b");
        assert!(!ready(&saved["Profiles"][0]));
        assert_eq!(after.endpoint()?.1, "fake-bearer");
        let (saved, _) = logout("b", "reg")?;
        assert!(saved["ActiveProfileId"].is_null());
        assert!(after.endpoint().is_err());
        Ok(())
    }
}
