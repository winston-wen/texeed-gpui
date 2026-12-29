use super::*;
use gpui_component::input::{
    InlineToken, InlineTokenSpan, InputContent, InputEditsEvent, TextareaState,
};
use protected::{Layout as Objects, OBJECT};
use std::sync::Arc;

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
    at + OBJECT.len() * r.links.iter().filter(|l| l.offset < n).count()
}

#[derive(Clone)]
struct Snapshot {
    draft: Draft,
    index: usize,
    at: usize,
}
struct FieldState {
    entity: Entity<TextareaState>,
    objects: Objects,
    index: usize,
    _sub: Subscription,
    _blur: Subscription,
}
pub(in crate::ai) struct Editing {
    pub(super) draft: Draft,
    pub(super) math: Option<math::Equations>,
    pub(super) saving: bool,
    pub(super) error: String,
    pub(super) focus: FocusHandle,
    pub(super) selecting: Option<HashSet<usize>>,
    active: (usize, usize),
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
                    focus: cx.focus_handle(),
                    selecting: None,
                    active: (0, 0),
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
        self.focus_revision_at(key, (index, at, None), w, cx)
    }
    // At a join the left and right paragraphs may each own links at
    // the same source offset. Only the former belong before the caret.
    fn focus_revision_at(
        &mut self,
        key: (usize, usize),
        (index, at, left): (usize, usize, Option<usize>),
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
        if state.saving || state.selecting.is_some() {
            return;
        }
        let Some(row) = state.draft.rows.get(index) else {
            return;
        };
        if row.locked {
            state.active = (index, 0);
            state.field = None;
            state.focus.focus(w, cx);
            resize(chat, n);
            cx.notify();
            return;
        }
        let input = field_content(row);
        let objects = Objects::new(row);
        state.active = (index, at);
        let at = left.map_or_else(
            || encoded_offset(row, at),
            |count| at + count * OBJECT.len(),
        );
        let entity = cx.new(|cx| {
            let mut f = TextareaState::new(w, cx).auto_grow(1, 256);
            f.set_value(input, w, cx);
            f
        });
        let sub = cx.subscribe_in(
            &entity,
            w,
            move |ws, edit, event: &InputEditsEvent, w, cx| {
                ws.revision_change(key, index, edit, event, w, cx)
            },
        );
        let id = entity.entity_id();
        let blur = cx.on_blur(&entity.focus_handle(cx), w, move |ws, _, cx| {
            if let Some(chat) = ws.ai.chats.get_mut(&i)
                && let Some(state) = chat.revisions.get_mut(&n)
                && state
                    .field
                    .as_ref()
                    .is_some_and(|f| f.entity.entity_id() == id)
            {
                if let Some(field) = &state.field {
                    let e = field.entity.read(cx);
                    state.active = (field.index, decode_offset(e.tokens(), e.cursor()));
                }
                state.field = None;
                state.rerender(i, n, cx);
                resize(chat, n);
                cx.notify()
            }
        });
        state.field = Some(FieldState {
            objects,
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
        event: &InputEditsEvent,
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
        let current = &state.draft.rows[index];
        if field.is_composing() {
            return;
        }
        let layout = &state.field.as_ref().unwrap().objects;
        let hint = match event.edits() {
            [(edit, _)] => Some((edit.start_byte..edit.old_end_byte, edit.new_end_byte)),
            _ => None,
        };
        let (affected, new_end) = layout.edit(current, &raw, hint);
        let value = &raw[affected.start..new_end];
        if (layout.touches(&affected) || value.contains(['\r', '\n']))
            && layout.display(current).as_str() != &*raw
        {
            let start = layout.expand(affected.clone()).start;
            let at = layout.source(start);
            let before = start - at;
            let clearing = !current.text.trim().is_empty();
            state.push(index, at);
            let layout = &state.field.as_ref().unwrap().objects;
            let (target, caret) = layout.replace(&mut state.draft, index, affected, value);
            if target == index && clearing && state.draft.rows[index].text.trim().is_empty() {
                let (j, at) = state.draft.remove(index, true).unwrap();
                state.rerender(i, n, cx);
                self.focus_revision((i, n), j, at, w, cx)
            } else if target == index {
                let row = &state.draft.rows[index];
                state.field.as_mut().unwrap().objects = Objects::new(row);
                let source = field_content(row);
                let at = caret + before;
                editor.update(cx, |e, cx| {
                    e.set_value(source, w, cx);
                    e.set_selected_range(at..at, cx)
                });
            } else {
                state.rerender(i, n, cx);
                self.focus_revision((i, n), target, caret, w, cx)
            }
            self.store_revision(i, n, cx);
            cx.notify();
            return;
        }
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

        let changed = current.text != value;
        let cleared = !current.text.trim().is_empty() && value.trim().is_empty();
        if changed {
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
        if cleared {
            let (j, at) = state.draft.remove(index, true).unwrap();
            state.rerender(i, n, cx);
            self.store_revision(i, n, cx);
            self.focus_revision((i, n), j, at, w, cx);
            return;
        }
        let objects = &mut state.field.as_mut().unwrap().objects;
        if changed
            && offsets.len() == row.links.len()
            && !objects.touches(&affected)
            && !raw[affected.start..new_end].contains(['\\', '}', ')', '$', '\x60', ']'])
        {
            objects.shift(affected, new_end)
        } else {
            *objects = Objects::new(row);
        }
        if offsets.len() != row.links.len() {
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
    pub(super) fn set_level(
        &mut self,
        key: (usize, usize),
        index: usize,
        level: u8,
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
        if s.saving
            || s.selecting.is_some()
            || s.draft
                .rows
                .get(index)
                .is_none_or(|r| r.locked || r.level == level)
        {
            return;
        }
        let at = if index == s.active.0 { s.active.1 } else { 0 };
        s.push(index, at);
        s.draft.rows[index].level = level;
        s.rerender(i, n, cx);
        self.store_revision(i, n, cx);
        self.focus_revision(key, index, at, w, cx)
    }
    pub(super) fn toggle_paragraph_mode(
        &mut self,
        (i, n): (usize, usize),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(s) = c.revisions.get_mut(&n) else {
            return;
        };
        if s.saving {
            return;
        }
        s.focus.focus(w, cx);
        // A context menu can take focus before the deferred editor activation.
        // Retire the editor now, even if it never received a blur event.
        if let Some(field) = s.field.take() {
            let e = field.entity.read(cx);
            s.active = (field.index, decode_offset(e.tokens(), e.cursor()));
            s.rerender(i, n, cx);
        }
        s.selecting = s.selecting.is_none().then(HashSet::new);
        s.last = None;
        resize(c, n);
        cx.notify()
    }
    pub(super) fn delete_paragraphs(
        &mut self,
        (i, n): (usize, usize),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self
            .ai
            .chats
            .get_mut(&i)
            .and_then(|c| c.revisions.get_mut(&n))
        else {
            return;
        };
        if s.saving || s.selecting.as_ref().is_none_or(|v| v.is_empty()) {
            return;
        }
        let Some(picked) = s.selecting.take() else {
            return;
        };
        s.push(s.active.0, s.active.1);
        s.draft.delete_selection(&picked);
        s.active = (
            s.draft
                .rows
                .iter()
                .position(|r| !r.locked)
                .unwrap_or_default(),
            0,
        );
        s.focus.focus(w, cx);
        s.rerender(i, n, cx);
        self.store_revision(i, n, cx);
        cx.notify()
    }
    pub(crate) fn revision_key(
        &mut self,
        k: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((i, n, index, entity, pos)) = self.ai.chats.iter().find_map(|(&i, c)| {
            c.revisions.iter().find_map(|(&n, s)| {
                if let Some(f) = s
                    .field
                    .as_ref()
                    .filter(|f| f.entity.focus_handle(cx).is_focused(w))
                {
                    let e = f.entity.read(cx);
                    return (!e.is_composing()).then(|| {
                        (
                            i,
                            n,
                            f.index,
                            Some(f.entity.clone()),
                            decode_offset(e.tokens(), e.cursor()),
                        )
                    });
                }
                s.focus
                    .is_focused(w)
                    .then_some((i, n, s.active.0, None, s.active.1))
            })
        }) else {
            return false;
        };
        let key = k.key.as_str();
        if k.modifiers == Modifiers::control() && key == "s" {
            self.commit_revision(i, n, w, cx);
            return true;
        }
        if !k.modifiers.modified() && key == "escape" {
            let state = &self.ai.chats[&i].revisions[&n];
            if state.selecting.is_some() {
                self.toggle_paragraph_mode((i, n), w, cx)
            } else if entity.is_some() {
                let c = self.ai.chats.get_mut(&i).unwrap();
                let s = c.revisions.get_mut(&n).unwrap();
                s.active = (index, pos);
                s.focus.focus(w, cx);
                s.field = None;
                s.rerender(i, n, cx);
                resize(c, n);
                cx.notify()
            }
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
        let mut join_left = None;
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
            s.selecting = None;
            Some((p.index, p.at))
        } else {
            let Some(entity) = entity else { return false };
            let input = entity.read(cx);
            let selected = input.selected_range();
            let tokens = input.tokens();
            let selection =
                decode_offset(tokens, selected.start)..decode_offset(tokens, selected.end);
            let left = tokens.partition_point(|s| s.range().end <= selected.start);
            let plain = !k.modifiers.modified();
            let empty = s.draft.rows[index].text.trim().is_empty();
            if plain
                && !empty
                && selected.is_empty()
                && matches!(key, "delete" | "backspace")
                && let Some(at) = s
                    .field
                    .as_ref()
                    .unwrap()
                    .objects
                    .neighbor(input.cursor(), key == "backspace")
            {
                entity.update(cx, |e, cx| e.set_selected_range(at..at, cx));
                return true;
            }
            if !selected.is_empty()
                && (key == "enter" || plain && matches!(key, "delete" | "backspace"))
            {
                let layout = Objects::new(&s.draft.rows[index]);
                let start = layout.expand(selected.clone()).start;
                let left = (start - layout.source(start)) / OBJECT.len();
                s.push(index, pos);
                let (target, caret) = layout.replace(
                    &mut s.draft,
                    index,
                    selected,
                    if key == "enter" { "\n" } else { "" },
                );
                let (target, caret, links) =
                    if !empty && target == index && s.draft.rows[index].text.trim().is_empty() {
                        let (j, at) = s.draft.remove(index, true).unwrap();
                        (j, at, None)
                    } else {
                        (target, caret, Some(if target == index { left } else { 0 }))
                    };
                s.rerender(i, n, cx);
                self.store_revision(i, n, cx);
                self.focus_revision_at((i, n), (target, caret, links), w, cx);
                return true;
            }
            if plain && selected.is_empty() && matches!(key, "left" | "right" | "up" | "down") {
                let forward = matches!(key, "down" | "right");
                let edge = if forward { input.text().len() } else { 0 };
                let at = input.cursor();
                if at != edge {
                    if matches!(key, "left" | "right") {
                        return false;
                    }
                    let Some((line, last)) = input
                        .range_to_bounds(&(at..at))
                        .zip(input.range_to_bounds(&(edge..edge)))
                    else {
                        return false;
                    };
                    if (line.top() - last.top()).abs() >= px(1.) {
                        return false;
                    }
                }
                let Some(to) = index.checked_add_signed(if forward { 1 } else { -1 }) else {
                    return false;
                };
                let Some(row) = s.draft.rows.get(to) else {
                    return false;
                };
                if row.locked {
                    s.focus.focus(w, cx);
                    return true;
                }
                let end = if forward { 0 } else { row.text.len() };
                self.focus_revision((i, n), to, end, w, cx);
                return true;
            }
            let back = key == "backspace" && selected.is_empty() && (empty || input.cursor() == 0);
            let forward = key == "delete"
                && selected.is_empty()
                && (empty || input.cursor() == input.text().len());
            if key != "enter" && !(plain && (back || forward)) {
                return false;
            }
            // At the outer edge an empty row stays editable. Do not
            // clear the redo history when a join cannot take place.
            if key != "enter"
                && index
                    .checked_add_signed(if back { -1 } else { 1 })
                    .and_then(|j| s.draft.rows.get(j))
                    .is_none_or(|adjacent| {
                        adjacent.segment_id != s.draft.rows[index].segment_id
                            || (!empty && adjacent.locked)
                    })
            {
                return true;
            }
            s.push(index, pos);
            if key == "enter" {
                let layout = Objects::new(&s.draft.rows[index]);
                if layout.touches(&selected) {
                    Some(layout.replace(&mut s.draft, index, selected, "\n"))
                } else {
                    s.draft.split(index, selection, left)
                }
            } else {
                s.draft.join(index, back).map(|(j, at, left)| {
                    join_left = left;
                    (j, at)
                })
            }
        };
        if let Some((j, at)) = next {
            s.rerender(i, n, cx);
            self.store_revision(i, n, cx);
            self.focus_revision_at((i, n), (j, at, join_left), w, cx)
        } else {
            s.undo.pop();
        }
        true
    }
}

impl Editing {
    pub(in crate::ai) fn field_focused(&self, w: &Window, cx: &App) -> bool {
        self.focus.is_focused(w)
            || self
                .field
                .as_ref()
                .is_some_and(|f| f.entity.focus_handle(cx).is_focused(w))
    }
}
