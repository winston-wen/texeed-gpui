//! Native OAuth authorization code flow. The port stays bound through the
//! exchange. Only a matching, single-use state may end an authorization.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature,
};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::Instant,
};
use url::Url;
const ISSUER: &str = "https://auth.openai.com";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const DYNAMIC: &str = "dynamic_agent_client";
fn random() -> Result<String> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| anyhow::anyhow!("无法生成登录随机数。"))?;
    Ok(B64.encode(bytes))
}
fn decode(s: &str) -> Result<Vec<u8>> {
    Ok(B64.decode(s)?)
}
fn identity(id: &str, client: &str, nonce: Option<&str>, jwks: &Value) -> Result<(String, String)> {
    let (data, sig) = id.rsplit_once('.').context("登录信息不完整。")?;
    let (h, claims) = data.split_once('.').context("缺少身份声明。")?;
    let head: Value = serde_json::from_slice(&decode(h)?)?;
    let kid = head["kid"]
        .as_str()
        .filter(|v| !v.is_empty())
        .context("缺少身份密钥编号。")?;
    let key = array(&jwks["keys"])
        .iter()
        .find(|key| key["kid"] == kid)
        .context("未找到身份密钥。")?;
    ensure!(
        (key["use"].is_null() || key["use"] == "sig")
            && (key["alg"].is_null() || key["alg"] == head["alg"])
            && head["crit"].is_null(),
        "密钥用途与签名不匹配。"
    );
    let sig = decode(sig)?;
    let verified = match (text(&head["alg"]), text(&key["kty"])) {
        ("RS256", "RSA") => signature::RsaPublicKeyComponents {
            n: decode(text(&key["n"]))?,
            e: decode(text(&key["e"]))?,
        }
        .verify(
            &signature::RSA_PKCS1_2048_8192_SHA256,
            data.as_bytes(),
            &sig,
        ),
        ("ES256", "EC") if key["crv"] == "P-256" => {
            let x = decode(text(&key["x"]))?;
            let y = decode(text(&key["y"]))?;
            ensure!(x.len() == 32 && y.len() == 32, "身份密钥格式不正确。");
            let point = [&[4u8][..], &x, &y].concat();
            signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, point)
                .verify(data.as_bytes(), &sig)
        }
        _ => anyhow::bail!("不支持的身份令牌类型。"),
    };
    ensure!(verified.is_ok(), "ChatGPT 身份验证失败。");
    let c: Value = serde_json::from_slice(&decode(claims)?)?;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    ensure!(
        c["iss"] == ISSUER
            && (c["aud"] == client || array(&c["aud"]).iter().any(|v| v == client))
            && c["exp"].as_i64().is_some_and(|t| t > now)
            && c["iat"].as_i64().is_some_and(|t| t <= now + 5)
            && (c.get("nbf").is_none() || c["nbf"].as_i64().is_some_and(|t| t <= now + 5))
            && nonce.is_none_or(|v| c["nonce"] == v)
            && !text(&c["sub"]).is_empty(),
        "ChatGPT 身份或有效期不匹配。"
    );
    let sub = text(&c["sub"]);
    Ok((sub.into(), c["email"].as_str().unwrap_or(sub).to_owned()))
}
fn receive(
    socket: &mut TcpStream,
    port: u16,
    state: &str,
) -> Result<Option<HashMap<String, String>>> {
    socket.set_read_timeout(Some(Duration::from_millis(500)))?;
    socket.set_write_timeout(Some(Duration::from_millis(500)))?;
    let start = Instant::now();
    let mut data = Vec::new();
    while data.len() < 16384 && start.elapsed() < Duration::from_secs(2) {
        let mut buf = [0u8; 1024];
        let n = socket.read(&mut buf)?;
        if n == 0 {
            return Ok(None);
        }
        data.extend_from_slice(&buf[..n]);
        if data.windows(4).any(|s| s == b"\r\n\r\n") {
            break;
        }
    }
    let mut query = HashMap::new();
    let valid = std::str::from_utf8(&data).ok().is_some_and(|s| {
        let mut lines = s.split("\r\n");
        let Some(raw) = lines
            .next()
            .and_then(|s| s.strip_prefix("GET /auth/callback?"))
            .and_then(|s| s.split_once(" HTTP/1."))
            .map(|p| p.0)
        else {
            return false;
        };
        let mut hosts = lines
            .take_while(|l| !l.is_empty())
            .filter_map(|l| l.split_once(':'))
            .filter(|(k, _)| k.eq_ignore_ascii_case("host"));
        if hosts
            .next()
            .is_none_or(|(_, h)| h.trim() != format!("127.0.0.1:{port}"))
            || hosts.next().is_some()
        {
            return false;
        }
        for (k, v) in url::form_urlencoded::parse(raw.as_bytes()) {
            if query.insert(k.into_owned(), v.into_owned()).is_some() {
                return false;
            }
        }
        query.get("state").is_some_and(|v| v == state)
    });
    let (status, msg) = if valid {
        ("200 OK", "授权结果已收到。请返回 TeXeed 查看登录结果。")
    } else {
        ("400 Bad Request", "Invalid callback.")
    };
    let _ = write!(
        socket,
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{msg}",
        msg.len()
    );
    Ok(valid.then_some(query))
}
struct Grant {
    listener: TcpListener,
    state: String,
    nonce: String,
    verifier: String,
    redirect: String,
    port: u16,
}
impl Grant {
    fn new() -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        Ok(Self {
            listener,
            state: random()?,
            nonce: random()?,
            verifier: random()?,
            port,
            redirect: format!("http://127.0.0.1:{port}/auth/callback"),
        })
    }
    fn authorize(&self, host: &str, previous: Option<&Account>) -> Result<Url> {
        let mut url = Url::parse(&format!("{ISSUER}/api/accounts/authorize"))?;
        let challenge = B64.encode(Sha256::digest(self.verifier.as_bytes()));
        url.query_pairs_mut().extend_pairs([
            ("client_id", previous.map_or(DYNAMIC, |a| &a.client)),
            ("ext_agent_host_id", host),
            ("response_type", "code"),
            ("redirect_uri", &self.redirect),
            ("scope", SCOPES),
            ("resource", RESOURCE),
            ("state", &self.state),
            ("nonce", &self.nonce),
            ("code_challenge_method", "S256"),
            ("code_challenge", &challenge),
        ]);
        if let Some(a) = previous {
            url.query_pairs_mut().append_pair("login_hint", &a.email);
        } else {
            url.query_pairs_mut()
                .append_pair("agent_name_hint", "TeXeed");
        }
        Ok(url)
    }
    fn wait(&self, previous: Option<&Account>, cancel: &Cancel) -> Result<(String, String)> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(300) {
            cancel.check()?;
            match self.listener.accept() {
                Ok((mut socket, _)) => {
                    let Ok(Some(mut fields)) = receive(&mut socket, self.port, &self.state) else {
                        continue;
                    };
                    ensure!(
                        !fields.contains_key("error"),
                        "ChatGPT 授权未完成，请重新登录。"
                    );
                    let client = fields
                        .remove("client_id")
                        .or_else(|| previous.map(|a| a.client.clone()))
                        .unwrap_or_default();
                    let code = fields.remove("code").unwrap_or_default();
                    ensure!(
                        !client.is_empty()
                            && client != DYNAMIC
                            && previous.is_none_or(|a| a.client == client)
                            && !code.is_empty(),
                        "登录回调缺少或不匹配客户端信息。"
                    );
                    return Ok((client, code));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(60))
                }
                Err(e) => return Err(e.into()),
            }
        }
        anyhow::bail!("登录已超时，请重新登录。")
    }
}
fn http() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()?)
}
fn json(r: reqwest::blocking::Response) -> Result<Value> {
    ensure!(
        r.status().is_success(),
        "ChatGPT 授权不可用（HTTP {}），请重新登录。",
        r.status().as_u16()
    );
    serde_json::from_reader(r.take(1024 * 1024))
        .map_err(|_| anyhow::anyhow!("授权服务返回了无效数据。"))
}
fn token(fields: &[(&str, &str)]) -> Result<Value> {
    json(
        http()?
            .post(format!("{ISSUER}/api/accounts/oauth/token"))
            .form(fields)
            .send()?,
    )
}
fn verify(id: &str, client: &str, nonce: Option<&str>) -> Result<(String, String)> {
    let keys = json(
        http()?
            .get(format!("{ISSUER}/.well-known/jwks.json"))
            .send()?,
    )?;
    identity(id, client, nonce, &keys).map_err(|_| anyhow::anyhow!("ChatGPT 身份验证失败。"))
}
pub(super) fn login(
    host: &str,
    previous: Option<&Account>,
    cancel: &Cancel,
    open: impl FnOnce(Url) -> Result<()>,
) -> Result<Account> {
    let grant = Grant::new()?;
    cancel.check()?;
    open(grant.authorize(host, previous)?)?;
    let (client, code) = grant.wait(previous, cancel)?;
    cancel.check()?;
    let data = token(&[
        ("grant_type", "authorization_code"),
        ("client_id", &client),
        ("code", &code),
        ("code_verifier", &grant.verifier),
        ("redirect_uri", &grant.redirect),
        ("resource", RESOURCE),
    ])?;
    cancel.check()?;
    let (sub, email) = verify(text(&data["id_token"]), &client, Some(&grant.nonce))?;
    ensure!(
        previous.is_none_or(|a| a.sub == sub),
        "返回的账号与所选账号不一致。"
    );
    let mut a = Account {
        client,
        sub,
        email,
        ..Default::default()
    };
    a.apply(&data)?;
    Ok(a)
}
pub(super) fn refresh(a: &mut Account) -> Result<()> {
    ensure!(!a.refresh.is_empty(), "登录已过期，请重新登录。");
    let data = token(&[
        ("grant_type", "refresh_token"),
        ("client_id", &a.client),
        ("refresh_token", &a.refresh),
        ("resource", RESOURCE),
    ])?;
    if let Some(id) = data["id_token"].as_str() {
        ensure!(
            verify(id, &a.client, None)?.0 == a.sub,
            "刷新账号不匹配，请重新登录。"
        )
    }
    a.apply(&data)
}
pub(super) fn revoke(a: &Account) -> Result<()> {
    ensure!(!a.refresh.is_empty(), "没有可撤销的刷新令牌。");
    let client = http()?;
    let config = json(
        client
            .get(format!("{ISSUER}/.well-known/openid-configuration"))
            .send()?,
    )?;
    let endpoint = Url::parse(text(&config["revocation_endpoint"]))?;
    ensure!(
        endpoint.origin() == Url::parse(ISSUER)?.origin()
            && endpoint.username().is_empty()
            && endpoint.password().is_none(),
        "无效的撤销端点。"
    );
    for n in 0..2 {
        if n != 0 {
            std::thread::sleep(Duration::from_millis(500))
        }
        if client
            .post(endpoint.clone())
            .form(&[
                ("token", &a.refresh[..]),
                ("token_type_hint", "refresh_token"),
                ("client_id", &a.client[..]),
            ])
            .send()?
            .status()
            .is_success()
        {
            return Ok(());
        }
    }
    anyhow::bail!("未能确认撤销。")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;
    #[::core::prelude::v1::test]
    fn callback_uses_bound_port_pkce_and_rejects_wrong_state() -> Result<()> {
        let grant = Grant::new()?;
        let url = grant.authorize("urn:uuid:example", None)?;
        let q = url.query_pairs().collect::<HashMap<_, _>>();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(
            q["code_challenge"],
            B64.encode(Sha256::digest(grant.verifier.as_bytes()))
        );
        assert!(!url.as_str().contains(&grant.verifier));
        let state = grant.state.clone();
        let port = grant.port;
        let server = std::thread::spawn(move || grant.wait(None, &Cancel::default()));
        for (query, status) in [
            ("state=mismatch".to_owned(), "400"),
            (format!("state={state}&state=x"), "400"),
            (format!("state={state}&client_id=test&code=ok"), "200"),
        ] {
            let mut socket = TcpStream::connect(("127.0.0.1", port))?;
            socket.set_read_timeout(Some(Duration::from_secs(2)))?;
            write!(
                socket,
                "GET /auth/callback?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n"
            )?;
            let mut response = String::new();
            socket.read_to_string(&mut response)?;
            assert!(response.starts_with(&format!("HTTP/1.1 {status}")));
            assert!(!response.contains(&state))
        }
        assert_eq!(
            server.join().unwrap()?,
            ("test".to_owned(), "ok".to_owned())
        );
        let c = Cancel::default();
        c.stop();
        assert!(Grant::new()?.wait(None, &c).is_err());
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn verify_signed_identity_scope_and_token_rotation() -> Result<()> {
        let rng = SystemRandom::new();
        let algo = &signature::ECDSA_P256_SHA256_FIXED_SIGNING;
        let key = signature::EcdsaKeyPair::generate_pkcs8(algo, &rng).unwrap();
        let pair = signature::EcdsaKeyPair::from_pkcs8(algo, key.as_ref(), &rng).unwrap();
        let p = pair.public_key().as_ref();
        let keys = json!({"keys":[{"kid":"local","kty":"EC","crv":"P-256","x":B64.encode(&p[1..33]),"y":B64.encode(&p[33..])}]});
        let issue = |exp: i64| {
            let h = B64.encode(r#"{"kid":"local","alg":"ES256"}"#);
            let claims=B64.encode(json!({"sub":"fixture","aud":["abc","xyz"],"exp":exp,"iat":1,"iss":ISSUER,"nonce":"value"}).to_string());
            let input = format!("{h}.{claims}");
            let signature = pair.sign(&rng, input.as_bytes()).unwrap();
            format!("{input}.{}", B64.encode(signature.as_ref()))
        };
        let id = issue(time::OffsetDateTime::now_utc().unix_timestamp() + 3600);
        assert_eq!(identity(&id, "abc", Some("value"), &keys)?.0, "fixture");
        assert!(identity(&id, "xyz", None, &keys).is_ok());
        assert!(identity(&id, "abc", Some("other"), &keys).is_err());
        assert!(identity(&id, "other", None, &keys).is_err());
        assert!(identity(&issue(1), "abc", None, &keys).is_err());
        let mut account = Account::default();
        let mut response = json!({"expires_in":3600,"access_token":"fake","refresh_token":"first"});
        assert!(account.apply(&response).is_err());
        response["scope"] = json!(SCOPES);
        account.apply(&response)?;
        account.apply(&json!({"access_token":"second","expires_in":3600}))?;
        assert_eq!(account.refresh, "first");
        account.apply(&json!({"access_token":"third","refresh_token":"new","expires_in":3600}))?;
        assert_eq!(account.refresh, "new");
        Ok(())
    }
}
