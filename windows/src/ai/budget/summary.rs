//! Split only between complete records unless a single record exceeds the
//! request budget. Bound concurrent requests and assemble in source order.
use super::*;
use futures_util::{StreamExt, TryStreamExt, stream};
use transport::Progress;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Stage {
    History,
    Work,
    Merge,
}
impl Stage {
    fn title(self) -> &'static str {
        match self {
            Self::History => "正在压缩较早会话",
            Self::Work => "正在压缩工作上下文",
            Self::Merge => "正在合并分段摘要",
        }
    }
    fn role(self) -> &'static str {
        match self {
            Self::History => "历史轮次",
            Self::Work => "此前工作，当前问题和引导另行保留",
            Self::Merge => "较早资料的分段摘要",
        }
    }
}
type Status = futures_channel::mpsc::UnboundedSender<String>;
async fn part(
    conn: &send::Connection,
    status: &Status,
    stage: Stage,
    n: usize,
    total: usize,
    data: String,
) -> Result<String> {
    let body = serde_json::to_vec(&json!({
        "model":conn.model,"reasoning":{"effort":"low"},"store":false,"stream":true,
        "instructions":include_str!("../../../../prompts/tasks/Summary.md").trim_end(),
        "input":[{"role":"user","content":format!("{}，第 {}/{total} 段，按原顺序整理。\n\n待合并记录：\n{data}",stage.role(),n+1)}]
    }))?;
    let (tx, mut rx) = futures_channel::mpsc::unbounded();
    let tx = transport::Stream::from(tx);
    let future = async {
        let result = transport::retry(conn, &body, &tx, false).await;
        drop(tx);
        result
    };
    let progress = async {
        while let Some(event) = rx.next().await {
            if let Progress::Status(s) = event
                && s.contains("重试")
            {
                let _ = status.unbounded_send(format!("{} · 第 {} 段 · {s}", stage.title(), n + 1));
            }
        }
    };
    let (result, _) = futures_util::future::join(future, progress).await;
    let response = result?;
    let mut note = String::new();
    for o in array(&response["output"]) {
        ensure!(o["type"] != "function_call", "上下文摘要不可调用工具。");
        if o["type"] == "message" && o["phase"] != "commentary" {
            for p in array(&o["content"]) {
                if p["type"] == "output_text" {
                    note.push_str(text(&p["text"]))
                }
            }
        }
    }
    let note = note.trim();
    ensure!(
        !note.is_empty() && note.encode_utf16().count() <= 20000,
        "上下文压缩未产生有效摘要，完整记录已保留。"
    );
    Ok(note.to_owned())
}
pub(super) async fn summarize(
    conn: &send::Connection,
    status: &Status,
    budget: &Budget,
    mut stage: Stage,
    mut records: Vec<String>,
) -> Result<String> {
    let target = (budget.limit / 6).clamp(1024, 20000);
    for _ in 0..6 {
        let chunks = textual::parts(records, budget.window, stage == Stage::Work);
        let total = chunks.len();
        ensure!(total != 0, "缺少可压缩的上下文。");
        let length = chunks
            .iter()
            .map(|s| s.encode_utf16().count())
            .sum::<usize>();
        let title = stage.title();
        let _ = status.unbounded_send(format!("{title}（{}/{total}）", usize::from(total == 1)));
        let completed = std::cell::Cell::new(0);
        let results = stream::iter(chunks.into_iter().enumerate())
            .map(|(n, data)| {
                let completed = &completed;
                async move {
                    let result = part(conn, status, stage, n, total, data).await?;
                    let count = completed.get() + 1;
                    completed.set(count);
                    if count < total {
                        let _ = status.unbounded_send(format!("{title}（已完成 {count}/{total}）"));
                    }
                    Ok::<_, anyhow::Error>(result)
                }
            })
            .buffered(2)
            .try_collect::<Vec<_>>()
            .await?;
        let note = results.join("\n\n");
        let size = note.encode_utf16().count();
        if size <= target && estimate(&note) <= target {
            return Ok(note);
        }
        ensure!(size < length, "分段摘要未能缩短上下文，完整记录已保留。");
        records = results;
        stage = Stage::Merge;
    }
    anyhow::bail!("多次合并后摘要仍超出预算，请缩小材料范围。")
}
