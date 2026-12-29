//! The retry boundary is one Responses request. Tool results live in the
//! caller's conversation input, outside this loop.
use super::*;
use anyhow::{Context as _, ensure};
use futures_channel::{mpsc::UnboundedSender, oneshot};
use futures_util::future::{Either, select};
use std::{collections::BTreeMap, time::Duration};

pub(super) enum Progress {
    Status(String),
    Delta(String),
    Reset,
}
pub(super) struct Stream {
    sender: UnboundedSender<Progress>,
    journal: Option<store::Journal>,
}
impl From<UnboundedSender<Progress>> for Stream {
    fn from(sender: UnboundedSender<Progress>) -> Self {
        Self {
            sender,
            journal: None,
        }
    }
}
impl Stream {
    pub(super) fn tracked(
        sender: UnboundedSender<Progress>,
        journal: Option<store::Journal>,
    ) -> Self {
        Self { sender, journal }
    }
    fn send(&self, p: Progress) {
        if let Some(j) = &self.journal {
            match &p {
                Progress::Reset => j.record(None),
                Progress::Delta(s) => j.record(Some(s)),
                Progress::Status(_) => (),
            }
        }
        let _ = self.sender.unbounded_send(p);
    }
}
const MAX_EVENT: usize = 8_000_000;
const MAX_TEXT: usize = 200_000;

#[derive(Debug)]
enum Retry {
    Network,
    Service,
}
impl std::fmt::Display for Retry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Network => "网络连接中断",
            Self::Service => "服务暂时不可用",
        })
    }
}
impl std::error::Error for Retry {}
fn failure(status: Option<u16>, v: &Value) -> anyhow::Error {
    let error = if v["error"].is_object() {
        &v["error"]
    } else if v["response"]["error"].is_object() {
        &v["response"]["error"]
    } else {
        v
    };
    if matches!(status, Some(408 | 425 | 500 | 502 | 503 | 504))
        || matches!(
            text(&error["code"]),
            "server_is_overloaded" | "server_error" | "temporarily_unavailable"
        )
    {
        return Retry::Service.into();
    }
    // Gateways sometimes echo request headers. Never display raw error bodies.
    let hint = match (status, text(&error["code"])) {
        (Some(401 | 403), _) => "请核对连接凭据或权限。",
        (_, "context_length_exceeded") => {
            "本次问题与附件的内容可能超过模型窗口，请减少附件或分批处理。"
        }
        _ => "本次问题已保留，可在排除原因后重试。",
    };
    let label = status.map_or_else(String::new, |code| format!(" · HTTP {code}"));
    anyhow::anyhow!("AI 请求未完成{label}。{hint}")
}
fn delay(attempt: u32) -> u64 {
    (1u64 << attempt.min(5)).min(30)
}
fn status(out: &Stream, s: impl Into<String>) {
    out.send(Progress::Status(s.into()));
}

