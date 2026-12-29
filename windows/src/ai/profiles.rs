//! Application-wide connection profiles. DPAPI binds a key to its owner, profile and endpoint.
use super::*;
use anyhow::{Context as _, ensure};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogButtonProps,
    form::{field, v_form},
    h_flex,
    input::Input,
    v_flex,
};
use send::Connection;

pub(super) fn secret(input: &[u8], binding: &str, protect: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    ensure!(
        !input.is_empty() && input.len() < 65536,
        "网关密钥长度无效。"
    );
    let blob = |data: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let source = blob(input);
    let entropy = blob(binding.as_bytes());
    let mut out = CRYPT_INTEGER_BLOB::default();
    // Windows borrows the two inputs for this call and returns a LocalAlloc buffer.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &source,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &source,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    ensure!(
        ok != 0 && !out.pbData.is_null(),
        "无法使用当前 Windows 账户处理此连接的密钥。"
    );
    // The DPAPI result remains valid until LocalFree, including on decrypt.
    let bytes = unsafe {
        let data = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let bytes = data.to_vec();
        data.fill(0);
        LocalFree(out.pbData.cast());
        bytes
    };
    Ok(bytes)
}
fn file() -> PathBuf {
    storage::home().join("ai/profiles.json")
}
pub(super) fn lock(name: &str, timeout: std::time::Duration) -> Result<std::fs::File> {
    let dir = storage::home().join("ai");
    std::fs::create_dir_all(&dir)?;
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(name))?;
    let start = std::time::Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(std::fs::TryLockError::WouldBlock) if start.elapsed() < timeout => {
                std::thread::sleep(std::time::Duration::from_millis(40))
            }
            Err(_) => anyhow::bail!("另一窗口正在更新该连接，请稍后重试。"),
        }
    }
}
pub(super) fn writer() -> Result<std::fs::File> {
    lock("profiles.lock", std::time::Duration::from_secs(3))
}
pub(super) fn store(data: &Value) -> Result<()> {
    storage::replace(&file(), &serde_json::to_vec_pretty(data)?)
}
pub(super) fn read() -> Result<Value> {
    let path = file();
    if !path.try_exists()? {
        return Ok(json!({"Profiles":[],"ActiveProfileId":null}));
    }
    let v: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut ids = HashSet::new();
    ensure!(
        v["Profiles"].is_array()
            && array(&v["Profiles"])
                .iter()
                .all(|p| !text(&p["Id"]).is_empty() && ids.insert(text(&p["Id"]))),
        "连接目录不完整，已保留原文件。"
    );
    Ok(v)
}
struct Edit {
    authorized: bool,
    description: String,
    profile: Value,
    name: Entity<InputState>,
    url: Entity<InputState>,
    key: Entity<InputState>,
    model: Entity<InputState>,
    effort: Entity<InputState>,
}
impl Edit {
    fn new(v: Value, w: &mut Window, cx: &mut App) -> Self {
        let mut input = |k: &str, placeholder: &str| {
            cx.new(|cx| {
                InputState::new(w, cx)
                    .default_value(text(&v[k]).to_string())
                    .placeholder(placeholder.to_string())
            })
        };
        let name = input("Name", "连接名称");
        let url = input("BaseUrl", "http://127.0.0.1:3425/v1");
        let model = input("Model", "模型 ID");
        let effort = input("ReasoningEffort", "留空使用服务端默认");
        let key = cx.new(|cx| {
            InputState::new(w, cx)
                .masked(true)
                .placeholder(if v["ProtectedKey"].is_null() {
                    "本机网关可留空"
                } else {
                    "留空保留已保存的密钥"
                })
        });
        Self {
            authorized: v["Kind"] == "chatgpt" && oauth::ready(&v),
            description: if v["Kind"] == "chatgpt" {
                oauth::description(&v)
            } else {
                String::new()
            },
            profile: v,
            name,
            url,
            key,
            model,
            effort,
        }
    }
    fn save(&self, cx: &App) -> Result<Value> {
        let mut v = self.profile.clone();
        let value = |e: &Entity<InputState>| e.read(cx).value().trim().to_owned();
        if v["Kind"] == "chatgpt" {
            v["Name"] = json!(value(&self.name));
            v["Model"] = json!(value(&self.model));
            v["ReasoningEffort"] = json!(value(&self.effort));
            ensure!(!text(&v["Name"]).is_empty(), "请输入连接名称。");
            return Ok(v);
        }
        ensure!(v["Kind"] == "magpie", "无法编辑此连接类型。");
        let (base, _) = Connection::address(&value(&self.url))?;
        let key = value(&self.key);
        if !key.is_empty() {
            let binding = format!("{}\n{}", text(&v["Id"]), base);
            v["ProtectedKey"] = json!(secret(key.as_bytes(), &binding, true)?);
        } else if !v["ProtectedKey"].is_null() {
            ensure!(v["BaseUrl"] == base, "更换地址后请重新输入密钥。")
        }
        v["BaseUrl"] = json!(base);
        v["Name"] = json!(value(&self.name));
        v["Model"] = json!(value(&self.model));
        v["ReasoningEffort"] = json!(value(&self.effort));
        ensure!(
            !text(&v["Name"]).is_empty() && !text(&v["Model"]).is_empty(),
            "请填写名称和默认模型。"
        );
        Connection::from_profile(&v)?;
        Ok(v)
    }
}
struct Pending {
    id: String,
    cancel: Option<oauth::Cancel>,
    editor: Option<Edit>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        if let Some(c) = &self.cancel {
            c.stop();
        }
    }
}
pub(super) struct Manager {
    pending: Option<Pending>,
    notice: String,
    parent: WeakEntity<Workspace>,
    data: Value,
    edit: Option<Edit>,
    error: String,
    p: Palette,
}
impl Manager {
    fn finish(&mut self, task: &str, result: Result<String>, cx: &mut Context<Self>) {
        if !self.pending.as_ref().is_some_and(|p| p.id == task) {
            return;
        }
        let mut done = self.pending.take().unwrap();
        let refreshed = read().and_then(|v| self.show_saved(v, cx));
        self.notice.clear();
        self.error.clear();
        match refreshed.and(result) {
            Ok(message) => self.notice = message,
            Err(e) => {
                if self.edit.is_none() {
                    self.error = format!("{e:#}");
                    self.edit = done.editor.take()
                } else {
                    self.notice = format!("ChatGPT 授权未完成。{e:#}");
                }
            }
        }
        cx.notify()
    }
    fn cancel(&mut self, cx: &mut Context<Self>) {
        if let Some(p) = &self.pending
            && let Some(c) = &p.cancel
        {
            if !c.stop() {
                return;
            }
            let task = p.id.clone();
            self.finish(&task, Err(anyhow::anyhow!("登录已取消。")), cx);
            self.error.clear();
            if self
                .edit
                .as_ref()
                .is_some_and(|e| e.profile["Kind"] != "chatgpt")
            {
                self.notice = "已取消 ChatGPT 登录".into()
            }
        }
    }
    fn start(&mut self, logout: bool, cx: &mut Context<Self>) -> Result<()> {
        ensure!(self.pending.is_none(), "请先取消或完成当前授权。");
        let edit = self.edit.as_ref().context("未选择连接。")?;
        let mut item = if logout {
            edit.profile.clone()
        } else {
            edit.save(cx)?
        };
        let mut next = self.data.clone();
        oauth::host(&mut next);
        if next != self.data {
            self.write(next, cx)?;
        }
        let host = text(&self.data["HostId"]).to_owned();
        let id = text(&item["Id"]).to_owned();
        if let Some(current) = array(&self.data["Profiles"]).iter().find(|p| p["Id"] == id) {
            ensure!(
                current["Kind"] == "chatgpt" && current["Registration"] == item["Registration"],
                "该连接已改变。"
            );
            item["ProtectedAccount"] = current["ProtectedAccount"].clone()
        }
        let task = uid();
        let cancel = oauth::Cancel::default();
        self.pending = Some(Pending {
            id: task.clone(),
            cancel: (!logout).then_some(cancel.clone()),
            editor: self.edit.take(),
        });
        self.error.clear();
        self.notice.clear();
        if logout {
            let work =
                cx.background_spawn(async move { oauth::logout(&id, text(&item["Registration"])) });
            cx.spawn(async move |this, cx| match work.await {
                Err(e) => {
                    let _ = this.update(cx, |m, cx| m.finish(&task, Err(e), cx));
                }
                Ok((_, revoke)) => {
                    let _ = this.update(cx, |m, cx| {
                        m.finish(&task, Ok("已清除本机登录，正在确认撤销授权…".into()), cx)
                    });
                    let message = cx.background_spawn(async move { revoke() }).await;
                    let _ = this.update(cx, |m, cx| {
                        if m.notice == "已清除本机登录，正在确认撤销授权…" {
                            m.notice = message;
                            cx.notify()
                        }
                    });
                }
            })
            .detach();
            cx.notify();
            return Ok(());
        }
        let (tx, rx) = futures_channel::oneshot::channel::<url::Url>();
        let worker = cx.background_spawn(async move {
            oauth::login(item, host, cancel, |url| {
                tx.send(url).map_err(|_| anyhow::anyhow!("登录已取消。"))
            })?;
            Ok("已登录 ChatGPT".to_owned())
        });
        cx.spawn(async move |this, cx| {
            if let Ok(url) = rx.await {
                let _ = this.update(cx, |m, cx| {
                    if m.pending.as_ref().is_some_and(|p| p.id == task) {
                        cx.open_url(url.as_str());
                    }
                });
            }
            let result = worker.await;
            let _ = this.update(cx, |m, cx| m.finish(&task, result, cx));
        })
        .detach();
        cx.notify();
        Ok(())
    }
    fn auth(&mut self, logout: bool, cx: &mut Context<Self>) {
        if let Err(e) = self.start(logout, cx) {
            self.error = format!("{e:#}");
            cx.notify()
        }
    }

