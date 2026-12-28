use super::*;
use gpui_component::input::{
    InlineToken, InlineTokenSpan, InputContent, InputEvent, TextareaState,
};
use std::sync::Arc;
const OBJECT: &str = "\u{fffc}";

fn field_content(row: &Block) -> InputContent {
    let mut source = row.text.clone();
    let mut spans = vec![];
    for (n, l) in row.links.iter().enumerate() {
        let byte = marks::utf8(&row.text, l.offset).unwrap_or(row.text.len()) + OBJECT.len() * n;
        source.insert_str(byte, OBJECT);
        let title = if l.id.starts_with("bookmark:") {
            format!("◆ {}", l.label)
        } else {
            format!("🗨️ {}", l.label)
        };
        let token = InlineToken::new(l.id.clone(), OBJECT)
            .with_label(title.split_whitespace().collect::<Vec<_>>().join(" "));
        spans.push((byte..byte + OBJECT.len(), token))
    }
    let mut content = InputContent::new(source);
    for (range, token) in spans {
        if let Ok(updated) = content.clone().with_token(range, token) {
            content = updated
        }
    }
    content
}
// Only structural tokens are removed. A literal U+FFFC in the user's
// manuscript is valid text and has no token span.
fn decode_offset(tokens: &[InlineTokenSpan], at: usize) -> usize {
    at.saturating_sub(tokens.partition_point(|s| s.range().end <= at) * OBJECT.len())
}
fn encoded_offset(r: &Block, at: usize) -> usize {
    let at = r.text.floor_char_boundary(at.min(r.text.len()));
    let n = r.text[..at].encode_utf16().count();
    at + OBJECT.len() * r.links.iter().filter(|l| l.offset <= n).count()
}