#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    data: Vec<u8>,
    items: BTreeMap<u64, Value>,
    units: usize,
}
impl Decoder {
    fn feed(&mut self, bytes: &[u8], out: &Stream) -> Result<Option<Value>> {
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            ensure!(
                self.line.len() + part.len() <= MAX_EVENT,
                "AI 响应行超过大小限制。"
            );
            self.line.extend_from_slice(part);
            if !part.ends_with(b"\n") {
                continue;
            }
            self.line.pop();
            if self.line.last() == Some(&b'\r') {
                self.line.pop();
            }
            if self.line.is_empty() {
                if !self.data.is_empty() {
                    let raw = std::mem::take(&mut self.data);
                    if std::str::from_utf8(&raw)?.trim() == "[DONE]" {
                        return Err(Retry::Network.into());
                    }
                    let v: Value = serde_json::from_slice(&raw).context("AI 响应事件格式错误。")?;
                    if let Some(result) = self.event(v, out)? {
                        return Ok(Some(result));
                    }
                }
            } else if let Some(data) = self.line.strip_prefix(b"data:") {
                ensure!(
                    self.data.len() + data.len() < MAX_EVENT,
                    "AI 响应事件超过大小限制。"
                );
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
                self.data.push(b'\n');
            }
            self.line.clear();
        }
        Ok(None)
    }
    fn event(&mut self, mut v: Value, out: &Stream) -> Result<Option<Value>> {
        match text(&v["type"]) {
            "response.output_text.delta" => {
                let delta = text(&v["delta"]);
                if delta.is_empty() {
                    return Ok(None);
                }
                if self.units == 0 {
                    status(out, "正在生成回答")
                }
                self.units += delta.encode_utf16().count();
                ensure!(self.units <= MAX_TEXT, "AI 回答超过 20 万字符。");
                out.send(Progress::Delta(delta.to_owned()));
            }
            "response.output_item.done" => {
                if let Some(n) = v["output_index"].as_u64() {
                    self.items.insert(n, v["item"].take());
                }
            }
            "response.failed" | "response.incomplete" | "error" => return Err(failure(None, &v)),
            "response.completed" => {
                let mut response = v["response"].take();
                ensure!(response.is_object(), "AI 完成事件缺少响应。");
                if !self.items.is_empty() {
                    let mut parts = std::mem::take(&mut self.items);
                    for (index, item) in array(&response["output"]).iter().enumerate() {
                        let key = parts
                            .iter()
                            .find(|(_, old)| {
                                ["id", "call_id"].iter().any(|field| {
                                    item[*field].as_str().is_some_and(|id| !id.is_empty())
                                        && item[*field] == old[*field]
                                })
                            })
                            .map_or(index as u64, |(n, _)| *n);
                        parts.insert(key, item.clone());
                    }
                    response["output"] = Value::Array(parts.into_values().collect());
                }
                return Ok(Some(response));
            }
            _ => (),
        }
        Ok(None)
    }
}
async fn request(
    client: &reqwest::Client,
    url: &str,
    key: &str,
    payload: &[u8],
    out: &Stream,
) -> Result<Value> {
    let mut response = client
        .post(url)
        .bearer_auth(key)
        .header("Content-Type", "application/json")
        .body(payload.to_vec())
        .send()
        .await?;
    let code = response.status();
    if matches!(code.as_u16(), 408 | 425 | 500 | 502 | 503 | 504) {
        return Err(Retry::Service.into());
    }
    let events = code.is_success()
        && response
            .headers()
            .get("content-type")
            .is_some_and(|v| v.as_bytes().starts_with(b"text/event-stream"));
    let mut decoder = Decoder::default();
    let mut whole = vec![];
    while let Some(chunk) = response.chunk().await? {
        if events {
            if let Some(result) = decoder.feed(&chunk, out)? {
                return Ok(result);
            }
        } else {
            ensure!(
                whole.len() + chunk.len() <= MAX_EVENT,
                "AI 响应超过大小限制。"
            );
            whole.extend_from_slice(&chunk);
        }
    }
    if events {
        return Err(Retry::Network.into());
    }
    if !code.is_success() {
        return Err(failure(
            Some(code.as_u16()),
            &serde_json::from_slice(&whole).unwrap_or(Value::Null),
        ));
    }
    let v: Value = serde_json::from_slice(&whole).map_err(|e| {
        if e.is_eof() {
            anyhow::Error::new(Retry::Network)
        } else {
            e.into()
        }
    })?;
    if matches!(text(&v["status"]), "failed" | "incomplete") || !v["error"].is_null() {
        return Err(failure(None, &v));
    }
    Ok(v)
}
pub(super) async fn retry(
    connection: &send::Connection,
    body: &[u8],
    out: &Stream,
    guidance: bool,
) -> Result<Value> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(120))
        .build()?;
    let mut attempt = 0;
    loop {
        if attempt == 0 {
            status(out, "等待 AI 响应")
        } else {
            status(out, format!("正在重试 · 第 {attempt} 次"))
        }
        let target = connection.clone();
        let (url, key) = tokio::task::spawn_blocking(move || target.endpoint()).await??;
        let error = match request(&client, &url, &key, body, out).await {
            Ok(v) => return Ok(v),
            Err(e) => e,
        };
        let reason = if let Some(reason) = error.downcast_ref::<Retry>() {
            reason
        } else if error
            .downcast_ref::<reqwest::Error>()
            .is_some_and(|e| !e.is_builder())
        {
            &Retry::Network
        } else {
            return Err(error);
        };
        if guidance {
            anyhow::bail!("引导请求的处理状态不明，请检查会话后再决定是否重试。")
        }
        let seconds = delay(attempt);
        attempt = attempt.saturating_add(1);
        out.send(Progress::Reset);
        for left in (1..=seconds).rev() {
            status(out, format!("{reason}，{left} 秒后重试 · 第 {attempt} 次"));
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}
pub(super) fn run(
    connection: &send::Connection,
    payload: Value,
    out: Stream,
    cancel: oneshot::Receiver<()>,
    guidance: bool,
) -> Result<Value> {
    let body = serde_json::to_vec(&payload)?;
    drop(payload);
    // Dropping the HTTP future interrupts connect, response reads and retry sleeps.
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let work = Box::pin(async {
            let request = Box::pin(retry(connection, &body, &out, guidance));
            if let Some(journal) = &out.journal {
                match select(request, Box::pin(journal.save_changes())).await {
                    Either::Left((v, _)) => v,
                    Either::Right(((), request)) => request.await,
                }
            } else {
                request.await
            }
        });
        match select(cancel, work).await {
            Either::Left(_) => anyhow::bail!("任务已结束"),
            Either::Right((v, _)) => v,
        }
    })
}

