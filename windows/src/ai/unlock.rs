//! A submitted field keeps its editor and selection. The action is anchored
//! outside the form layout, so opening it never changes the height of a turn.
use super::*;
use gpui_component::{Disableable, Sizable, button::Button, h_flex};
use std::{cell::Cell, rc::Rc};

pub(super) struct Gate {
    anchor: FocusHandle,
    text: bool,
    suppress: Rc<Cell<bool>>,
    _focus: Subscription,
}
pub(super) struct Prompt {
    pub turn: usize,
    anchor: FocusHandle,
    action: FocusHandle,
    waiting: bool,
    window: AnyWindowHandle,
}
type Slot = (usize, usize);

pub(super) fn gates(
    form: &Schema,
    fields: &HashMap<Slot, (Field, Subscription)>,
    i: usize,
    n: usize,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> HashMap<Slot, Gate> {
    let mut gates = HashMap::new();
    if !form.locked {
        return gates;
    }
    for (s, segment) in form.segments.iter().enumerate() {
        if segment.frozen.is_some() {
            continue;
        }
        for c in &segment.controls {
            let slot = (s, c.range.start);
            let field = fields.get(&slot);
            let anchor = match field {
                Some((Field::Multi(e), _)) => e.focus_handle(cx),
                Some((Field::Single(e), _)) => e.focus_handle(cx),
                None => cx.focus_handle(),
            };
            let target = anchor.clone();
            let suppress = Rc::new(Cell::new(false));
            let ignore = suppress.clone();
            let sub = cx.on_focus(&anchor, w, move |ws, w, cx| {
                if !ignore.replace(false) && w.last_input_was_keyboard() {
                    ws.offer_unlock(i, n, &target, false, w, cx)
                }
            });
            gates.insert(
                slot,
                Gate {
                    anchor,
                    text: field.is_some(),
                    suppress,
                    _focus: sub,
                },
            );
        }
    }
    gates
}

impl Gate {
    pub(super) fn wrap(
        &self,
        widget: AnyElement,
        (i, n, chat): (usize, usize, &Chat),
        start: usize,
        full: bool,
        p: Palette,
        cx: &Context<Workspace>,
    ) -> AnyElement {
        let text = self.text;
        let anchor = self.anchor.clone();
        let mut host = div()
            .relative()
            .id(("submitted", start))
            .when(full, |d| d.w_full())
            .min_w_0()
            .when(!text, |d| {
                d.track_focus(&anchor)
                    .tab_index(0)
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            })
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |ws, _, w, cx| {
                    if !text {
                        anchor.focus(w, cx)
                    }
                    ws.offer_unlock(i, n, &anchor, false, w, cx);
                    cx.stop_propagation();
                }),
            )
            .child(widget);
        if let Some(u) = chat.unlock.as_ref().filter(|u| u.anchor == self.anchor) {
            let wait = u.waiting;
            let anchor = u.anchor.clone();
            let dismiss = anchor.clone();
            let bar = h_flex()
                .id("answer-lock")
                .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                .occlude()
                .gap(px(8.))
                .px(px(7.))
                .py(px(5.))
                .rounded(px(4.))
                .shadow_md()
                .bg(p.panel)
                .border_1()
                .border_color(p.line)
                .text_size(px(13.))
                .text_color(p.muted)
                .child(if wait {
                    "正在排版，稍后解锁"
                } else {
                    "已锁定"
                })
                .child(
                    Button::new("reopen")
                        .small()
                        .track_focus(&u.action)
                        .disabled(!wait && chat.pending.is_some())
                        .tooltip(if wait {
                            "取消解锁"
                        } else {
                            "保留已提交的答案，重新填写本轮题目"
                        })
                        .label(if wait { "取消" } else { "解锁本轮题目" })
                        .on_click(
                            cx.listener(move |ws, _, w, cx| ws.toggle_unlock(i, &anchor, w, cx)),
                        ),
                )
                .on_mouse_down_out(cx.listener(move |ws, _, _, cx| {
                    if let Some(chat) = ws.ai.chats.get_mut(&i)
                        && chat
                            .unlock
                            .as_ref()
                            .is_some_and(|u| !u.waiting && u.anchor == dismiss)
                    {
                        chat.unlock = None;
                        cx.notify()
                    }
                }));
            host = host.child(div().absolute().top_full().left_0().child(deferred(
                anchored().snap_to_window_with_margin(px(6.)).child(bar),
            )));
        }
        host.into_any_element()
    }
}

