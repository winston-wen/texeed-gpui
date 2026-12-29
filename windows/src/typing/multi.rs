//! GPUI owns the actual selections, caret, focus, and undo stack. Padding
//! belongs to the view until an insertion materializes it on a short row.
use super::*;
use plan::{Op, Span};
use std::cell::RefCell;
mod plan;
mod pointer;

#[derive(Default)]
struct State {
    cell: Pixels,
    spans: Vec<Span>,
    native: Vec<(Range<usize>, bool)>,
    drag: Option<pointer::Drag>,
    owned: bool,
    history: bool,
}
#[derive(Clone, Default)]
pub(super) struct Multi(Rc<RefCell<State>>);
impl Multi {
    pub(super) fn active(&self) -> bool {
        !self.0.borrow().spans.is_empty()
    }
    fn install(&self, spans: Vec<Span>, e: &mut EditorState, cx: &mut Context<EditorState>) {
        if spans.is_empty() {
            return;
        }
        e.set_selections(spans.iter().rev().map(|s| (s.range(), false)).collect(), cx);
        let mut inner = self.0.borrow_mut();
        inner.spans = spans;
        inner.native = e.selections();
        cx.notify();
    }
    fn valid(&self, e: &EditorState) -> bool {
        if !self.active() {
            return false;
        }
        if self.0.borrow().native == e.selections() {
            true
        } else {
            *self.0.borrow_mut() = State::default();
            false
        }
    }
    pub(super) fn reset(&self, e: &mut EditorState, cx: &mut Context<EditorState>) {
        let old = self.0.take();
        if !old.spans.is_empty() && old.native == e.selections() {
            e.set_selected_range(e.selected_range(), cx)
        }
    }
    pub(super) fn changed(&self, e: &Entity<EditorState>, cx: &mut App) {
        if std::mem::take(&mut self.0.borrow_mut().owned) {
            return;
        }
        if self.active() {
            e.update(cx, |state, cx| self.reset(state, cx));
        }
        // Undo and redo can restore GPUI's original secondary selections
        // after the virtual offsets have been discarded.
        if self.0.borrow().history && e.read(cx).selections().len() > 1 {
            e.update(cx, |state, cx| {
                state.set_selected_range(state.selected_range(), cx)
            });
        }
        self.0.borrow_mut().history = false;
    }
    fn apply(
        &self,
        spans: &[Span],
        op: Op,
        seq: &Sequence,
        e: &mut EditorState,
        w: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if !e.is_editable() || e.is_composing() {
            return;
        }
        let value = e.value();
        let (edits, next) = plan::transaction(&value, spans, op);
        if edits.is_empty() {
            seq.end(e);
            self.install(next, e, cx);
            return;
        }
        let kind = match op {
            Op::Type("\\") => Some(Kind::Slash),
            Op::Type("(" | "[") if edits.iter().any(|(_, s)| s.len() == 3) => Some(Kind::Pair),
            Op::Type(" ") => Some(Kind::Space),
            Op::Type("{" | "[") => Some(Kind::Pair),
            Op::Type(_) => Some(Kind::Text),
            Op::Back => Some(Kind::Back),
            Op::Delete => Some(Kind::Delete),
            _ => None,
        };
        if spans.iter().any(|s| s.selected()) {
            seq.end(e);
        }
        let group = if let Some(k) = kind {
            Some(seq.begin(e, k))
        } else {
            seq.end(e);
            None
        };
        self.0.borrow_mut().owned = true;
        e.replace_ranges(edits, w, cx);
        self.install(next, e, cx);
        if let Some(k) = group {
            seq.0.set(Some((k, e.cursor())));
            if k == Kind::Pair {
                seq.end(e);
            }
        }
    }
    fn edit(
        &self,
        op: Op,
        seq: &Sequence,
        e: &mut EditorState,
        w: &mut Window,
        cx: &mut Context<EditorState>,
    ) -> bool {
        if !self.valid(e) {
            return false;
        }
        let spans = self.0.borrow().spans.clone();
        self.apply(&spans, op, seq, e, w, cx);
        true
    }
    fn key(
        &self,
        k: &Keystroke,
        seq: &Sequence,
        e: &mut EditorState,
        w: &mut Window,
        cx: &mut Context<EditorState>,
    ) -> bool {
        if !self.valid(e) {
            return false;
        }
        let key = k.key.as_str();
        let m = k.modifiers;
        if m.control {
            seq.end(e);
            match key {
                "space" => return true,
                "s" => return false,
                "c" | "x" => {
                    if key == "x" && !e.is_editable() {
                        return true;
                    }
                    let (s, ranges) = plan::clipboard(&e.value(), &self.0.borrow().spans);
                    if !s.is_empty() && markdown::write_plain(w, &s) && key == "x" {
                        self.apply(&ranges, Op::Paste(""), seq, e, w, cx);
                    }
                    return true;
                }
                "v" => {
                    if let Some(text) = markdown::read_plain(cx) {
                        self.edit(Op::Paste(&text), seq, e, w, cx);
                    }
                    return true;
                }
                _ => {
                    self.reset(e, cx);
                    return false;
                }
            }
        }
        if m.alt || m.platform {
            return false;
        }
        let op = match key {
            "backspace" => Op::Back,
            "delete" => Op::Delete,
            "enter" => Op::Enter,
            "tab" if m.shift => Op::Outdent,
            "tab" => Op::Tab,
            "left" | "right" | "up" | "down" | "home" | "end" if !m.shift => {
                seq.end(e);
                self.navigate(key, e, cx);
                return true;
            }
            "left" | "right" | "up" | "down" | "home" | "end" | "pageup" | "pagedown"
            | "escape" => {
                seq.end(e);
                self.reset(e, cx);
                return key == "escape";
            }
            _ => return false,
        };
        self.edit(op, seq, e, w, cx)
    }
}

impl Sequence {
    pub(crate) fn hide_multi(&self, editor: &Entity<EditorState>, cx: &mut App) {
        if self.multiple() {
            editor.update(cx, |e, cx| {
                self.end(e);
                self.1.reset(e, cx);
            });
        }
    }
    pub(crate) fn multiple(&self) -> bool {
        self.1.active()
    }
    pub(crate) fn changed(&self, e: &Entity<EditorState>, cx: &mut App) {
        self.1.changed(e, cx)
    }
    pub(super) fn multi_input(
        &self,
        editor: &Entity<EditorState>,
        text: &str,
        paste: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.multiple()
            && editor.update(cx, |e, cx| {
                self.1.edit(
                    if paste {
                        Op::Paste(text)
                    } else {
                        Op::Type(text)
                    },
                    self,
                    e,
                    w,
                    cx,
                )
            })
    }
}
impl Workspace {
    pub(crate) fn multi_key(
        &self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(tab) = self.current() else {
            return false;
        };
        let seq = &tab.sequence;
        if !tab.editor.read(cx).focus_handle(cx).is_focused(w) {
            return false;
        }
        if key.modifiers.control && matches!(key.key.as_str(), "z" | "y") {
            tab.editor.update(cx, |e, cx| seq.1.reset(e, cx));
            seq.1.0.borrow_mut().history = true;
            return false;
        }
        if !seq.multiple() {
            return false;
        }
        tab.editor.update(cx, |e, cx| seq.1.key(key, seq, e, w, cx))
    }
}