pub(super) fn bounded(connection: &send::Connection, payload: Value) -> Result<Value> {
    let (out, _) = futures_channel::mpsc::unbounded();
    let body = serde_json::to_vec(&payload)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        tokio::time::timeout(
            Duration::from_secs(120),
            retry(connection, &body, &out.into(), false),
        )
        .await
        .context("AI 修正行内公式超时。")?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn fragmented_multiline_utf8_and_done_items() -> Result<()> {
        let (tx, mut rx) = futures_channel::mpsc::unbounded();
        let tx = Stream::from(tx);
        let mut decoder = Decoder::default();
        let bytes = ": ping\r\ndata: {\"type\":\"response.output_text.delta\",\r\ndata: \"delta\":\"行🧭\"}\r\n\r\ndata: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"message\",\"id\":\"msg\"}}\n\ndata: {\"type\":\"response.output_item.done\",\"output_index\":1,\"item\":{\"type\":\"function_call\",\"call_id\":\"one\"}}\n\ndata: {\"type\":\"response.completed\",\"response\":{\"output\":[{\"type\":\"function_call\",\"call_id\":\"one\",\"arguments\":\"{}\"}]}}\n\n";
        let mut result = None;
        for byte in bytes.as_bytes() {
            result = decoder.feed(&[*byte], &tx)?
        }
        assert!(matches!(rx.try_recv(), Ok(Progress::Status(_))));
        assert!(matches!(rx.try_recv(),Ok(Progress::Delta(s)) if s=="行🧭"));
        let out = result.unwrap();
        assert_eq!(out["output"][0]["id"], "msg");
        assert_eq!(out["output"][1]["arguments"], "{}");
        assert_eq!(array(&out["output"]).len(), 2);
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn retry_classification_and_bounded_delay() {
        assert_eq!(
            (0..9).map(delay).collect::<Vec<_>>(),
            [1, 2, 4, 8, 16, 30, 30, 30, 30]
        );
        for code in [408, 425, 500, 502, 503, 504] {
            assert!(failure(Some(code), &Value::Null).is::<Retry>());
        }
        for code in [400, 401, 403, 404, 429] {
            let result = failure(Some(code), &json!({"error":{"message":"Bearer SECRET"}}));
            assert!(!result.is::<Retry>());
            assert!(!result.to_string().contains("SECRET"));
        }
        assert!(
            failure(Some(429), &json!({"error":{"code":"server_is_overloaded"}})).is::<Retry>()
        );
        assert!(
            failure(
                None,
                &json!({"response":{"error":{"code":"temporarily_unavailable"}}})
            )
            .is::<Retry>()
        );
    }
}