impl Workspace {
    // Input and Editor consume Tab as an action before key-down listeners run.
    pub(crate) fn unlock_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = key.key.as_str();
        if !matches!(k, "escape" | "tab" | "space" | "enter") {
            return false;
        }
        for (&i, chat) in &mut self.ai.chats {
            if let Some(u) = &chat.unlock
                && u.anchor.is_rendered(w)
            {
                if k == "escape" {
                    if !u.anchor.is_focused(w)
                        && let Some(gate) = chat.rows[u.turn]
                            .locks
                            .values()
                            .find(|g| g.anchor == u.anchor)
                    {
                        gate.suppress.set(true);
                        u.anchor.focus(w, cx)
                    }
                    chat.unlock = None;
                    cx.notify();
                    return true;
                }
                if u.action.is_focused(w) && matches!(k, "enter" | "space") {
                    let anchor = u.anchor.clone();
                    self.toggle_unlock(i, &anchor, w, cx);
                    return true;
                }
            }
            if let Some((n, slot)) = chat.lock_focus
                && let Some(gate) = chat.rows.get(n).and_then(|r| r.locks.get(&slot))
                && gate.anchor.is_focused(w)
                && (k == "tab" && key.modifiers == Modifiers::default()
                    || !gate.text && matches!(k, "enter" | "space"))
            {
                let anchor = gate.anchor.clone();
                self.offer_unlock(i, n, &anchor, true, w, cx);
                return true;
            }
        }
        false
    }
    fn offer_unlock(
        &mut self,
        i: usize,
        n: usize,
        anchor: &FocusHandle,
        focus: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some((&slot, _)) = chat
            .rows
            .get(n)
            .and_then(|row| row.locks.iter().find(|(_, g)| g.anchor == *anchor))
        else {
            return;
        };
        chat.lock_focus = Some((n, slot));
        let waiting = chat
            .unlock
            .as_ref()
            .is_some_and(|u| u.turn == n && u.waiting);
        let action = chat
            .unlock
            .as_ref()
            .filter(|u| u.anchor == *anchor)
            .map(|u| u.action.clone())
            .unwrap_or_else(|| cx.focus_handle());
        if focus && (chat.pending.is_none() || waiting) {
            action.focus(w, cx)
        }
        chat.unlock = Some(Prompt {
            turn: n,
            anchor: anchor.clone(),
            action,
            waiting,
            window: w.window_handle(),
        });
        cx.notify()
    }
    fn toggle_unlock(
        &mut self,
        i: usize,
        anchor: &FocusHandle,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(u) = chat.unlock.as_mut().filter(|u| u.anchor == *anchor) else {
            return;
        };
        if u.waiting {
            chat.unlock = None;
            cx.notify();
            return;
        }
        let n = u.turn;
        if chat.pending.is_some() || !chat.rows[n].form.locked {
            return;
        }
        if chat.rows[n].math.as_ref().is_some_and(|m| m.pending(cx)) {
            u.waiting = true;
            cx.notify();
            return;
        }
        match reopen(self.ai.book.as_mut().unwrap(), i, n, &chat.rows[n].form) {
            Ok(paused) => {
                if paused {
                    chat.status = "题目已解锁，排队已暂停；填写后可继续。".into()
                }
                self.rebuild_row(i, n, w, cx);
            }
            Err(e) => {
                self.message = format!("解锁失败。{e:#}");
                cx.notify()
            }
        }
    }
    pub(super) fn resume_unlock(&self, i: usize, n: usize, cx: &mut Context<Self>) {
        let chat = &self.ai.chats[&i];
        let Some(u) = chat.unlock.as_ref().filter(|u| u.turn == n && u.waiting) else {
            return;
        };
        if chat.rows[n].math.as_ref().is_some_and(|m| m.pending(cx)) {
            return;
        }
        let owner = cx.weak_entity();
        let window = u.window;
        let target = u.anchor.clone();
        cx.defer(move |cx| {
            let _ = window.update(cx, move |_, w, cx| {
                let _ = owner.update(cx, |ws, cx| {
                    let Some(chat) = ws.ai.chats.get_mut(&i) else {
                        return;
                    };
                    let Some(u) = chat
                        .unlock
                        .as_mut()
                        .filter(|u| u.waiting && u.anchor == target)
                    else {
                        return;
                    };
                    if !target.is_rendered(w) || chat.pending.is_some() {
                        chat.unlock = None;
                        cx.notify();
                        return;
                    }
                    u.waiting = false;
                    ws.toggle_unlock(i, &target, w, cx);
                });
            });
        });
    }
}