    fn write(&mut self, mut next: Value, cx: &mut Context<Self>) -> Result<()> {
        let _lock = lock("profiles.lock", std::time::Duration::ZERO)?;
        let current = read()?;
        // A refresh doesn't edit the user's model, name or activation choices.
        let mut expected = self.data.clone();
        for p in array(&current["Profiles"])
            .iter()
            .filter(|p| p["Kind"] == "chatgpt")
        {
            for data in [&mut expected, &mut next] {
                if let Some(row) = data["Profiles"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|r| r["Id"] == p["Id"] && r["Registration"] == p["Registration"])
                {
                    row["ProtectedAccount"] = p["ProtectedAccount"].clone()
                }
            }
        }
        ensure!(
            current == expected,
            "连接列表已在其他窗口更新，请重新打开设置。"
        );
        Connection::active(&next)?;
        store(&next)?;
        drop(_lock);
        self.show_saved(next, cx)
    }
    fn show_saved(&mut self, next: Value, cx: &mut Context<Self>) -> Result<()> {
        let active = Connection::active(&next)?;
        self.data = next;
        self.parent.update(cx, |this, cx| {
            this.change_connection(active, cx);
            cx.notify()
        })?;
        Ok(())
    }
    fn apply(&mut self, action: impl FnOnce(&mut Value) -> Result<()>, cx: &mut Context<Self>) {
        let mut next = self.data.clone();
        match action(&mut next).and_then(|_| self.write(next, cx)) {
            Ok(()) => {
                self.error.clear();
                self.edit = None
            }
            Err(e) => self.error = format!("{e:#}"),
        }
        cx.notify()
    }
    fn prompt_delete(&self, id: String, w: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, _, _| {
            let this = this.clone();
            let id = id.clone();
            d.title("删除此连接？")
                .confirm()
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("删除")
                        .cancel_text("取消"),
                )
                .child("会话和草稿将保留。")
                .on_ok(move |_, _, cx| {
                    let _ = this.update(cx, |this, cx| {
                        this.apply(
                            |v| {
                                if v["ActiveProfileId"] == id {
                                    v["ActiveProfileId"] = Value::Null
                                }
                                v["Profiles"]
                                    .as_array_mut()
                                    .unwrap()
                                    .retain(|p| p["Id"] != id);
                                Ok(())
                            },
                            cx,
                        )
                    });
                    true
                })
        });
    }
}
impl Render for Manager {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let mut panel = v_flex().gap_3().w_full();
        if let Some(task) = &self.pending {
            let login = task.cancel.is_some();
            panel = panel.child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(if login {
                        "请在系统浏览器中选择 ChatGPT 账号和工作区。"
                    } else {
                        "正在退出 ChatGPT…"
                    }))
                    .when(login, |d| {
                        d.child(
                            Button::new("cancel-login")
                                .small()
                                .label("取消登录")
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                    }),
            );
        } else if !self.notice.is_empty() {
            panel = panel.child(div().text_color(p.muted).child(self.notice.clone()))
        }
        if let Some(e) = &self.edit {
            let oauth = e.profile["Kind"] == "chatgpt";
            let creating = oauth && e.profile["ProtectedAccount"].is_null();
            let authorized = e.authorized;
            let info = if creating {
                "在系统浏览器中选择 ChatGPT 账号和工作区。".into()
            } else if oauth {
                e.description.clone()
            } else {
                String::new()
            };
            if oauth {
                panel = panel.child(
                    v_flex()
                        .gap_2()
                        .child("ChatGPT OAuth")
                        .child(div().text_color(p.muted).child(info))
                        .when(!creating, |d| {
                            d.child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("new-grant")
                                            .small()
                                            .label(if authorized {
                                                "重新授权"
                                            } else {
                                                "登录 ChatGPT"
                                            })
                                            .on_click(
                                                cx.listener(|this, _, _, cx| this.auth(false, cx)),
                                            ),
                                    )
                                    .when(authorized, |r| {
                                        r.child(
                                            Button::new("logout")
                                                .small()
                                                .label("退出登录")
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.auth(true, cx)
                                                })),
                                        )
                                    }),
                            )
                        }),
                );
            }
            panel = panel
                .child(
                    v_form()
                        .child(field().label("名称").child(Input::new(&e.name)))
                        .when(!oauth, |form| {
                            form.child(field().label("Magpie 网关").child(Input::new(&e.url)))
                                .child(field().label("网关密钥").child(Input::new(&e.key)))
                        })
                        .child(field().label("默认模型").child(Input::new(&e.model)))
                        .child(field().label("默认推理强度").child(Input::new(&e.effort))),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .justify_end()
                        .child(Button::new("back").label("取消").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.edit = None;
                                this.error.clear();
                                cx.notify()
                            },
                        )))
                        .child(
                            Button::new("save")
                                .primary()
                                .label(if creating {
                                    "登录并保存"
                                } else {
                                    "保存"
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if creating {
                                        this.auth(false, cx);
                                        return;
                                    }
                                    let item = this.edit.as_ref().unwrap().save(cx);
                                    this.apply(
                                        |v| {
                                            let item = item?;
                                            let list = v["Profiles"]
                                                .as_array_mut()
                                                .context("连接列表损坏")?;
                                            if let Some(old) =
                                                list.iter_mut().find(|p| p["Id"] == item["Id"])
                                            {
                                                *old = item
                                            } else {
                                                list.push(item)
                                            }
                                            Ok(())
                                        },
                                        cx,
                                    )
                                })),
                        ),
                );
        } else {
            let mut list = v_flex()
                .id("profile-list")
                .max_h(px(340.))
                .overflow_y_scrollbar()
                .gap_1();
            for (idx, item) in array(&self.data["Profiles"]).iter().enumerate() {
                let active = item["Id"] == self.data["ActiveProfileId"];
                let id = text(&item["Id"]).to_owned();
                let delete = id.clone();
                let service = if item["Kind"] == "chatgpt" {
                    "ChatGPT"
                } else {
                    "Magpie"
                };
                list = list.child(
                    h_flex()
                        .gap_2()
                        .py_2()
                        .border_b_1()
                        .border_color(p.line)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_color(if active { p.accent } else { p.ink })
                                        .child(text(&item["Name"]).to_owned()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(12.))
                                        .text_color(p.muted)
                                        .child(format!("{service} · {}", text(&item["Model"]))),
                                ),
                        )
                        .child(
                            Button::new(("activate", idx))
                                .small()
                                .label(if active { "停用" } else { "激活" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply(
                                        |v| {
                                            v["ActiveProfileId"] =
                                                if active { Value::Null } else { json!(id) };
                                            Ok(())
                                        },
                                        cx,
                                    )
                                })),
                        )
                        .child(
                            Button::new(("edit", idx))
                                .small()
                                .ghost()
                                .label("编辑")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.edit =
                                        Some(Edit::new(this.data["Profiles"][idx].clone(), w, cx));
                                    cx.notify()
                                })),
                        )
                        .child(
                            Button::new(("delete", idx))
                                .small()
                                .ghost()
                                .label("删除")
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.prompt_delete(delete.clone(), w, cx)
                                })),
                        ),
                )
            }
            panel=panel.child(list).when(self.data["ActiveProfileId"].is_null(),|d|d.child(div().text_color(p.muted).child("当前没有激活的连接")))
                .child(h_flex().justify_end().gap_2()

                .child(Button::new("chatgpt").label("添加 ChatGPT").on_click(cx.listener(|this,_,w,cx|{
                    this.edit=Some(Edit::new(json!({"Id":uid(),"Kind":"chatgpt","Name":"ChatGPT"}),w,cx));cx.notify()
                })))
                .child(Button::new("add").primary().label("添加 Magpie").on_click(cx.listener(|this,_,w,cx|{
                    this.edit=Some(Edit::new(json!({"Id":uid(),"Kind":"magpie","Name":"Magpie","BaseUrl":"http://127.0.0.1:3425/v1"}),w,cx));cx.notify()
                }))));
        }
        panel.when(!self.error.is_empty(), |d| {
            d.child(div().text_color(p.error).child(self.error.clone()))
        })
    }
}
impl Workspace {
    pub fn load_profiles(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.ai.manager.is_some() {
            return Ok(());
        }
        let data = read()?;
        let parent = cx.weak_entity();
        let manager = cx.new(|_| Manager {
            data,
            pending: None,
            notice: String::new(),
            parent,
            p: self.p,
            error: String::new(),
            edit: None,
        });
        self.ai.manager = Some(manager);
        Ok(())
    }
    pub fn show_ai_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.load_profiles(cx)?;
        if !self.tabs.is_empty() {
            self.activate(Key::Settings, w, cx)
        }
        Ok(())
    }
    pub fn has_settings(&self) -> bool {
        self.ai.manager.is_some()
    }
    pub fn close_profiles(&mut self) {
        self.ai.manager = None
    }
    pub fn update_profile_palette(&self, cx: &mut App) {
        if let Some(m) = &self.ai.manager {
            m.update(cx, |m, cx| {
                m.p = self.p;
                cx.notify()
            })
        }
    }
    pub fn settings_view(&self, cx: &Context<Self>) -> Div {
        let welcome = self.tabs.is_empty();
        let panel = v_flex()
            .w_full()
            .max_w(px(536.))
            .p_4()
            .gap_4()
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("AI 设置"),
            )
            .child(self.ai.manager.as_ref().unwrap().clone());
        v_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(self.p.bg)
            .when(welcome, |d| {
                d.child(
                    h_flex().px_4().pt_3().child(
                        Button::new("return")
                            .ghost()
                            .label("← 返回欢迎页")
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.close_profiles();
                                w.focus(&this.focus, cx);
                                cx.notify()
                            })),
                    ),
                )
            })
            .child(
                v_flex()
                    .id("profile-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .items_center()
                    .child(panel),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn keys_are_not_reused_for_another_profile_or_endpoint() {
        let saved = secret(b"fixture", "one\nhttps://example.org/v1", true).unwrap();
        assert_eq!(
            secret(&saved, "one\nhttps://example.org/v1", false).unwrap(),
            b"fixture"
        );
        assert!(secret(&saved, "two\nhttps://example.org/v1", false).is_err());
        assert!(secret(&saved, "one\nhttps://example.net/v1", false).is_err());
        for url in [
            "http://example.org",
            "https://user@example.org/v1",
            "https://example.org/v1?key=no",
            "http://127.0.0.1:8888/v2",
        ] {
            assert!(Connection::address(url).is_err())
        }
        assert_eq!(
            Connection::address("http://127.0.0.1:3425/").unwrap(),
            ("http://127.0.0.1:3425/v1".into(), true)
        );
    }
}
