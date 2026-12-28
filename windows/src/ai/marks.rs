//! User-created bookmarks live with the conversation. Viewport restoration
//! and reading positions never create entries.
use super::*;
use gpui_component::{
    WindowExt,
    dialog::DialogButtonProps,
    input::Input,
    menu::{PopupMenu, PopupMenuItem},
    text::TextViewState,
};
use std::{cell::Cell, ops::Range, rc::Rc};
mod line;
mod panel;
mod selection;
pub(super) use line::Line;
pub(super) use selection::{Capture, revision};
pub(super) use selection::{Region, Rich};
struct ContextSelection {
    offset: usize,
    region: Region,
    selection: Option<Capture>,
    paragraph: Option<String>,
    state: Entity<TextViewState>,
}
#[derive(Clone)]
struct Entry {
    id: String,
    label: String,
    quote: String,
    n: usize,
    s: Option<usize>,
    start: Option<usize>,
}
#[derive(Default)]
pub(super) struct Shelf {
    entries: Vec<Entry>,
    surface: Option<panel::Surface>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    drag: Option<panel::Drag>,
    pub(super) jump: Option<(Region, usize, u64)>,
    sequence: u64,
}
pub(super) fn utf8(s: &str, offset: usize) -> Option<usize> {
    let mut remaining = offset;
    for (i, c) in s.char_indices() {
        if remaining == 0 {
            return Some(i);
        }
        remaining = remaining.checked_sub(c.len_utf16())?;
    }
    (remaining == 0).then_some(s.len())
}
pub(super) fn resolve(source: &str, b: &Value) -> Option<usize> {
    let a = &b["Anchor"];
    let needle = a["gpuiSource"]
        .as_str()
        .unwrap_or_else(|| text(&a["Quote"]));
    if needle.is_empty() {
        return None;
    }
    let offset = a["TextOffset"]
        .as_u64()
        .or_else(|| a["Offset"].as_u64())
        .and_then(|v| utf8(source, v as usize));
    if let Some(at) = offset
        && source[at..].starts_with(needle)
        && a["Revision"] == revision(source)
    {
        return Some(at);
    }
    let before = text(&b["ContextBefore"]);
    let after = text(&b["ContextAfter"]);
    let mut best = None;
    let mut high = None;
    for (at, _) in source.match_indices(needle) {
        let score = source[..at]
            .chars()
            .rev()
            .zip(before.chars().rev())
            .take_while(|(a, b)| a == b)
            .count()
            + source[at + needle.len()..]
                .chars()
                .zip(after.chars())
                .take_while(|(a, b)| a == b)
                .count();
        if high.is_none_or(|v| v < score) {
            high = Some(score);
            best = Some(at)
        } else if high == Some(score) {
            best = None
        }
    }
    best
}
fn entries(b: &Book, i: usize, rows: &[Row]) -> Vec<Entry> {
    let marks = array(&b.header(i)["Bookmarks"]);
    if marks.is_empty() {
        return vec![];
    }
    let turns = b.turns(i);
    let mut indices = HashMap::new();
    for (n, t) in turns.iter().enumerate() {
        indices.entry(text(&t["Id"])).or_insert(n);
    }
    let mut out = marks
        .iter()
        .filter_map(|m| {
            let a = &m["Anchor"];
            let label = text(&m["Label"]).trim();
            if label.is_empty() {
                return None;
            }
            let n = *indices.get(text(&a["TurnId"]))?;
            let location = revision::link_at(&turns[n], &format!("bookmark:{}", text(&m["Id"])));
            let id = location
                .as_ref()
                .map_or_else(|| text(&a["SegmentId"]), |l| l.0.as_str());
            let (s, src) = if matches!(id, "@question:0" | "@question:1") {
                (None, text(&turns[n]["Question"]))
            } else {
                let segs = &rows.get(n)?.form.segments;
                let s = segs.iter().position(|s| s.id == id)?;
                (Some(s), segs[s].text.as_str())
            };
            Some(Entry {
                id: text(&m["Id"]).into(),
                label: label.into(),
                quote: text(&a["Quote"]).to_owned(),
                n,
                s,
                start: location.map(|l| l.1).or_else(|| resolve(src, m)),
            })
        })
        .collect::<Vec<_>>();
    out.sort_by_key(|m| (m.n, m.s, m.start));
    out
}
impl Shelf {
    pub(super) fn new(b: &Book, i: usize, rows: &[Row]) -> Self {
        Self {
            entries: entries(b, i, rows),
            ..Default::default()
        }
    }
}
impl Workspace {
    fn mark_positions(
        &self,
        region: Region,
        range: &Range<usize>,
    ) -> Vec<(usize, Option<u64>, Hsla)> {
        let Some(chat) = self.ai.chats.get(&region.i) else {
            return vec![];
        };
        let shelf = &chat.marks;
        let mut points: Vec<_> = shelf
            .entries
            .iter()
            .filter(|e| e.n == region.n && e.s == region.s)
            .filter_map(|e| {
                let at = e.start.filter(|at| range.contains(at))?;
                let token = shelf
                    .jump
                    .filter(|(r, a, _)| *r == region && *a == at)
                    .map(|(_, _, t)| t);
                Some((at, token, self.p.heading))
            })
            .collect();
        if let Some((r, at, t)) = shelf.jump
            && r == region
            && range.contains(&at)
            && !points.iter().any(|(p, _, _)| *p == at)
        {
            points.push((at, Some(t), self.p.accent))
        }
        points
    }
    pub(super) fn reveal_excerpt(
        &mut self,
        region: Region,
        start: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.ai.chats.get_mut(&region.i) else {
            return;
        };
        c.marks.sequence = c.marks.sequence.wrapping_add(1);
        c.marks.jump = Some((region, start, c.marks.sequence));
        self.ai.jump = None;
        self.reveal_chat_position(region.i, region.n, region.s.map(|s| (s, start)), w, cx);
        cx.notify()
    }
    fn center_mark(
        &mut self,
        region: Region,
        token: u64,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.ai.chats.get_mut(&region.i) else {
            return;
        };
        if c.marks
            .jump
            .is_some_and(|(r, _, t)| r == region && t == token)
        {
            c.marks.jump = None;
            let list = &c.viewport.list;
            list.scroll_by(bounds.center().y - list.viewport_bounds().center().y);
            cx.notify()
        }
    }
    fn goto_mark(&mut self, i: usize, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.ai.chats.get_mut(&i) else {
            return;
        };
        c.marks.surface = None;
        let Some(entry) = c.marks.entries.iter().find(|e| e.id == id).cloned() else {
            return;
        };
        let Some(start) = entry.start else {
            c.status = "未能定位书签，原内容可能已变化。".into();
            cx.notify();
            return;
        };
        let region = Region {
            i,
            n: entry.n,
            s: entry.s,
        };
        self.reveal_excerpt(region, start, w, cx)
    }
    fn change_marks(
        &mut self,
        i: usize,
        update: impl FnOnce(&mut Vec<Value>),
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let b = self.ai.book.as_mut().unwrap();
        let h = b.edit_header(i);
        if h["Bookmarks"].is_null() {
            h["Bookmarks"] = json!([])
        }
        if let Some(items) = h["Bookmarks"].as_array_mut() {
            update(items);
            c.marks.entries = entries(b, i, &c.rows);
            if let Err(err) = b.save() {
                c.status = format!("保存书签失败。{err:#}")
            }
        } else {
            c.status = "无法读取书签列表。".into()
        }
        cx.notify()
    }
    fn add_mark(&mut self, mut selection: Capture, label: &str, cx: &mut Context<Self>) -> bool {
        let label = label.trim();
        let region = selection.region;
        let i = region.i;
        if label.is_empty() || label.encode_utf16().count() > 120 {
            return false;
        }
        let Some(book) = &self.ai.book else {
            return false;
        };
        let a = &selection.mark["Anchor"];
        if !self.ai.chats.contains_key(&i)
            || book.id(i) != selection.conversation
            || book
                .turns(i)
                .get(region.n)
                .is_none_or(|t| t["Id"] != a["TurnId"])
            || region
                .source(self)
                .is_none_or(|s| revision(s) != a["Revision"])
        {
            self.message = "无法添加标签，请重新选择文字。".into();
            cx.notify();
            return true;
        }
        selection.mark["Label"] = json!(label);
        self.change_marks(i, |v| v.push(selection.mark), cx);
        true
    }
    fn mark_dialog(&self, selection: Capture, w: &mut Window, cx: &mut Context<Self>) {
        let prefix = text(&selection.mark["Anchor"]["Quote"])
            .trim()
            .chars()
            .take(40)
            .collect::<String>();
        let field = cx.new(|cx| InputState::new(w, cx).default_value(prefix));
        let edit = field.clone();
        let owner = cx.weak_entity();
        w.open_alert_dialog(cx, move |d, _, _| {
            let edit = edit.clone();
            let owner = owner.clone();
            let selection = selection.clone();
            d.title("添加标签")
                .width(px(380.))
                .confirm()
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("添加")
                        .cancel_text("取消"),
                )
                .child("标签名称")
                .child(Input::new(&edit).aria_label("标签名称"))
                .on_ok(move |_, _, cx| {
                    let label = edit.read(cx).value();
                    owner
                        .update(cx, |ws, cx| ws.add_mark(selection.clone(), &label, cx))
                        .unwrap_or(true)
                })
        });
        w.on_next_frame(move |w, cx| {
            field.update(cx, |s, cx| {
                s.focus(w, cx);
                s.select_all(w, cx)
            })
        })
    }
    fn mark_context(
        &mut self,
        context: ContextSelection,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ContextSelection {
            offset,
            region,
            selection,
            paragraph,
            state,
        } = context;
        let Some(c) = self.ai.chats.get(&region.i) else {
            return;
        };
        let question = region.s.is_none();
        let available=selection.is_some()&&(!c.pending.as_ref().is_some_and(|(n,_)|*n==region.n)||question&&array(&self.ai.book.as_ref().unwrap().turns(region.i)[region.n]["SentAnnotations"]).is_empty());
        let quote = selection
            .as_ref()
            .map(|s| text(&s.mark["Anchor"]["Quote"]).to_owned());
        let owner = cx.weak_entity();
        let follow = selection
            .clone()
            .filter(|_| !question && c.pending.is_none());
        let host = owner.clone();
        let annotate = (!question).then(|| {
            annotation::Actions::new(
                self,
                region.i,
                selection.clone(),
                !c.pending.as_ref().is_some_and(|(n, _)| *n == region.n),
                pos,
                cx,
            )
        });
        let revision = self.revision_actions(region.i, region.n, region.s.map(|s| (s, offset)), cx);
        let menu = PopupMenu::build(w, cx, move |menu, w, cx| {
            let menu = if let Some(actions) = annotate {
                actions.add(menu, w, cx).item(
                    PopupMenuItem::new("开辟新会话")
                        .disabled(follow.is_none())
                        .on_click(move |_, w, cx| {
                            if let Some(sel) = follow.clone() {
                                let _ = host.update(cx, |ws, cx| ws.fork_chat(sel, w, cx));
                            }
                        }),
                )
            } else {
                menu
            };
            let menu = menu
                .item(
                    PopupMenuItem::new(if question {
                        "为所选内容添加标签"
                    } else {
                        "添加标签"
                    })
                    .disabled(!available)
                    .on_click(move |_, w, cx| {
                        if let Some(selection) = selection.clone() {
                            let _ = owner.update(cx, |ws, cx| ws.mark_dialog(selection, w, cx));
                        }
                    }),
                )
                .item(
                    PopupMenuItem::new(if question { "复制" } else { "复制所选" })
                        .disabled(quote.is_none())
                        .on_click(move |_, _, cx| {
                            if let Some(q) = &quote {
                                cx.write_to_clipboard(ClipboardItem::new_string(q.clone()))
                            }
                        }),
                );
            if question {
                menu.item(
                    PopupMenuItem::new("全选")
                        .on_click(move |_, _, cx| state.update(cx, |s, cx| s.select_all(cx))),
                )
            } else {
                revision(
                    menu.item(
                        PopupMenuItem::new("复制所在段落")
                            .disabled(paragraph.is_none())
                            .on_click(move |_, _, cx| {
                                if let Some(q) = &paragraph {
                                    cx.write_to_clipboard(ClipboardItem::new_string(q.clone()))
                                }
                            }),
                    ),
                )
            }
        });
        self.open_context(menu, pos, w, cx)
    }
    pub(super) fn open_context(
        &mut self,
        menu: Entity<PopupMenu>,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        menu.focus_handle(cx).focus(w, cx);
        let dismiss = cx.subscribe_in(&menu, w, |this, target, _: &DismissEvent, _, cx| {
            if this.ai.popup.as_ref().is_some_and(|m| &m.entity == target) {
                this.ai.popup = None;
                cx.notify()
            }
        });
        self.ai.popup = Some(view::Menu {
            entity: menu,
            pos,
            _dismiss: dismiss,
        });
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn resolve_uses_utf16_then_unique_context() {
        let src = "🍎甲段。乙段。";
        let mut b = json!({"Anchor":{"Quote":"段", "TextOffset":6, "Revision":revision(src)}});
        assert_eq!(utf8(src, 1), None);
        assert_eq!(resolve(src, &b), src.rfind('段'));
        let moved = format!("前言：{src}");
        assert_eq!(resolve(&moved, &b), None);
        b["ContextBefore"] = json!("乙");
        assert_eq!(resolve(&moved, &b), moved.rfind('段'));
        assert_eq!(resolve("没有原文", &b), None);
    }
}
