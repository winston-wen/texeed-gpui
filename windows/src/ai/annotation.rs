//! Draft annotations belong to the chosen target conversation, even while
//! their source is visible in another pane. A popup edits one entry by ID.
use super::*;
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use marks::{Capture, Region};
use std::collections::HashSet;
const ACTIVE: &str = "回答批注模式：选择文字或内容区域；Esc 退出。";
const EXIT: &str = "已退出回答批注模式。";
#[derive(Default)]
pub(super) struct Notes {
    pub(super) locations: document::Locations,
    pub(super) pdf: document::pdf::Selection,
    pub(super) marking: Option<(Key, usize)>,
    popup: Option<Popup>,
    collapsed: HashSet<String>,
    expanded: HashSet<String>,
    hint: Option<Task<()>>,
}
struct Popup {
    source: Key,
    target: usize,
    id: String,
    pos: Point<Pixels>,
    editor: Entity<TextareaState>,
    _sub: Subscription,
    document: bool,
    delete: Option<Task<()>>,
}
impl Notes {
    pub(super) fn paste_target(&self, w: &Window, cx: &App) -> Option<(usize, String)> {
        let p = self.popup.as_ref()?;
        p.editor
            .read(cx)
            .focus_handle(cx)
            .is_focused(w)
            .then(|| (p.target, p.id.clone()))
    }
    pub(super) fn close(&mut self, i: usize) {
        if self
            .marking
            .is_some_and(|(a, b)| a == Key::Chat(i) || b == i)
        {
            self.marking = None
        }
        if self
            .popup
            .as_ref()
            .is_some_and(|p| p.source == Key::Chat(i) || p.target == i)
        {
            self.popup = None
        }
    }
}
pub(super) fn targets(layout: &dock::Layout, preferred: usize) -> Vec<usize> {
    fn collect(node: &dock::Node, out: &mut Vec<usize>) {
        match &node.kind {
            dock::Kind::Vacant => (),
            dock::Kind::Leaf(g) => out.extend(
                g.keys
                    .iter()
                    .filter_map(|k| if let Key::Chat(i) = k { Some(*i) } else { None }),
            ),
            dock::Kind::Split { children, .. } => {
                for n in children.iter() {
                    collect(n, out)
                }
            }
        }
    }
    let mut out = vec![];
    if let Some(root) = &layout.root {
        collect(root, &mut out)
    }
    if let Some(pos) = out.iter().position(|i| *i == preferred) {
        out[..=pos].rotate_right(1)
    }
    out
}
pub(super) fn titles(names: &[String]) -> Vec<String> {
    let names = names
        .iter()
        .map(|s| {
            let s = s.trim();
            if s.is_empty() {
                "新对话".into()
            } else {
                s.graphemes(true).take(5).collect::<String>()
            }
        })
        .collect::<Vec<_>>();
    let mut count = HashMap::<&str, usize>::new();
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let suffix = if names.iter().filter(|s| *s == name).count() > 1 {
                let n = count.entry(name).or_default();
                *n += 1;
                format!("（{n}）")
            } else {
                String::new()
            };
            if i < 3 {
                format!("批注到会话“{name}”{suffix}")
            } else {
                format!("{name}{suffix}")
            }
        })
        .collect()
}
fn entry_for(b: &Book, i: usize, id: &str) -> Option<usize> {
    array(&b.header(i)["Entries"])
        .iter()
        .position(|e| e["Id"] == id)
}
pub(super) struct Actions {
    owner: WeakEntity<Workspace>,
    i: usize,
    choices: Vec<(usize, String, String)>,
    hit: Option<Capture>,
    enabled: bool,
    marking: bool,
    collapse: Option<bool>,
    pos: Point<Pixels>,
}
impl Actions {
    pub(super) fn new(
        ws: &Workspace,
        i: usize,
        hit: Option<Capture>,
        enabled: bool,
        pos: Point<Pixels>,
        cx: &Context<Workspace>,
    ) -> Self {
        let indices = targets(&ws.layout, i);
        let b = ws.ai.book.as_ref().unwrap();
        let full = indices
            .iter()
            .map(|&j| text(&b.header(j)["Title"]).to_owned())
            .collect::<Vec<_>>();
        let labels = if full.len() == 1 {
            vec!["批注到当前会话".into()]
        } else {
            titles(&full)
        };
        let choices = indices
            .into_iter()
            .zip(labels)
            .zip(full)
            .map(|((j, label), name)| (j, label, name))
            .collect();
        let ids = ws.note_ids(i);
        Self {
            owner: cx.weak_entity(),
            i,
            hit,
            enabled,
            choices,
            pos,
            marking: ws.marking(i),
            collapse: (!ids.is_empty())
                .then(|| ids.iter().any(|id| !ws.ai.notes.collapsed.contains(id))),
        }
    }
    pub(super) fn add(
        self,
        mut menu: PopupMenu,
        w: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let i = self.i;
        let pos = self.pos;
        let owner = self.owner;
        let host = owner.clone();
        let build = move |(j, label, name): (usize, String, String)| {
            let capture = self.hit.clone();
            let host = host.clone();
            let hint = name.clone();
            PopupMenuItem::element(move |_, _| {
                let hint = hint.clone();
                div()
                    .id(("note-destination", j))
                    .child(label.clone())
                    .tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
            })
            .accessibility_label(name)
            .disabled(!self.enabled)
            .on_click(move |_, w, cx| {
                let _ = host.update(cx, |ws, cx| {
                    if let Some(sel) = capture.clone() {
                        ws.add_answer_note(sel, j, pos, w, cx)
                    } else {
                        ws.begin_marking(i, j, w, cx)
                    }
                });
            })
        };
        let mut items = self.choices;
        let overflow = items.split_off(items.len().min(3));
        for item in items {
            menu = menu.item(build(item))
        }
        if !overflow.is_empty() {
            menu = menu.submenu("批注到会话", w, cx, move |mut child, _, _| {
                for item in &overflow {
                    child = child.item(build(item.clone()))
                }
                child
            });
        }
        if self.marking {
            let host = owner.clone();
            menu = menu.item(
                PopupMenuItem::new("退出批注模式").on_click(move |_, _, cx| {
                    let _ = host.update(cx, |ws, cx| ws.stop_marking(cx));
                }),
            )
        }
        if let Some(hide) = self.collapse {
            menu = menu.item(
                PopupMenuItem::new(if hide {
                    "收起全部批注便签"
                } else {
                    "显示全部批注便签"
                })
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |ws, cx| {
                        for id in ws.note_ids(i) {
                            if hide {
                                ws.ai.notes.collapsed.insert(id);
                            } else {
                                ws.ai.notes.collapsed.remove(&id);
                            }
                        }
                        ws.remeasure_notes(i, cx)
                    });
                }),
            )
        }
        menu
    }
}
impl Workspace {
    fn note_ids(&self, i: usize) -> Vec<String> {
        let b = self.ai.book.as_ref().unwrap();
        self.ai
            .chats
            .keys()
            .flat_map(|&j| {
                array(&b.header(j)["Entries"])
                    .iter()
                    .filter(move |e| owns(b, i, j, e) && !text(&e["Question"]).trim().is_empty())
            })
            .map(|e| text(&e["Id"]).to_string())
            .collect()
    }
    pub(super) fn marking(&self, i: usize) -> bool {
        self.ai
            .notes
            .marking
            .is_some_and(|(s, _)| s == Key::Chat(i))
    }
    fn begin_marking(&mut self, i: usize, target: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(c) = self.ai.chats.get_mut(&i) {
            c.viewport.focus.focus(w, cx);
            c.status = ACTIVE.into();
            self.ai.notes.marking = Some((Key::Chat(i), target));
            cx.notify()
        }
    }
    pub(crate) fn stop_marking(&mut self, cx: &mut Context<Self>) -> bool {
        let cleared = self.clear_pdf_drag(cx);
        let Some((key, _)) = self.ai.notes.marking.take() else {
            return cleared;
        };
        let Key::Chat(i) = key else {
            self.message = if key.preview() {
                "已退出 PDF AI 圈点"
            } else {
                "已退出源码 AI 批注"
            }
            .into();
            cx.notify();
            return true;
        };
        if let Some(c) = self.ai.chats.get_mut(&i)
            && c.status == ACTIVE
        {
            c.status = EXIT.into();
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_secs(3));
            self.ai.notes.hint = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |ws, cx| {
                    if let Some(c) = ws.ai.chats.get_mut(&i)
                        && c.status == EXIT
                    {
                        c.status.clear();
                        cx.notify()
                    }
                });
            }))
        }
        cx.notify();
        true
    }
    pub(super) fn mark_answer(
        &mut self,
        sel: Capture,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((Key::Chat(i), j)) = self.ai.notes.marking
            && i == sel.region.i
        {
            self.add_answer_note(sel, j, pos, w, cx)
        }
    }
    fn add_answer_note(
        &mut self,
        sel: Capture,
        j: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let i = sel.region.i;
        if self.layout.owner(Key::Chat(j)).is_none() {
            self.message = "批注目标会话已关闭。".into();
            cx.notify();
            return;
        }
        if sel.region.s.is_none()
            || !sel
                .region
                .source(self)
                .is_some_and(|s| marks::revision(s) == sel.mark["Anchor"]["Revision"])
        {
            return;
        }
        let Some(b) = &mut self.ai.book else { return };
        if b.id(i) != sel.conversation {
            return;
        }
        let mut anchor = sel.mark["Anchor"].clone();
        anchor["CapturedRevisionId"] = array(&b.turns(i)[sel.region.n]["RevisionHistory"])
            .last()
            .and_then(|r| r["Id"].as_str())
            .unwrap_or("original")
            .into();
        let before = &sel.mark["ContextBefore"];
        let after = &sel.mark["ContextAfter"];
        anchor["PreviewBefore"] = before.clone();
        anchor["PreviewAfter"] = after.clone();
        let id = uid();
        let e = json!({"Id":id,"Title":"AI 回答批注","AnswerAnchor":anchor,"Question":"","Selected":true,
            branch::META:{"Version":1,"SourceConversationId":b.id(i),"ContextBefore":before,"ContextAfter":after}});
        let entries = &mut b.edit_header(j)["Entries"];
        if entries.is_null() {
            *entries = json!([])
        }
        let Some(items) = entries.as_array_mut() else {
            return;
        };
        items.push(e);
        self.remeasure_notes(i, cx);
        self.save_chat_later(cx);
        self.edit_note(Key::Chat(i), j, &id, pos, w, cx)
    }
    pub(super) fn remeasure_notes(&self, i: usize, cx: &mut Context<Self>) {
        if let Some(c) = self.ai.chats.get(&i)
            && let Some(b) = &self.ai.book
        {
            let mut affected = HashSet::new();
            for &j in self.ai.chats.keys() {
                for e in array(&b.header(j)["Entries"]) {
                    if owns(b, i, j, e)
                        && let Some(n) = b
                            .turns(i)
                            .iter()
                            .position(|t| t["Id"] == e["AnswerAnchor"]["TurnId"])
                    {
                        affected.insert(folding::visible(&c.viewport.items, n));
                    }
                }
            }
            for ix in affected {
                c.viewport.list.remeasure_items(ix..ix + 1)
            }
        }
        cx.notify()
    }
}
fn owns(b: &Book, i: usize, j: usize, e: &Value) -> bool {
    let meta = &e[branch::META];
    e["AnswerAnchor"].is_object()
        && e[branch::LOCK] != true
        && e["Title"] != "追问出处"
        && (if meta.is_null() {
            i == j
        } else {
            meta["SourceConversationId"] == b.id(i)
        })
}

