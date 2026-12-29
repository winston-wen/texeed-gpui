use super::*;
use anyhow::{Context as _, ensure};
use gpui_component::scroll::ScrollableElement as _;

pub(super) const KEY: &str = "__texeed_followups_v1";

pub(super) fn pending(m: &Value) -> bool {
    m["Kind"] == "queue" && m["State"] == "pending"
}
pub(super) fn visible(q: &Value) -> impl Iterator<Item = &Value> {
    array(&q["Items"])
        .iter()
        .filter(|m| m["State"] != "accepted")
}
fn checked(q: &Value) -> Result<Value> {
    if q.is_null() {
        return Ok(json!({"Version":1,"Paused":false,"Items":[]}));
    }
    let mut ids = std::collections::HashSet::new();
    ensure!(
        q["Version"] == 1
            && q["Items"].is_array()
            && array(&q["Items"]).iter().all(|m| {
                let id = text(&m["Id"]);
                !id.trim().is_empty()
                    && ids.insert(id)
                    && m["Prompt"].is_string()
                    && m["Kind"].is_string()
                    && m["State"].is_string()
                    && m["Entries"].is_array()
                    && array(&m["Entries"]).iter().all(Value::is_object)
            }),
        "排队数据格式不受支持或存在重复消息。"
    );
    Ok(q.clone())
}
pub(super) fn pause_for_upload(q: &mut Value, added: bool) -> Result<Option<&'static str>> {
    if !visible(q).any(pending) {
        return Ok(None);
    }
    checked(q)?;
    let reason = if added {
        "表单附件已添加，已有排队消息不包含新附件，请检查后决定是否继续。"
    } else {
        "表单附件未能添加，请检查后决定是否继续排队。"
    };
    pause(q, reason);
    Ok(Some(reason))
}
pub(super) fn pause_for_answers(q: &mut Value) -> Result<bool> {
    if q["Paused"] == true || !visible(q).any(pending) {
        return Ok(false);
    }
    checked(q)?;
    pause(q, "题目已解锁，请填写后决定是否继续排队。");
    Ok(true)
}
fn pause(q: &mut Value, reason: &str) {
    q["Paused"] = json!(true);
    q["PauseReason"] = json!(reason)
}
pub(super) fn interrupted(q: &mut Value, turns: &[Value], reason: &str) {
    let mut problem = None;
    let Some(items) = q["Items"].as_array_mut() else {
        return;
    };
    items.retain_mut(|m| {
        if m["State"] == "dispatching" {
            if m["Kind"] == "queue" && !text(&m["DispatchTurnId"]).is_empty() {
                let mut matches = turns.iter().filter(|t| t["Id"] == m["DispatchTurnId"]);
                if let Some(t) = matches.next()
                    && matches.next().is_none()
                {
                    if t["Incomplete"] == true {
                        problem = Some("上一轮未完成，排队已暂停。")
                    }
                    return false;
                }
            }
            m["State"] = json!("unknown");
            problem = Some("上次发送结果未知，请确认后再重试。");
        } else if m["Kind"] == "steer" && m["State"] == "pending" {
            m["State"] = json!("failed");
            problem = Some("原轮次已结束，引导尚未发送。");
        } else {
            return true;
        }
        m["Error"] = json!(problem);
        true
    });
    if let Some(msg) = problem {
        pause(q, msg)
    } else if q["Paused"] != true && visible(q).any(pending) {
        pause(q, reason)
    }
}
pub(super) fn restore(book: &mut Book, i: usize) {
    let old = &book.header(i)[KEY];
    if old.is_null() {
        return;
    }
    if let Ok(mut q) = checked(old) {
        interrupted(&mut q, book.turns(i), "队列已恢复，请选择是否继续发送。");
        if q != *old {
            book.edit_header(i)[KEY] = q
        }
    }
}
pub(super) fn next(q: &Value) -> Option<&Value> {
    if q["Paused"] == true || visible(q).any(|m| !pending(m)) {
        return None;
    }
    visible(q).next()
}
fn reorder(items: &mut Vec<Value>, id: &str, target: &str, after: bool) -> Result<()> {
    let find = |id: &str| {
        items
            .iter()
            .position(|m| pending(m) && m["Id"] == id)
            .context("消息已交接。")
    };
    let a = find(id)?;
    let b = find(target)?;
    if a == b {
        return Ok(());
    }
    let dst = b + usize::from(after) - usize::from(a < b);
    ensure!(
        items[a.min(dst)..=a.max(dst)]
            .iter()
            .all(|m| pending(m) || m["State"] == "accepted"),
        "无法跨过正在处理的消息。"
    );
    let m = items.remove(a);
    items.insert(dst, m);
    Ok(())
}