#[derive(Clone)]
struct Snapshot {
    draft: Draft,
    index: usize,
    at: usize,
}
struct FieldState {
    entity: Entity<TextareaState>,
    index: usize,
    _sub: Subscription,
    _blur: Subscription,
}
pub(in crate::ai) struct Editing {
    pub(super) draft: Draft,
    pub(super) math: Option<math::Equations>,
    pub(super) saving: bool,
    pub(super) error: String,
    field: Option<FieldState>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Option<(usize, usize, bool)>,
}
impl Editing {
    pub fn owns(&self, id: &Arc<()>) -> bool {
        self.math.as_ref().is_some_and(|m| m.owns(id))
    }
    pub(super) fn input(&self, row: usize) -> Option<&Entity<TextareaState>> {
        self.field
            .as_ref()
            .filter(|f| f.index == row)
            .map(|f| &f.entity)
    }
    fn push(&mut self, index: usize, at: usize) {
        if self.undo.len() == 100 {
            self.undo.remove(0);
        }
        self.undo.push(Snapshot {
            draft: self.draft.clone(),
            index,
            at,
        });
        self.redo.clear();
        self.last = None
    }
    fn rerender(&mut self, i: usize, n: usize, cx: &Context<Workspace>) {
        self.math = math::Equations::new(
            cx.weak_entity(),
            i,
            n,
            self.draft.rows.iter().map(|r| r.text.as_str()),
        );
    }
}
fn resize(c: &Chat, n: usize) {
    let k = folding::visible(&c.viewport.items, n);
    c.viewport.list.remeasure_items(k..k + 1);
}
impl Workspace {
    pub(in crate::ai) fn start_revision(
        &mut self,
        i: usize,
        n: usize,
        source: Option<(usize, usize)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| -> Result<()> {
            let b = self.ai.book.as_ref().context("请先打开项目。")?;
            let turn = &b.turns(i)[n];
            let start = model::begin(b, i, n)?;
            let chat = self.ai.chats.get_mut(&i).context("会话已关闭。")?;
            let seg = source.and_then(|(s, at)| {
                chat.rows[n]
                    .form
                    .segments
                    .get(s)
                    .map(|seg| (model::segment(turn, &seg.id), at))
            });
            if let std::collections::hash_map::Entry::Vacant(v) = chat.revisions.entry(n) {
                let draft = model::restore(&start, &turn["UserRevisionDraft"])?;
                let mut state = Editing {
                    draft,
                    math: None,
                    saving: false,
                    error: String::new(),
                    field: None,
                    undo: vec![],
                    redo: vec![],
                    last: None,
                };
                state.rerender(i, n, cx);
                v.insert(state);
            }
            let d = &chat.revisions[&n].draft;
            let selected = seg
                .and_then(|(id, at)| {
                    let (_, ranges) = assemble(&start.rows, &id);
                    let (r, range) = ranges.iter().rev().find(|(_, range)| range.start <= at)?;
                    let row = &start.rows[*r];
                    let index = d.rows.iter().position(|b| b.id == row.id && !b.locked)?;
                    Some((index, at.saturating_sub(range.start + row.prefix())))
                })
                .or_else(|| {
                    d.rows
                        .iter()
                        .position(|r| !r.locked)
                        .map(|index| (index, 0))
                });
            resize(chat, n);
            if let Some((index, at)) = selected {
                self.focus_revision((i, n), index, at, w, cx)
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.message = format!("{e:#}")
        }
        cx.notify()
    }
    pub(in crate::ai) fn focus_revision(
        &mut self,
        key: (usize, usize),
        index: usize,
        at: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (i, n) = key;
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(state) = chat.revisions.get_mut(&n) else {
            return;
        };
        if state.saving {
            return;
        }
        let Some(row) = state.draft.rows.get(index).filter(|r| !r.locked) else {
            return;
        };
        let input = field_content(row);
        let at = encoded_offset(row, at);
        let entity = cx.new(|cx| {
            let mut f = TextareaState::new(w, cx).auto_grow(1, 256);
            f.set_value(input, w, cx);
            f
        });
        let sub = cx.subscribe_in(&entity, w, move |ws, edit, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::Change) {
                ws.revision_change(key, index, edit, w, cx)
            }
        });
        let id = entity.entity_id();
        let blur = cx.on_blur(&entity.focus_handle(cx), w, move |ws, _, cx| {
            if let Some(chat) = ws.ai.chats.get_mut(&i)
                && let Some(state) = chat.revisions.get_mut(&n)
                && state
                    .field
                    .as_ref()
                    .is_some_and(|f| f.entity.entity_id() == id)
            {
                state.field = None;
                state.rerender(i, n, cx);
                resize(chat, n);
                cx.notify()
            }
        });
        state.field = Some(FieldState {
            entity: entity.clone(),
            index,
            _sub: sub,
            _blur: blur,
        });
        state.last = None;
        resize(chat, n);
        let weak = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let live = weak
                .read_with(cx, |ws, _| {
                    ws.ai
                        .chats
                        .get(&i)
                        .and_then(|c| c.revisions.get(&n))
                        .and_then(|s| s.input(index))
                        == Some(&entity)
                })
                .unwrap_or_default();
            if live {
                entity.update(cx, |e, cx| {
                    e.focus(w, cx);
                    e.set_selected_range(at..at, cx)
                })
            }
        });
        cx.notify()
    }
    fn revision_change(
        &mut self,
        (i, n): (usize, usize),
        index: usize,
        editor: &Entity<TextareaState>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(state) = chat.revisions.get_mut(&n) else {
            return;
        };
        if state.input(index) != Some(editor) || state.saving {
            return;
        }
        let field = editor.read(cx);
        let raw = field.value();
        let tokens = field.tokens();
        let cursor = decode_offset(tokens, field.cursor());
        let mut value = raw.to_string();
        for token in tokens.iter().rev() {
            value.replace_range(token.range(), "")
        }
        let current = &state.draft.rows[index];
        let (at, removed, inserted) = text::delta(&current.text, &value);
        let offsets = tokens
            .iter()
            .map(|s| {
                let byte = decode_offset(tokens, s.range().start);
                (
                    s.token().id().to_string(),
                    value[..byte].encode_utf16().count(),
                )
            })
            .collect::<Vec<_>>();
        let composing = field.is_composing();
        if current.text != value {
            let deleting = inserted == 0;
            let contiguous = state.last.is_some_and(|(r, prev, del)| {
                r == index && deleting == del && (prev == at || deleting && prev == at + removed)
            });
            if !contiguous
                || removed > 0 && inserted > 0
                || value[at..at + inserted].contains([' ', '\n'])
            {
                state.push(index, at + removed)
            }
            state.last = Some((index, cursor, deleting));
            state.redo.clear();
            state.draft.rows[index].replace(value);
        }
        let row = &mut state.draft.rows[index];
        // Surviving atomic tokens disambiguate typing to either side of a link.
        for l in &mut row.links {
            if let Some((_, off)) = offsets.iter().find(|(id, _)| *id == l.id) {
                l.offset = *off
            }
        }
        if offsets.len() != row.links.len() && !composing {
            let input = field_content(row);
            let pos = encoded_offset(row, cursor);
            editor.update(cx, |e, cx| {
                e.set_value(input, w, cx);
                e.set_selected_range(pos..pos, cx)
            })
        }
        self.store_revision(i, n, cx)
    }
    fn store_revision(&mut self, i: usize, n: usize, cx: &mut Context<Self>) {
        let c = &self.ai.chats[&i];
        let state = &c.revisions[&n];
        let t = &mut self.ai.book.as_mut().unwrap().edit_turns(i)[n];
        if t["Id"] != state.draft.turn_id {
            return;
        }
        t["UserRevisionDraft"] = json!(state.draft);
        resize(c, n);
        self.save_chat_later(cx)
    }
    pub(super) fn revise_block(
        &mut self,
        key: (usize, usize),
        index: usize,
        level: Option<u8>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (i, n) = key;
        let Some(s) = self
            .ai
            .chats
            .get_mut(&i)
            .and_then(|c| c.revisions.get_mut(&n))
        else {
            return;
        };
        if s.saving || s.draft.rows.get(index).is_none_or(|r| r.locked) {
            return;
        }
        s.push(index, 0);
        let next = if let Some(l) = level {
            s.draft.rows[index].level = l;
            Some((index, 0))
        } else {
            s.draft.remove(index, true)
        };
        s.rerender(i, n, cx);
        self.store_revision(i, n, cx);
        if let Some((index, at)) = next {
            self.focus_revision(key, index, at, w, cx)
        }
    }
    pub(crate) fn revision_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((i, n, index, entity)) = self.ai.chats.iter().find_map(|(&i, c)| {
            c.revisions.iter().find_map(|(&n, s)| {
                let f = s.field.as_ref()?;
                f.entity
                    .focus_handle(cx)
                    .is_focused(w)
                    .then(|| (i, n, f.index, f.entity.clone()))
            })
        }) else {
            return false;
        };
        let input = entity.read(cx);
        if input.is_composing() {
            return false;
        }
        let selected = input.selected_range();
        let tokens = input.tokens();
        let selection = decode_offset(tokens, selected.start)..decode_offset(tokens, selected.end);
        let left = tokens.partition_point(|s| s.range().end <= selected.start);
        let pos = decode_offset(tokens, input.cursor());
        let key = k.key.as_str();
        if k.modifiers == Modifiers::control() && key == "s" {
            self.commit_revision(i, n, w, cx);
            return true;
        }
        if !k.modifiers.modified() && key == "escape" {
            self.ai.chats[&i].viewport.focus.focus(w, cx);
            return true;
        }
        let s = self
            .ai
            .chats
            .get_mut(&i)
            .unwrap()
            .revisions
            .get_mut(&n)
            .unwrap();
        if s.saving {
            return true;
        }
        let next = if k.modifiers == Modifiers::control() && matches!(key, "z" | "y") {
            let (from, to) = if key == "z" {
                (&mut s.undo, &mut s.redo)
            } else {
                (&mut s.redo, &mut s.undo)
            };
            let Some(p) = from.pop() else { return true };
            to.push(Snapshot {
                draft: std::mem::replace(&mut s.draft, p.draft),
                index,
                at: pos,
            });
            Some((p.index, p.at))
        } else {
            let plain = !k.modifiers.modified();
            let back = key == "backspace" && selection.is_empty() && pos == 0;
            let forward =
                key == "delete" && selection.is_empty() && pos == s.draft.rows[index].text.len();
            if !plain || !(back || forward || key == "enter") {
                return false;
            }
            s.push(index, pos);
            if key == "enter" {
                s.draft.split(index, selection, left)
            } else {
                s.draft.join(index, back)
            }
        };
        if let Some((j, at)) = next {
            s.rerender(i, n, cx);
            self.store_revision(i, n, cx);
            self.focus_revision((i, n), j, at, w, cx)
        } else {
            s.undo.pop();
        }
        true
    }
}

impl Editing {
    pub(super) fn field_focused(&self, w: &Window, cx: &App) -> bool {
        self.field
            .as_ref()
            .is_some_and(|f| f.entity.focus_handle(cx).is_focused(w))
    }
}
