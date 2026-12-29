//! Persistent process records are separate from the editable final segments.
//! Expansion is view state and must not rewrite a saved answer or its drafts.
use super::*;
use gpui_component::scroll::ScrollableElement as _;
mod tools;
use anyhow::{Context as _, ensure};
use gpui_component::{h_flex, v_flex};
pub(super) use tools::Call;

pub(super) struct Details {
    lines: std::rc::Rc<[SharedString]>,
    scroll: ListState,
}
impl Details {
    fn new(segment: &Value) -> Self {
        let data = text(&segment["Details"]).trim();
        let lines: std::rc::Rc<[SharedString]> = if data == text(&segment["Text"]).trim() {
            Default::default()
        } else {
            data.lines()
                .map(|s| SharedString::from(s.to_owned()))
                .collect()
        };
        Self {
            scroll: ListState::new(lines.len(), ListAlignment::Top, px(120.)),
            lines,
        }
    }
    fn row(line: usize, t: SharedString) -> Div {
        div()
            .flex()
            .w_full()
            .gap_2()
            .child(
                div()
                    .w(px(32.))
                    .flex_shrink_0()
                    .text_right()
                    .child((line + 1).to_string()),
            )
            .child(div().flex_1().min_w_0().child(t))
    }
    fn content(&self) -> AnyElement {
        let lines = self.lines.clone();
        if lines.len() <= 9 {
            v_flex()
                .w_full()
                .children(
                    lines
                        .iter()
                        .cloned()
                        .enumerate()
                        .map(|(n, t)| Self::row(n, t)),
                )
                .into_any_element()
        } else {
            list(self.scroll.clone(), move |n, _, _| {
                Self::row(n, lines[n].clone()).into_any_element()
            })
            .w_full()
            .h(px(184.))
            .flex_shrink_0()
            .into_any_element()
        }
    }
}
pub(super) fn interrupt(turn: &mut Value) {
    if let Some(segments) = turn["Segments"].as_array_mut() {
        for s in segments {
            if s["Kind"] == "activity"
                && text(&s["Id"]).starts_with("math-proofread-")
                && text(&s["Text"]).starts_with("正在校对公式")
            {
                s["Text"] = json!("公式校对未完成");
            } else if s["Kind"] == "activity"
                && text(&s["Id"]).starts_with("tool-")
                && s["Details"] == "等待执行结果…"
            {
                s["Details"] = s["Text"].clone();
                s["Text"] = json!("已中止，未收到执行结果");
            }
        }
    }
}
fn stamp(when: &Value, sent: &Value) -> String {
    let Some(t) = store::instant(text(when)) else {
        return String::new();
    };
    let Some(start) = store::instant(text(sent)) else {
        return folding::stamp(when);
    };
    if t.offset() != start.offset() {
        return folding::stamp(when);
    }
    let days = (t.date() - start.date()).whole_days();
    let prefix = if days == 0 {
        String::new()
    } else {
        format!("{days:+}d ")
    };
    format!(
        "{prefix}{:02}:{:02}:{:02}",
        t.hour(),
        t.minute(),
        t.second()
    )
}
fn visible(s: &Value) -> bool {
    s["Kind"] == "activity"
        && !text(&s["Id"]).starts_with("request-state-")
        && !matches!(
            text(&s["Text"]),
            "已连接 AI" | "正在连接 AI" | "正在准备请求" | ""
        )
}
pub(super) fn record(
    ws: &mut Workspace,
    i: usize,
    token: &str,
    label: &str,
    details: &str,
    cx: &mut Context<Workspace>,
) -> Result<()> {
    update(ws, i, token, uid(), (label, details), cx)
}
pub(super) fn update(
    ws: &mut Workspace,
    i: usize,
    token: &str,
    id: String,
    (label, details): (&str, &str),
    cx: &mut Context<Workspace>,
) -> Result<()> {
    let chat = ws.ai.chats.get_mut(&i).context("会话已关闭")?;
    let (n, _) = chat
        .pending
        .as_ref()
        .filter(|(_, t)| t == token)
        .context("任务已结束")?;
    let b = ws.ai.book.as_mut().context("项目已关闭")?;
    let t = &mut b.edit_turns(i)[*n];
    if t["Segments"].is_null() {
        t["Segments"] = json!([])
    }
    let list = t["Segments"].as_array_mut().context("缺少会话片段")?;
    ensure!(list.len() < 10000, "当前轮次的过程记录过多。");
    if let Some((k, old)) = list
        .iter_mut()
        .enumerate()
        .find(|(_, s)| s["Id"] == id && s["Kind"] == "activity")
    {
        old["Text"] = json!(label);
        old["CreatedAt"] = json!(now());
        if !details.is_empty() {
            old["Details"] = json!(details)
        }
        if let Some(current) = chat.details.get_mut(&(*n, k)) {
            *current = Details::new(old);
        }
    } else {
        list.push(
            json!({"Id":id,"CreatedAt":now(),"Kind":"activity","Text":label,"Details":details}),
        );
    }
    let ix = folding::visible(&chat.viewport.items, *n);
    chat.viewport.list.remeasure_items(ix..ix + 1);
    ws.save_chat_later(cx);
    cx.notify();
    Ok(())
}
impl Workspace {
    pub(super) fn process_row(
        &self,
        i: usize,
        n: usize,
        turn: &Value,
        cursor: &mut usize,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let mut rows = None;
        let p = self.p;
        let chat = &self.ai.chats[&i];
        let segments = array(&turn["Segments"]);
        let start = *cursor;
        let mut end = start;
        while end < segments.len() {
            let s = &segments[end];
            if !matches!(text(&s["Kind"]), "activity" | "status")
                && s["Id"] != "request"
                && !text(&s["Id"]).starts_with("request-state-")
            {
                break;
            }
            end += 1;
        }
        *cursor = (end + 1).min(segments.len());
        let entries = segments[start..end]
            .iter()
            .enumerate()
            .map(|(k, s)| (start + k, s))
            .filter(|(_, s)| visible(s) && s["Id"] != "request");
        let summary = |(_, s): &(usize, &Value)| text(&s["Id"]).starts_with("math-proofread");
        for (k, s) in entries
            .clone()
            .filter(|e| !summary(e))
            .chain(entries.filter(summary))
        {
            let expanded = chat.details.get(&(n, k));
            let label = text(&s["Text"]);

            let mut item = v_flex().w_full().gap_1().child(
                h_flex()
                    .id(("activity", k))
                    .min_h(px(turn::META))
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .hover(move |d| d.text_color(p.ink))
                    .child(
                        div()
                            .w(px(13.))
                            .child(if expanded.is_some() { "⌄" } else { "›" }),
                    )
                    .child(div().flex_1().min_w_0().child(label.to_owned()))
                    .on_click(cx.listener(move |ws, _, _, cx| {
                        let Some(chat) = ws.ai.chats.get_mut(&i) else {
                            return;
                        };
                        if chat.details.remove(&(n, k)).is_none()
                            && let Some(s) = ws
                                .ai
                                .book
                                .as_ref()
                                .and_then(|b| b.turns(i).get(n))
                                .and_then(|turn| turn["Segments"].get(k))
                        {
                            chat.details.insert((n, k), Details::new(s));
                        }
                        let ix = folding::visible(&chat.viewport.items, n);
                        chat.viewport.list.remeasure_items(ix..ix + 1);
                        cx.notify();
                    })),
            );
            if let Some(details) = expanded {
                let body = v_flex()
                    .id(("details", k))
                    .ml(px(6.))
                    .border_l_1()
                    .border_color(p.line)
                    .pl(px(10.))
                    .max_h(px(208.))
                    .overflow_y_scrollbar()
                    .id(("activity-scroll", k))
                    .child(stamp(&s["CreatedAt"], &turn["SentAt"]));
                let body = body.child(details.content());
                item = item.child(body);
            }
            rows = Some(
                rows.unwrap_or_else(|| {
                    v_flex()
                        .w_full()
                        .text_size(px(13.))
                        .line_height(px(turn::META))
                        .text_color(p.muted)
                })
                .child(item),
            );
        }
        rows
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn process_clock_keeps_offset_and_day() {
        let sent = json!("2026-12-28T23:59:59+08:00");
        assert_eq!(
            stamp(&json!("2026-12-29T00:00:01+08:00"), &sent),
            "+1d 00:00:01"
        );
        assert_eq!(
            stamp(&json!("2026-12-28T16:00:01Z"), &sent),
            "2026-12-28 (+0) 16:00:01"
        );
        assert!(!visible(&json!({"Kind":"activity","Text":"正在连接 AI"})));
    }
}