fn enqueue(
    header: &mut Value,
    q: &mut Value,
    turns: &[Value],
    guidance: bool,
    target: Option<&Value>,
    source: Option<String>,
) -> Result<()> {
    let (entries, kept) = attachments::take_selected(header, turns, None)?;
    let m = json!({"Id":uid(),"Kind":if guidance{"steer"}else{"queue"},"Prompt":text(&header["Draft"]).trim(),"Entries":entries,"ActiveSource":source,"State":"pending","TargetTurnId":target.filter(|_|guidance),"CreatedAt":now()});
    validate(&m)?;
    q["Items"].as_array_mut().unwrap().push(m);
    header["Draft"] = json!("");
    header["Entries"] = Value::Array(kept);
    Ok(())
}
pub(super) enum Action {
    Add(bool),
    Delete,
    Retry,
    Edit(String),
    Convert,
    Move(String, bool),
    Step(bool),
    Resume,
}
fn apply(q: &mut Value, id: &str, action: Action, target: Option<&Value>) -> Result<()> {
    let items = q["Items"].as_array_mut().unwrap();
    match action {
        Action::Resume => {
            q["Paused"] = json!(false);
            q["PauseReason"] = Value::Null;
        }
        Action::Move(t, after) => reorder(items, id, &t, after)?,
        Action::Step(down) => {
            let mut iter = items
                .iter()
                .filter(|m| m["State"] != "accepted")
                .map(|m| text(&m["Id"]));
            let t = if down {
                iter.find(|s| *s == id);
                iter.next()
            } else {
                iter.rev().skip_while(|s| *s != id).nth(1)
            };
            if let Some(t) = t.map(String::from) {
                reorder(items, id, &t, down)?
            }
        }
        _ => {
            let at = items
                .iter()
                .position(|m| m["Id"] == id)
                .context("消息已交接。")?;
            let m = &mut items[at];
            match action {
                Action::Delete
                    if !matches!(text(&m["State"]), "accepted" | "dispatching")
                        && !(m["Kind"] == "steer" && m["State"] == "pending") =>
                {
                    items.remove(at);
                }
                Action::Retry if matches!(text(&m["State"]), "failed" | "unknown") => {
                    m["Kind"] = json!("queue");
                    m["State"] = json!("pending");
                    for k in ["TargetTurnId", "DispatchTurnId", "Error"] {
                        m[k] = Value::Null
                    }
                }
                Action::Edit(s) if pending(m) => {
                    ensure!(
                        !s.trim().is_empty() || !array(&m["Entries"]).is_empty(),
                        "消息不能为空。"
                    );
                    m["Prompt"] = json!(s)
                }
                Action::Convert if pending(m) => {
                    m["TargetTurnId"] = target.context("原轮次已结束。")?.clone();
                    m["Kind"] = json!("steer")
                }
                _ => anyhow::bail!("消息状态已变化。"),
            }
        }
    }
    if visible(q).next().is_none() {
        q["Paused"] = json!(false);
        q["PauseReason"] = Value::Null
    }
    Ok(())
}
fn write(book: &mut Book, i: usize, header: Value) -> Result<()> {
    let old = std::mem::replace(book.edit_header(i), header);
    if let Err(e) = book.save() {
        *book.edit_header(i) = old;
        return Err(e);
    }
    Ok(())
}
pub(super) fn suspend(book: &mut Book, i: usize, reason: &str) {
    let old = &book.header(i)[KEY];
    if old.is_null() {
        return;
    }
    if let Ok(mut q) = checked(old) {
        interrupted(&mut q, &[], reason);
        if q != *old {
            book.edit_header(i)[KEY] = q
        }
    }
}
pub(super) fn steering(q: &Value, target: &Value) -> bool {
    visible(q)
        .any(|m| m["Kind"] == "steer" && m["State"] == "pending" && m["TargetTurnId"] == *target)
}
pub(super) fn handoff(book: &mut Book, i: usize, n: usize) -> Result<Vec<Value>> {
    let target = &book.turns(i)[n]["Id"];
    if !steering(&book.header(i)[KEY], target) {
        return Ok(vec![]);
    }
    let mut header = book.header(i).clone();
    let mut additions = vec![];
    for m in header[KEY]["Items"].as_array_mut().unwrap() {
        if m["State"] == "pending" && m["Kind"] == "steer" && m["TargetTurnId"] == *target {
            validate(m)?;
            m["State"] = json!("dispatching");
            m["DispatchTurnId"] = target.clone();
            additions.push(m.clone())
        }
    }
    write(book, i, header)?;
    Ok(additions)
}
pub(super) fn accept(book: &mut Book, i: usize, batch: &[Value]) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut h = book.header(i).clone();
    for sent in batch {
        let m = h[KEY]["Items"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|m| **m == *sent)
            .context("引导状态已变化。")?;
        m["State"] = json!("accepted")
    }
    write(book, i, h)
}
pub(super) fn validate(m: &Value) -> Result<()> {
    let entries = array(&m["Entries"]);
    let prompt = text(&m["Prompt"]).trim();
    ensure!(!entries.is_empty() || !prompt.is_empty(), "消息不能为空。");
    attachments::validate_batch(prompt, entries, &[])?;
    for e in entries {
        attachments::validate_entry(e)?
    }
    Ok(())
}
impl Workspace {
    pub(super) fn change_queue(
        &mut self,
        i: usize,
        id: &str,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.queue_action(i, id, action, w, cx) {
            self.ai.chats.get_mut(&i).unwrap().status = format!("{e:#}");
        }
        cx.notify()
    }
    fn queue_action(
        &mut self,
        i: usize,
        id: &str,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let source = self.composer_source(i);
        let b = self.ai.book.as_mut().unwrap();
        let chat = self.ai.chats.get_mut(&i).unwrap();
        if matches!(action, Action::Resume | Action::Add(_) | Action::Convert) {
            chat.form_reads.ready()?;
        }
        let mut header = b.header(i).clone();
        let mut q = checked(&header[KEY])?;
        let target = chat.pending.as_ref().map(|(n, _)| &b.turns(i)[*n]["Id"]);
        let clear = matches!(action, Action::Add(_));
        let steer = matches!(action, Action::Add(true) | Action::Convert);
        if let Action::Add(guidance) = action {
            ensure!(target.is_some(), "当前任务已结束。");
            ensure!(chat.reading == 0, "正在读取附件。");
            enqueue(&mut header, &mut q, b.turns(i), guidance, target, source)?;
        } else {
            apply(&mut q, id, action, target)?
        }
        header[KEY] = q;
        write(b, i, header)?;
        if clear {
            chat.mentions = Default::default();
            chat.composer.update(cx, |e, cx| e.set_value("", w, cx));
            for (n, row) in chat.rows.iter_mut().enumerate() {
                refresh_files(&mut row.form, b.header(i), &b.turns(i)[n])
            }
        }
        if chat.edit_queue.as_ref().is_some_and(|(edit, _)| edit == id) {
            chat.edit_queue = None;
        }
        if steer {
            chat.abort = None;
            chat.status = "引导已保存，等待当前任务交接。".into()
        }
        self.dispatch_queue(i, w, cx);
        Ok(())
    }
}

