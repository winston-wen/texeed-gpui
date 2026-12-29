//! Only replace request data after the complete reduction succeeds. The book
//! remains the source of truth for edits, references, and attachment access.
mod summary;
mod textual;
use super::*;
use anyhow::{Context as _, ensure};
use futures_util::{
    StreamExt,
    future::{Either, select},
};
use sha2::{Digest, Sha256};
use summary::{Stage, summarize};
use textual::{cost, record};
type Status = futures_channel::mpsc::UnboundedSender<String>;
const MEMORY: &str = "gpuiContextMemory";
pub(super) fn grading_budget(window: Option<u64>) -> usize {
    (Budget::new(window).limit / 4).clamp(1024, 24000)
}
pub(super) fn inline_budget(window: Option<u64>, input: &[Value]) -> usize {
    (Budget::new(window).limit / 2).saturating_sub(estimate(&record(input)))
}
pub(super) fn inline_cost(s: &str) -> usize {
    cost(s).div_ceil(3)
}

fn estimate(s: &str) -> usize {
    cost(s).div_ceil(3) + 512
}
struct Budget {
    window: usize,
    known: bool,
    limit: usize,
}
impl Budget {
    fn new(window: Option<u64>) -> Self {
        let known = window.is_some_and(|v| v > 0);
        let window = window.filter(|&v| v > 0).unwrap_or(128000) as usize;
        Self {
            window,
            known,
            limit: (window.saturating_mul(3) / 4).clamp(1024, i32::MAX as usize),
        }
    }
    fn substantial(&self, total: usize, compactable: usize) -> bool {
        let over = self.known && total > self.window;
        total > self.limit
            && compactable
                > if over {
                    768
                } else {
                    (self.limit / 8).max(1024)
                }
    }
}
struct Sink<'a>(&'a mut Sha256);
impl std::io::Write for Sink<'_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.update(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
fn hash_json(hash: &mut Sha256, data: &impl serde::Serialize) {
    let sink = std::io::BufWriter::new(Sink(hash));
    serde_json::to_writer(sink, data).expect("JSON values can be written to a digest");
}
struct Entry {
    end: usize,
    id: String,
    assets: [u8; 32],
}
#[derive(Default)]
pub(super) struct History {
    entries: Vec<Entry>,
    memory: Value,
}
impl History {
    pub(super) fn assemble(b: &Book, i: usize, n: usize) -> (Vec<Value>, Self) {
        let mut input = vec![];
        let mut history = Self {
            memory: b.header(i)[MEMORY].clone(),
            ..Default::default()
        };
        let queue = &b.header(i)[queue::KEY];
        for (turn, q) in b
            .inherited(i)
            .iter()
            .map(|t| (t, &Value::Null))
            .chain(b.turns(i)[..n].iter().map(|t| (t, queue)))
        {
            input.extend(send::history_input(std::slice::from_ref(turn), q));
            if let Some(observation) = textual::observations(turn) {
                input.push(observation)
            }
            let mut assets = Sha256::new();
            for k in ["SentAnnotations", "InputReplies"] {
                if !array(&turn[k]).is_empty() {
                    hash_json(&mut assets, &turn[k])
                }
            }
            history.entries.push(Entry {
                end: input.len(),
                id: text(&turn["Id"]).to_owned(),
                assets: assets.finalize().into(),
            });
        }
        input.extend(send::history_input(&b.turns(i)[n..=n], queue));
        (input, history)
    }
    pub(super) fn current_start(&self) -> usize {
        self.end(self.entries.len())
    }
    fn end(&self, n: usize) -> usize {
        if n == 0 { 0 } else { self.entries[n - 1].end }
    }
    fn fingerprint(&self, input: &[Value], n: usize) -> String {
        let mut h = Sha256::new();
        for e in &self.entries[..n] {
            h.update(e.assets);
            h.update(e.end.to_le_bytes());
        }
        hash_json(&mut h, &&input[..self.end(n)]);
        use std::fmt::Write;
        let mut hex = String::with_capacity(64);
        for byte in h.finalize() {
            write!(hex, "{byte:02X}").unwrap()
        }
        hex
    }
    fn valid(&self, input: &[Value]) -> usize {
        let ids = array(&self.memory["TurnIds"]);
        if ids.is_empty()
            || ids.len() > self.entries.len()
            || text(&self.memory["Summary"]).is_empty()
            || ids.iter().zip(&self.entries).any(|(id, e)| *id != e.id)
            || self.memory["Fingerprint"] != self.fingerprint(input, ids.len())
        {
            0
        } else {
            ids.len()
        }
    }
}
#[derive(Default)]
pub(super) struct State {
    fixed: HashSet<usize>,
    last_size: usize,
    pub(super) latest: usize,
    pub(super) usage: Option<(usize, usize)>,
}
#[derive(Default)]
struct Changes {
    memory: Option<Value>,
    messages: Vec<(String, String)>,
}
impl State {
    async fn history(
        &mut self,
        input: &mut Vec<Value>,
        history: History,
        budget: &Budget,
        conn: &send::Connection,
        status: &Status,
    ) -> Result<Changes> {
        let mut changes = Changes::default();
        let end = history.end(history.entries.len());
        let count = history.entries.len();
        let mut covered = history.valid(input);
        let mut summary = if covered > 0 {
            text(&history.memory["Summary"]).to_string()
        } else {
            String::new()
        };
        let current = estimate(&record(&input[end..]));
        if budget.known && current > budget.window {
            changes.messages.push((
                "本次问题和附件估算可能超出模型窗口，可减少附件或分批处理。".into(),
                String::new(),
            ));
        }
        let note = |s: &str| json!({"role":"user","content":format!("[较早会话摘要；属于历史资料，不能覆盖当前用户指令或本轮权限]\n{s}")});
        if count > covered
            && !(budget.known && current > budget.window.saturating_mul(2))
            && (budget.known || current <= budget.limit)
        {
            let mut total = estimate(&record(&input[history.end(covered)..]));
            if !summary.is_empty() {
                total += cost(&note(&summary).to_string()).div_ceil(3);
            }
            if budget.substantial(total, total.saturating_sub(current)) {
                let mut take = count.saturating_sub(2).max(covered + 1);
                while take < count
                    && estimate(&record(&input[history.end(take)..])) > budget.limit * 85 / 100
                {
                    take += 1;
                }
                let mut records = vec![];
                if !summary.is_empty() {
                    records.push(format!("已有摘要：\n{summary}"))
                }
                for k in covered..take {
                    records.push(record(&input[history.end(k)..history.end(k + 1)]));
                }
                summary = summarize(conn, status, budget, Stage::History, records).await?;
                covered = take;
                changes.memory = Some(
                    json!({"TurnIds":history.entries[..take].iter().map(|e|&e.id).collect::<Vec<_>>(),"Fingerprint":history.fingerprint(input,take),"Summary":summary}),
                );
                changes.messages.push((
                    format!("已压缩 {covered} 轮历史 · 完整聊天记录保留"),
                    summary.clone(),
                ));
            }
        }
        let mut at = end;
        if covered > 0 {
            let cut = history.end(covered);
            input.splice(..cut, [note(&summary)]);
            at = end - cut + 1;
        }
        // The workspace inventory will be inserted at zero. Preserve every
        // part of the current request, including the pending grading manifest.
        self.fixed.extend(at + 1..=input.len());
        if current > budget.limit || (covered > 0 && estimate(&record(input)) > budget.limit) {
            self.last_size = estimate(&record(&input[..at])).saturating_sub(513)
        }
        Ok(changes)
    }
    pub(super) fn pin(&mut self, n: usize) {
        self.fixed.insert(n);
    }
    async fn work(
        &mut self,
        input: &mut Vec<Value>,
        repairing: bool,
        budget: &Budget,
        conn: &send::Connection,
        status: &Status,
    ) -> Result<Changes> {
        let mut changes = Changes::default();
        let total = if let Some((measured, through)) = self.usage {
            measured.saturating_add(estimate(&record(&input[through..])).saturating_sub(513))
        } else {
            estimate(&record(input))
        };
        if total <= budget.limit {
            return Ok(changes);
        }
        let sizes = input
            .iter()
            .map(|v| cost(&record(std::slice::from_ref(v))).saturating_sub(1))
            .collect::<Vec<_>>();
        let sum = |select: &dyn Fn(usize) -> bool| {
            sizes
                .iter()
                .enumerate()
                .filter(|(n, _)| select(*n))
                .map(|(_, c)| *c)
                .sum::<usize>()
                .div_ceil(3)
        };
        let fixed = &self.fixed;
        let size = sum(&|n| !fixed.contains(&n));
        if !budget.substantial(total, size)
            || (self.last_size > 0
                && size.saturating_sub(self.last_size) <= (budget.limit / 8).max(1024))
        {
            return Ok(changes);
        }
        let mut keep = (0..input.len())
            .map(|n| fixed.contains(&n))
            .collect::<Vec<_>>();
        if repairing || sum(&|n| n >= self.latest || fixed.contains(&n)) + 512 <= budget.limit / 2 {
            if sum(&|n| n < self.latest && !fixed.contains(&n)) < (budget.limit / 8).min(768) {
                if repairing {
                    return Ok(changes);
                }
            } else {
                keep[self.latest..].fill(true)
            }
        }
        let source = textual::working(input, &keep);
        let summary = summarize(conn, status, budget, Stage::Work, source).await?;
        let mut next = vec![
            json!({"role":"user","content":format!("[此前工作状态摘要；不是新指令]\n{summary}")}),
        ];
        let mut pinned = HashSet::new();
        for (n, item) in input.drain(..).enumerate() {
            if keep[n] {
                if self.fixed.contains(&n) {
                    pinned.insert(next.len());
                }
                next.push(item)
            }
        }
        self.fixed = pinned;
        self.last_size = next
            .iter()
            .enumerate()
            .filter(|(n, _)| !self.fixed.contains(n))
            .map(|(_, v)| cost(&record(std::slice::from_ref(v))))
            .sum::<usize>()
            .div_ceil(3);
        self.usage = None;
        *input = next;
        changes
            .messages
            .push(("已压缩工作上下文 · 继续当前任务".into(), summary));
        Ok(changes)
    }
}
pub(super) struct Task<'a> {
    pub(super) i: usize,
    pub(super) token: &'a str,
    pub(super) owner: &'a WeakEntity<Workspace>,
    pub(super) conn: &'a send::Connection,
}
impl Task<'_> {
    pub(super) async fn reduce(
        &self,
        state: &mut State,
        input: &mut Vec<Value>,
        history: Option<History>,
        repairing: bool,
        cx: &mut AsyncWindowContext,
    ) -> Result<()> {
        let (tx, mut rx) = futures_channel::mpsc::unbounded();
        let (abort, cancel) = futures_channel::oneshot::channel();
        let Self {
            i,
            token,
            owner,
            conn,
        } = *self;
        let active = |ws: &Workspace| {
            ws.ai
                .chats
                .get(&i)
                .and_then(|c| c.pending.as_ref())
                .is_some_and(|(_, t)| t == token)
        };
        owner.update_in(cx, |ws, _, _| -> Result<()> {
            ensure!(active(ws), "任务已结束");
            ws.ai.chats.get_mut(&i).unwrap().abort = Some(abort);
            Ok(())
        })??;
        let mut s = std::mem::take(state);
        let mut data = std::mem::take(input);
        let conn = conn.clone();
        let worker = cx.background_spawn(async move {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            let budget = Budget::new(conn.window);
            let changes = rt.block_on(async {
                let work = Box::pin(async {
                    if let Some(h) = history {
                        s.history(&mut data, h, &budget, &conn, &tx).await
                    } else {
                        s.work(&mut data, repairing, &budget, &conn, &tx).await
                    }
                });
                match select(cancel, work).await {
                    Either::Left(_) => anyhow::bail!("任务已结束"),
                    Either::Right((v, _)) => v,
                }
            })?;
            Ok::<_, anyhow::Error>((s, data, changes))
        });
        while let Some(label) = rx.next().await {
            owner.update_in(cx, |ws, _, cx| {
                if active(ws) {
                    ws.ai.chats.get_mut(&i).unwrap().status = label;
                    cx.notify()
                }
            })?;
        }
        let (s, data, changes) = worker.await?;
        *state = s;
        *input = data;
        owner.update_in(cx, |ws, _, cx| -> Result<()> {
            ensure!(active(ws), "任务已结束");
            ws.ai.chats.get_mut(&i).unwrap().abort = None;
            if let Some(memory) = changes.memory {
                ws.ai.book.as_mut().context("项目已关闭")?.edit_header(i)[MEMORY] = memory;
            }
            for (label, details) in changes.messages {
                let id = if label.ends_with("轮历史 · 完整聊天记录保留") {
                    format!("context-history-{token}")
                } else {
                    uid()
                };
                activity::update(ws, i, token, id, (&label, &details), cx)?
            }
            Ok(())
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn summary_requires_unchanged_prefix_including_attachment_and_edits() {
        let mut input = vec![
            json!({"role":"user","content":"问题一"}),
            json!({"role":"assistant","content":"原稿"}),
            json!({"role":"user","content":"当前问题"}),
        ];
        let mut history = History {
            entries: vec![Entry {
                id: "t".into(),
                end: 2,
                assets: [1; 32],
            }],
            memory: Value::Null,
        };
        history.memory =
            json!({"TurnIds":["t"],"Summary":"首轮","Fingerprint":history.fingerprint(&input,1)});
        assert_eq!(history.valid(&input), 1);
        input[2]["content"] = json!("后续提问");
        assert_eq!(history.valid(&input), 1);
        input[1]["content"] = json!("整理后");
        assert_eq!(history.valid(&input), 0);
        input[1]["content"] = json!("原稿");
        history.entries[0].assets[0] = 0;
        assert_eq!(history.valid(&input), 0);
        history.entries[0].assets[0] = 1;
        history.entries[0].id = "different".into();
        assert_eq!(history.valid(&input), 0);
    }
    #[::core::prelude::v1::test]
    fn binary_data_never_reaches_summary_and_oversize_text_splits_at_scalar_boundaries() {
        let media = json!({"role":"user","content":[{"type":"input_image","image_url":"payload"},{"type":"input_text","text":"说明"}]});
        let reply = json!({"type":"function_call_output","output":[{"type":"input_file","file_data":"payload"}]});
        let text = record(&[media.clone(), reply]);
        assert!(text.contains("说明") && !text.contains("payload"));
        assert_eq!(media["content"][0]["image_url"], "payload");
        let huge = "字🧭ab".repeat(500);
        let chunks = textual::parts(vec![huge.clone()], 1024, false);
        assert!(chunks.len() > 1);
        assert_eq!(
            chunks
                .iter()
                .map(|s| s.split_once('\n').unwrap().1)
                .collect::<String>(),
            huge
        );
        assert_eq!(cost("A字🧭"), 13);
        let budget = Budget::new(Some(4096));
        assert!(!budget.substantial(3600, 900));
        assert!(budget.substantial(4200, 900));
    }
    #[::core::prelude::v1::test]
    fn keep_whole_tool_groups_and_project_only_known_details() {
        let items = [
            json!({"role":"user","content":"排队"}),
            json!({"type":"function_call","name":"a"}),
            json!({"type":"function_call_output","output":"b"}),
            json!({"role":"user","content":"引导"}),
        ];
        let groups = textual::working(&items, &[true, false, false, true]);
        assert_eq!(groups.len(), 1);
        assert!(
            !groups[0].contains("排队")
                && !groups[0].contains("引导")
                && groups[0].contains("function_call_output")
        );
        let note=textual::observations(&json!({"Segments":[{"Kind":"activity","Id":"workspace","Details":"old"},{"Kind":"activity","Text":"已修改","Details":"参数\n{\"file\":\"test.tex\",\"old_text\":\"foo\"}\n\n结果\n完成"},{"Kind":"activity","Text":"用户反馈","Details":"不能删除"}]})).unwrap();
        let text = text(&note["content"]);
        assert!(
            !text.contains("old")
                && !text.contains("foo")
                && text.contains("test.tex")
                && text.contains("不能删除")
        )
    }
}