fn reopen(book: &mut Book, i: usize, n: usize, form: &Schema) -> Result<bool> {
    let turn = &book.turns(i)[n];
    anyhow::ensure!(
        form.locked && Schema::read(turn, book.turns(i)).locked,
        "题目已不处于锁定状态。"
    );
    anyhow::ensure!(
        turn[DRAFT].is_null() || turn[DRAFT].is_object(),
        "题目草稿格式不受支持。"
    );
    let marker =
        form::latest(book.turns(i), text(&turn["Id"])).map_or(json!(""), |(t, _)| t["Id"].clone());
    // Copy only actual answers. The normalized fields on screen also contain
    // defaults for conflicting untyped IDs, which are not user input.
    let submission = turn
        .get(form::LOCK)
        .filter(|s| s["Values"].is_object())
        .or_else(|| form::latest(book.turns(i), text(&turn["Id"])).map(|(_, s)| s))
        .ok_or_else(|| anyhow::anyhow!("未找到已提交的答案。"))?;
    let mut restore = submission["Values"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    for (id, old) in &form.ambiguous {
        restore.entry(id.to_owned()).or_insert_with(|| json!(old));
    }
    let original = turn.clone();
    let header = book.header(i).clone();
    let mut updated = header.clone();
    let paused = if updated.get(queue::KEY).is_some() {
        queue::pause_for_answers(&mut updated[queue::KEY])?
    } else {
        false
    };
    updated["UpdatedAt"] = json!(now());
    *book.edit_header(i) = updated;
    let turn = &mut book.edit_turns(i)[n];
    turn[form::REOPEN] = marker;
    for (k, v) in restore {
        if v.is_string() && turn[DRAFT].get(&k).is_none() {
            turn[DRAFT][&k] = v
        }
    }
    if let Err(e) = book.save() {
        book.edit_turns(i)[n] = original;
        *book.edit_header(i) = header;
        return Err(e);
    }
    Ok(paused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(path: &Path) -> Result<(Book, usize, Schema)> {
        let mut book = Book::open(path.into())?;
        let i = book.create()?;
        let header = book.edit_header(i);
        header["Draft"] = json!("尚未发送");
        header[queue::KEY] = json!({"Version":1,"Paused":false,"Items":[{"Id":"later","Kind":"queue","State":"pending","Entries":[],"Prompt":"下一步"}]});
        book.edit_turns(i).extend([
            json!({"Id":"q",form::PROTOCOL:1,"Answer":"{{text:x}} {{text:y}}", DRAFT:{"text:x":"新草稿"}}),
            json!({"Id":"a",form::SUBMISSIONS:[{"TurnId":"q","Values":{"text:x":"上一次","text:y":"42"}}]})
        ]);
        book.save()?;
        let form = Schema::read(&book.turns(i)[0], book.turns(i));
        assert!(form.locked);
        Ok((book, i, form))
    }

    #[::core::prelude::v1::test]
    fn reopen_and_queue_pause_share_a_commit() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("book.db");
        let (mut book, i, form) = fixture(&path)?;
        assert!(reopen(&mut book, i, 0, &form)?);
        assert!(reopen(&mut book, i, 0, &form).is_err());
        let mut loaded = Book::open(path)?;
        loaded.load(i)?;
        let turns = loaded.turns(i);
        assert_eq!(turns[0][form::REOPEN], "a");
        assert_eq!(turns[0][DRAFT], json!({"text:x":"新草稿","text:y":"42"}));
        assert_eq!(turns[1], book.turns(i)[1]);
        assert!(!Schema::read(&turns[0], turns).locked);
        assert_eq!(loaded.header(i)["Draft"], "尚未发送");
        assert_eq!(loaded.header(i)[queue::KEY]["Paused"], true);
        assert_eq!(loaded.header(i)[queue::KEY]["Items"][0]["Prompt"], "下一步");
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn reopen_does_not_turn_unresolved_values_into_defaults() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (mut book, i, _) = fixture(&dir.path().join("x.db"))?;
        book.edit_turns(i)[0]["Answer"] = json!("{{text:q}} {{checkbox:q:是}}");
        book.edit_turns(i)[1][form::SUBMISSIONS][0]["Values"] = json!({"q":"旧答"});
        let s = Schema::read(&book.turns(i)[0], book.turns(i));
        assert_eq!(s.ambiguous["q"], "旧答");
        reopen(&mut book, i, 0, &s)?;
        let t = &book.turns(i)[0];
        assert_eq!(t[DRAFT], json!({"q":"旧答","text:x":"新草稿"}));
        let s = Schema::read(t, book.turns(i));
        assert!(!s.locked);
        assert_eq!(s.snapshot("q").unwrap()["AmbiguousLegacy"]["q"], "旧答");
        Ok(())
    }

    #[::core::prelude::v1::test]
    fn conflicting_writer_keeps_lock_and_unsaved_local_values() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("book.db");
        let (mut book, i, form) = fixture(&path)?;
        let mut other = Book::open(path)?;
        other.edit_header(i)["Draft"] = json!("其他窗口");
        other.save()?;
        book.edit_header(i)["Draft"] = json!("当前窗口");
        let before = (book.header(i).clone(), book.turns(i).to_vec());
        assert!(reopen(&mut book, i, 0, &form).is_err());
        assert_eq!(book.header(i), &before.0);
        assert_eq!(book.turns(i), before.1);
        assert!(Schema::read(&book.turns(i)[0], book.turns(i)).locked);
        Ok(())
    }
}