use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Textarea, TextareaState},
    tooltip::Tooltip,
    v_flex,
};
#[derive(Clone)]
struct MoveRow {
    chat: usize,
    id: String,
    title: String,
    p: Palette,
}
impl Render for MoveRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .bg(self.p.raised)
            .text_color(self.p.ink)
            .text_size(px(13.))
            .max_w(px(300.))
            .text_ellipsis()
            .rounded_md()
            .child(self.title.clone())
    }
}
impl Workspace {
    pub(super) fn pending_view(&self, i: usize, cx: &Context<Self>) -> Option<Div> {
        let chat = &self.ai.chats[&i];
        let h = self.ai.book.as_ref().unwrap().header(i);
        let q = &h[KEY];
        visible(q).next()?;
        let p = self.p;
        let paused = q["Paused"] == true;
        let reason = text(&q["PauseReason"]).to_string();
        let head = h_flex()
            .h(px(24.))
            .text_color(p.muted)
            .text_size(px(12.))
            .child(
                div()
                    .id("queue-head")
                    .flex_1()
                    .child(if paused {
                        "待处理消息 · 已暂停"
                    } else {
                        "待处理消息"
                    })
                    .when(paused, |d| {
                        d.tooltip(move |w, cx| Tooltip::new(reason.clone()).build(w, cx))
                    }),
            )
            .when(paused && visible(q).any(pending), |d| {
                d.child(
                    Button::new("resume-queue")
                        .xsmall()
                        .ghost()
                        .label("继续排队")
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.change_queue(i, "", Action::Resume, w, cx)
                        })),
                )
            });
        let reorder = visible(q).filter(|m| pending(m)).take(2).count() > 1;
        let mut list = v_flex()
            .id(("pending-list", i))
            .overflow_y_scrollbar()
            .id(("queue-scroll", i))
            .max_h(px(150.))
            .gap(px(3.));
        for m in visible(q) {
            let id = text(&m["Id"]).to_string();
            let msg = text(&m["Prompt"]);
            let key = SharedString::from(format!("queued-{i}-{id}"));
            if let Some((edit, e)) = &chat.edit_queue
                && *edit == id
            {
                let e = e.clone();
                list = list.child(
                    v_flex()
                        .id(key)
                        .flex_shrink_0()
                        .child(Textarea::new(&e).aria_label("编辑消息文字"))
                        .child(
                            h_flex().justify_end().child(
                                Button::new("save")
                                    .xsmall()
                                    .label("保存")
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.change_queue(
                                            i,
                                            &id,
                                            Action::Edit(e.read(cx).value().to_string()),
                                            w,
                                            cx,
                                        )
                                    })),
                            ),
                        ),
                );
                continue;
            }
            let can_convert = pending(m) && chat.pending.is_some();
            let state = text(&m["State"]);
            let mut title = if can_convert {
                String::new()
            } else {
                format!(
                    "{} · {}  ",
                    if m["Kind"] == "steer" {
                        "引导"
                    } else {
                        "排队"
                    },
                    match state {
                        "failed" => "失败",
                        "unknown" => "结果未知",
                        "dispatching" => "发送中",
                        _ => "等待",
                    }
                )
            };
            title.push_str(if msg.is_empty() {
                "引用与附件"
            } else {
                msg
            });
            let count = array(&m["Entries"]).len();
            if count > 0 {
                title.push_str(&format!("  [引用/附件 {count}]"))
            }
            let tip = if pending(m) && reorder {
                format!("{title}\n拖动调整排队顺序，也可按 Alt 加上下方向键")
            } else {
                m["Error"].as_str().unwrap_or(&title).to_string()
            };
            let mut label = div()
                .id("message")
                .flex_1()
                .min_w_0()
                .text_ellipsis()
                .child(title.clone())
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
            let mut row = h_flex()
                .id(key)
                .flex_shrink_0()
                .relative()
                .h(px(26.))
                .gap_1()
                .rounded_sm();
            if pending(m) && reorder {
                let drag = MoveRow {
                    chat: i,
                    id: id.clone(),
                    title,
                    p,
                };
                let key = id.clone();
                label = label
                    .focusable()
                    .cursor_grab()
                    .focus(move |s| s.bg(p.hover))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, w, cx| {
                        let k = &event.keystroke;
                        if k.modifiers.alt && matches!(k.key.as_str(), "up" | "down") {
                            cx.stop_propagation();
                            this.change_queue(i, &key, Action::Step(k.key == "down"), w, cx)
                        }
                    }))
                    .on_drag(drag, |d, _, _, cx| cx.new(|_| d.clone()));
                let dest = id.clone();
                let y = std::rc::Rc::new(std::cell::Cell::new(px(0.)));
                let pos = y.clone();
                row = row
                    .child(
                        canvas(move |b, _, _| pos.set(b.center().y), |_, _, _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .drag_over::<MoveRow>(move |s, _, _, _| s.bg(p.selected))
                    .on_drop(cx.listener(move |this, d: &MoveRow, w, cx| {
                        if d.chat == i {
                            this.change_queue(
                                i,
                                &d.id,
                                Action::Move(dest.clone(), w.mouse_position().y >= y.get()),
                                w,
                                cx,
                            )
                        }
                    }));
            }
            row = row.child(label);
            if pending(m) {
                let edit = id.clone();
                let prompt = msg.to_string();
                row = row.child(
                    Button::new("edit")
                        .ghost()
                        .xsmall()
                        .label("编辑")
                        .tooltip("编辑消息文字")
                        .on_click(cx.listener(move |this, _, w, cx| {
                            let e = cx.new(|cx| {
                                TextareaState::new(w, cx)
                                    .auto_grow(2, 5)
                                    .default_value(prompt.clone())
                            });
                            w.focus(&e.focus_handle(cx), cx);
                            this.ai.chats.get_mut(&i).unwrap().edit_queue = Some((edit.clone(), e));
                            cx.notify()
                        })),
                );
                if can_convert {
                    let convert = id.clone();
                    row = row.child(
                        Button::new("convert")
                            .ghost()
                            .xsmall()
                            .label("转为引导")
                            .tooltip("将排队消息交给当前任务")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.change_queue(i, &convert, Action::Convert, w, cx)
                            })),
                    );
                }
            } else if matches!(state, "unknown" | "failed") {
                let retry = id.clone();
                row = row.child(
                    Button::new("retry")
                        .ghost()
                        .xsmall()
                        .label("重试")
                        .tooltip(if m["Kind"] == "steer" {
                            "将此消息作为下一轮排队发送"
                        } else {
                            "确认后再次发送"
                        })
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.change_queue(i, &retry, Action::Retry, w, cx)
                        })),
                );
            }
            list = list.child(
                row.child(
                    Button::new("remove")
                        .ghost()
                        .xsmall()
                        .label("×")
                        .tooltip("删除这条待处理消息")
                        .disabled(
                            state == "dispatching" || state == "pending" && m["Kind"] == "steer",
                        )
                        .on_click(cx.listener(move |this, _, w, cx| {
                            this.change_queue(i, &id, Action::Delete, w, cx)
                        })),
                ),
            );
        }
        Some(
            v_flex()
                .px_3()
                .py_1()
                .border_t_1()
                .border_color(p.line)
                .text_size(px(13.))
                .child(head)
                .child(list),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: &str) -> Value {
        json!({"Id":id,"Prompt":id,"Entries":[],"Kind":"queue","State":"pending"})
    }
    fn data(messages: Vec<Value>) -> Value {
        json!({"Version":1,"Items":messages,"extra":7})
    }
    #[::core::prelude::v1::test]
    fn restore_checks_exact_turn_identity_and_blocks_unknown_replay() -> Result<()> {
        let mut a = item("a");
        a["State"] = json!("dispatching");
        a["DispatchTurnId"] = json!("sent");
        let mut b = item("b");
        b["State"] = json!("dispatching");
        b["DispatchTurnId"] = json!("duplicate");
        let mut c = item("c");
        c["Kind"] = json!("steer");
        let mut q = checked(&data(vec![a, b, c, item("d")]))?;
        interrupted(
            &mut q,
            &[
                json!({"Id":"sent","Question":"a","Incomplete":true}),
                json!({"Id":"duplicate"}),
                json!({"Id":"duplicate"}),
            ],
            "恢复",
        );
        assert_eq!(q["Items"].as_array().unwrap().len(), 3);
        assert_eq!(q["Items"][0]["State"], "unknown");
        assert_eq!(q["Items"][1]["State"], "failed");
        apply(&mut q, "", Action::Resume, None)?;
        assert!(next(&q).is_none());
        apply(&mut q, "b", Action::Delete, None)?;
        apply(&mut q, "c", Action::Retry, None)?;
        assert_eq!(next(&q).unwrap()["Id"], "c");
        assert_eq!(q["extra"], 7);
        assert!(checked(&data(vec![item("a"), item("a")])).is_err());
        assert!(checked(&json!({"Version":2,"Items":[]})).is_err());
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn moving_rechecks_ids_and_cannot_cross_an_uncertain_send() -> Result<()> {
        let mut q = data(vec![item("a"), item("b"), item("c"), item("d")]);
        q["Items"][1]["State"] = json!("accepted");
        q["Items"][3]["State"] = json!("unknown");
        apply(&mut q, "a", Action::Step(true), None)?;
        assert_eq!(visible(&q).next().unwrap()["Id"], "c");
        assert!(apply(&mut q, "a", Action::Move("d".into(), true), None).is_err());
        apply(&mut q, "c", Action::Delete, None)?;
        assert!(apply(&mut q, "a", Action::Move("c".into(), false), None).is_err());
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn selection_and_guidance_survive_stale_writer_and_reopen() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("chat.db");
        let mut b = Book::open(path.clone())?;
        let i = b.create()?;
        let file = |id: &str, selected: bool| json!({"Id":id,"EntryKind":"attachment","AttachmentSelection":selected,"Files":[{"Name":id}]});
        b.edit_header(i)["Entries"] = json!([file("a", true), file("b", false), file("c", true)]);
        b.edit_header(i)["Draft"] = json!("  下一步  ");
        b.edit_turns(i).push(json!({"Id":"turn"}));
        b.save()?;
        let mut stale = Book::open(path.clone())?;
        stale.load(i)?;
        let mut h = b.header(i).clone();
        let mut q = checked(&h[KEY])?;
        enqueue(&mut h, &mut q, b.turns(i), true, Some(&json!("turn")), None)?;
        assert_eq!(h["Entries"], json!([file("b", false)]));
        h[KEY] = q;
        write(&mut b, i, h.clone())?;
        assert!(write(&mut stale, i, h).is_err());
        assert_eq!(stale.header(i)["Draft"], "  下一步  ");
        assert_eq!(array(&stale.header(i)["Entries"]).len(), 3);
        b.edit_header(i)["Draft"] = json!("另一条");
        let messages = handoff(&mut b, i, 0)?;
        assert_eq!(
            messages[0]["Entries"],
            json!([file("a", true), file("c", true)])
        );
        assert_eq!(messages[0]["Prompt"], "下一步");
        assert!(handoff(&mut b, i, 0)?.is_empty());
        accept(&mut b, i, &messages)?;
        let mut b = Book::open(path)?;
        b.load(i)?;
        restore(&mut b, i);
        assert_eq!(b.header(i)["Draft"], "另一条");
        assert!(visible(&b.header(i)[KEY]).next().is_none());
        assert_eq!(b.header(i)[KEY]["Items"][0]["State"], "accepted");
        Ok(())
    }
}