impl Workspace {
    pub(super) fn edit_note(
        &mut self,
        i: Key,
        j: usize,
        id: &str,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(book) = self.ai.book.as_ref() else {
            return;
        };
        let Some(k) = entry_for(book, j, id) else {
            return;
        };
        let value = text(&book.header(j)["Entries"][k]["Question"]).to_owned();
        let end = value.len();
        let editor = cx.new(|cx| {
            TextareaState::new(w, cx)
                .auto_grow(3, 8)
                .default_value(value)
        });
        let key = id.to_string();
        let sub = cx.subscribe(&editor, move |ws, e, event: &InputEvent, cx| {
            if !matches!(event, InputEvent::Change) {
                return;
            }
            let Some(b) = &mut ws.ai.book else { return };
            let Some(k) = entry_for(b, j, &key) else {
                return;
            };
            b.edit_header(j)["Entries"][k]["Question"] = json!(e.read(cx).value().to_string());
            if let Key::Chat(source) = i {
                ws.remeasure_notes(source, cx)
            }
            ws.save_chat_later(cx)
        });
        self.ai.notes.popup = Some(Popup {
            source: i,
            target: j,
            id: id.to_string(),
            pos,
            editor: editor.clone(),
            _sub: sub,
            document: document::is_note(&book.header(j)["Entries"][k]),
            delete: None,
        });
        w.on_next_frame(move |w, cx| {
            editor.update(cx, |e, cx| {
                e.focus(w, cx);
                e.set_selected_range(end..end, cx)
            })
        });
        cx.notify()
    }
    fn finish_note(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.ai.flush() {
            self.message = format!("保存批注失败。{err:#}");
            cx.notify();
            return;
        }
        if let Some(note) = self.ai.notes.popup.take() {
            match note.source {
                Key::Chat(i) => {
                    if let Some(c) = self.ai.chats.get(&i) {
                        c.viewport.focus.focus(w, cx)
                    }
                }
                _ => self.focus_view(w, cx),
            }
        }
        cx.notify()
    }
    fn trash_note(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &mut self.ai.notes.popup else {
            return;
        };
        if p.delete.is_none() {
            let wait = if p.document {
                // SAFETY: the Windows setting is read-only and takes no pointers.
                let ms = unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime()
                };
                std::time::Duration::from_millis(u64::from(ms))
            } else {
                std::time::Duration::from_secs(4)
            };
            let timer = cx.background_executor().timer(wait);
            p.delete = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |ws, cx| {
                    if let Some(p) = &mut ws.ai.notes.popup {
                        p.delete = None;
                        cx.notify()
                    }
                });
            }));
            cx.notify();
            return;
        }
        let (i, j, id) = (p.source, p.target, p.id.clone());
        let Some(b) = &mut self.ai.book else { return };
        let Some(k) = entry_for(b, j, &id) else {
            return;
        };
        let Some(items) = b.edit_header(j)["Entries"].as_array_mut() else {
            return;
        };
        if items[k][branch::LOCK] == true {
            return;
        }
        let removed = items.remove(k);
        if let Err(err) = b.save() {
            b.edit_header(j)["Entries"]
                .as_array_mut()
                .unwrap()
                .insert(k, removed);
            self.message = format!("删除批注失败。{err:#}");
            cx.notify();
            return;
        }
        if let Key::Chat(i) = i
            && let Some(c) = self.ai.chats.get(&i)
            && let Some(n) = b
                .turns(i)
                .iter()
                .position(|t| t["Id"] == removed["AnswerAnchor"]["TurnId"])
        {
            let ix = folding::visible(&c.viewport.items, n);
            c.viewport.list.remeasure_items(ix..ix + 1)
        }
        self.ai.notes.expanded.remove(&id);
        self.ai.notes.collapsed.remove(&id);
        if let Key::Chat(i) = i {
            self.remeasure_notes(i, cx)
        }
        self.finish_note(w, cx)
    }
    pub(crate) fn annotation_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(p) = &self.ai.notes.popup {
            if !p.editor.read(cx).is_composing()
                && (key.key == "escape"
                    || key.key == "enter" && key.modifiers == Modifiers::control())
            {
                self.finish_note(w, cx);
                return true;
            }
        } else if key.key == "escape" {
            return self.stop_marking(cx);
        }
        false
    }
    pub(crate) fn annotation_layer(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let note = self.ai.notes.popup.as_ref()?;
        let b = self.ai.book.as_ref()?;
        let k = entry_for(b, note.target, &note.id)?;
        let p = self.p;
        let title = format!("批注到会话“{}”", self.ai.title(note.target));
        let entry = &b.header(note.target)["Entries"][k];
        let quote = document::description(entry);
        let panel = v_flex()
            .id("annotation-popup")
            .occlude()
            .w(px(364.))
            .p_3()
            .gap_2()
            .bg(p.raised)
            .border_1()
            .border_color(p.line)
            .rounded_lg()
            .shadow_md()
            .text_size(px(14.))
            .line_height(px(22.))
            .text_color(p.ink)
            .on_mouse_down_out(cx.listener(|ws, _, _, cx| {
                ws.ai.notes.popup = None;
                cx.notify()
            }))
            .child(div().text_ellipsis().child(title))
            .child(div().text_ellipsis().text_color(p.muted).child(quote))
            .child(
                div()
                    .relative()
                    .child(Textarea::new(&note.editor).aria_label("批注说明"))
                    .when(self.settings.replace_currency_symbols, |d| {
                        d.child(crate::typing::composer_layer(&note.editor))
                    }),
            )
            .when(!array(&entry["Images"]).is_empty(), |d| {
                d.child(self.pasted_images(note.target, entry, paste::Place::Popup, cx))
            })
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Button::new("delete-note")
                            .small()
                            .ghost()
                            .label(if !note.document && note.delete.is_some() {
                                "再点一下删除"
                            } else {
                                "🗑"
                            })
                            .tooltip(if note.document {
                                "双击删除批注"
                            } else {
                                "删除批注"
                            })
                            .on_click(cx.listener(|ws, _, w, cx| ws.trash_note(w, cx))),
                    )
                    .child(
                        Button::new("save-note")
                            .small()
                            .primary()
                            .label("✓ 完成")
                            .tooltip("保存并关闭浮窗\nCtrl+Enter")
                            .on_click(cx.listener(|ws, _, w, cx| ws.finish_note(w, cx))),
                    ),
            );
        Some(
            deferred(
                anchored()
                    .position(note.pos + point(px(6.), px(8.)))
                    .snap_to_window_with_margin(px(12.))
                    .child(panel),
            )
            .into_any_element(),
        )
    }
}
pub(super) struct Note {
    j: usize,
    id: String,
    no: usize,
    body: String,
    hidden: bool,
    expanded: bool,
    long: bool,
}
impl Workspace {
    pub(super) fn notes_for(&self, region: Region, range: &std::ops::Range<usize>) -> Vec<Note> {
        let Some(s) = region.s else { return vec![] };
        let b = self.ai.book.as_ref().unwrap();
        let i = region.i;
        let Some(chat) = self.ai.chats.get(&i) else {
            return vec![];
        };
        let t = &b.turns(i)[region.n];
        let segment = &chat.rows[region.n].form.segments[s];
        let mut notes = vec![];
        for &j in self.ai.chats.keys() {
            for (index, e) in array(&b.header(j)["Entries"]).iter().enumerate() {
                let a = &e["AnswerAnchor"];
                if a["TurnId"] != t["Id"] || a["SegmentId"] != segment.id || !owns(b, i, j, e) {
                    continue;
                }
                let loc = json!({"Anchor":a,"ContextBefore":a["PreviewBefore"],"ContextAfter":a["PreviewAfter"]});
                let Some(at) = marks::resolve(&segment.text, &loc) else {
                    continue;
                };
                if !range.contains(&at) {
                    continue;
                }
                let id = text(&e["Id"]).to_owned();
                let body = text(&e["Question"]).trim();
                let expanded = self.ai.notes.expanded.contains(&id);
                let long = body.graphemes(true).nth(150).is_some();
                let hidden = self.ai.notes.collapsed.contains(&id) || body.is_empty();
                notes.push(Note {
                    j,
                    id,
                    no: index + 1,
                    hidden,
                    expanded,
                    long,
                    body: if long && !expanded {
                        body.graphemes(true).take(150).collect::<String>() + "…"
                    } else {
                        body.to_owned()
                    },
                })
            }
        }
        notes.sort_by_key(|note| (note.j, note.no));
        notes
    }
}
pub(super) fn beside(
    view: Div,
    notes: Vec<Note>,
    region: Region,
    owner: WeakEntity<Workspace>,
    cx: &App,
) -> AnyElement {
    if notes.is_empty() {
        return view.into_any_element();
    }
    let Ok((p, wide)) = owner.read_with(cx, |ws, _| {
        (
            ws.p,
            ws.layout
                .owner(Key::Chat(region.i))
                .is_some_and(|(r, _)| r.bounds.get().size.width >= px(760.)),
        )
    }) else {
        return view.into_any_element();
    };
    let i = region.i;
    let mut column = v_flex().gap_1().flex_none().when(wide, |d| d.w(px(208.)));
    for note in notes {
        let j = note.j;
        let id = note.id;
        let key = id.clone();
        let host = owner.clone();
        let badge = Button::new(SharedString::from(format!("bubble-{id}")))
            .xsmall()
            .ghost()
            .label(note.no.to_string())
            .tooltip(if note.hidden {
                "显示批注"
            } else {
                "收起批注"
            })
            .on_click(move |e, w, cx| {
                let _ = host.update(cx, |ws, cx| {
                    if note.hidden {
                        ws.ai.notes.collapsed.remove(&key);
                        ws.edit_note(Key::Chat(i), j, &key, e.position(), w, cx)
                    } else {
                        ws.ai.notes.collapsed.insert(key.clone());
                    }
                    ws.remeasure_notes(i, cx)
                });
            });
        let mut item = v_flex()
            .gap_1()
            .rounded_md()
            .px_2()
            .py_1()
            .bg(p.code)
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(p.ink);
        let mut bar = h_flex().gap_1().child(badge);
        if note.long && !note.hidden {
            let host = owner.clone();
            let key = id.clone();
            bar = bar.child(
                Button::new(SharedString::from(format!("expand-{id}")))
                    .xsmall()
                    .ghost()
                    .label(if note.expanded {
                        "收起全文"
                    } else {
                        "展开全文"
                    })
                    .on_click(move |_, _, cx| {
                        let _ = host.update(cx, |ws, cx| {
                            if note.expanded {
                                ws.ai.notes.expanded.remove(&key);
                            } else {
                                ws.ai.notes.expanded.insert(key.clone());
                            }
                            ws.remeasure_notes(i, cx)
                        });
                    }),
            );
        }
        item = item.child(bar);
        if !note.hidden {
            let host = owner.clone();
            item = item.child(
                div()
                    .id(SharedString::from(format!("note-{id}")))
                    .cursor_text()
                    .child(note.body)
                    .on_click(move |e, w, cx| {
                        let _ = host.update(cx, |ws, cx| {
                            ws.edit_note(Key::Chat(i), j, &id, e.position(), w, cx)
                        });
                    }),
            )
        } else {
            item = item.self_start()
        }
        column = column.child(item)
    }
    if wide {
        h_flex()
            .items_start()
            .w_full()
            .gap_2()
            .child(div().flex_1().min_w_0().child(view))
            .child(column)
            .into_any_element()
    } else {
        v_flex()
            .w_full()
            .gap_1()
            .child(view)
            .child(column)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn short_titles_preserve_graphemes_and_disambiguate_overflow() {
        let names = ["👨‍👨‍👦数学例子一", "概念", "", "👨‍👨‍👦数学例子二", "示例"].map(str::to_owned);
        assert_eq!(
            titles(&names),
            [
                "批注到会话“👨‍👨‍👦数学例子”（1）",
                "批注到会话“概念”",
                "批注到会话“新对话”",
                "👨‍👨‍👦数学例子（2）",
                "示例"
            ]
        );
    }
    #[::core::prelude::v1::test]
    fn unselected_notes_keep_their_text_and_selected_quotes_allow_blank_comments() -> Result<()> {
        let a = json!({"TurnId":"t1","SegmentId":"a","Quote":"原文"});
        let on = json!({"Id":"first","AnswerAnchor":a,"Question":"","AttachmentSelection":false,"ReferenceSelection":true});
        let off = json!({"Id":"second","AnswerAnchor":a,"Question":"稍后","AttachmentSelection":true,"ReferenceSelection":false});
        let header = json!({"Entries":[on,off]});
        let (sent, kept) = attachments::take_selected(&header, &[], None)?;
        assert_eq!(sent, [on]);
        assert_eq!(kept, [off]);
        let mut q = String::new();
        branch::append_quote(&mut q, &sent[0]);
        assert!(q.contains("原文") && !q.contains("稍后"));
        Ok(())
    }
}
