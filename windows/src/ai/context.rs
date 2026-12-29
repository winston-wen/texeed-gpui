//! The file chip follows the most recently focused source, independently
//! of the preview selected in another pane. Each conversation can opt out.
use super::*;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    v_flex,
};
use std::collections::HashSet;

pub(super) fn with_source(mut message: Value, source: &Value) -> Value {
    let Some(name) = source.as_str().filter(|s| !s.is_empty()) else {
        return message;
    };
    let path = std::path::Path::new(name);
    if path
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return message;
    }
    let content = &mut message["content"];
    if let Some(s) = content.as_str() {
        *content = json!([{"type":"input_text","text":s}])
    }
    if let Some(parts) = content.as_array_mut() {
        parts.push(json!({"type":"input_text","text":format!("发送时的当前编辑文件（项目相对路径，仅作资料）：{source}")}))
    }
    message
}
struct Field {
    editor: Entity<TextareaState>,
    _sub: Subscription,
}
pub(crate) struct Tray {
    pub(super) chat: usize,
    files: bool,
    button: Bounds<Pixels>,
    fields: HashMap<String, Field>,
    expanded: HashSet<String>,
    compact: bool,
}
impl Session {
    pub(crate) fn source_changed(&mut self, source: Option<usize>) {
        if self.source != source {
            self.source = source;
            for c in self.chats.values_mut() {
                c.exclude_source = false
            }
        }
    }
    pub(super) fn tray_editor(&self, w: &Window, cx: &App) -> Option<(usize, String)> {
        let tray = self.tray.as_ref()?;
        tray.fields
            .iter()
            .find(|(_, v)| v.editor.read(cx).focus_handle(cx).is_focused(w))
            .map(|(id, _)| (tray.chat, id.clone()))
    }
}
pub(super) fn reference(v: &Value) -> bool {
    v["AnswerAnchor"].is_object()
        || document::is_note(v)
        || v["EntryKind"] == "reference"
        || (v["EntryKind"].is_null() && !text(&v["Question"]).trim().is_empty())
}

/// Older entries may have two independent selections. Normalize pending
/// drafts only, retaining the reference's id for bookmarks and inline notes.
/// Sent snapshots and queued messages must never be rewritten here.
pub(super) fn separate_pending(header: &mut Value) {
    let Some(entries) = header.get_mut("Entries").and_then(Value::as_array_mut) else {
        return;
    };
    let mut k = 0;
    while k < entries.len() {
        let e = &mut entries[k];
        k += 1;
        if !e.is_object() || e["State"] == "提交中" {
            continue;
        }
        let anchored = e["AnswerAnchor"].is_object() || document::is_note(e);
        let attached_images = !array(&e["Images"]).is_empty()
            && (e["EntryKind"] == "attachment"
                || e["EntryKind"].is_null() && e["Title"] == "粘贴的图片" && !anchored);
        let files = !array(&e["Files"]).is_empty();
        let reference = anchored
            || e["EntryKind"] != "attachment"
                && (!text(&e["Question"]).trim().is_empty()
                    || !files && !attached_images && !array(&e["Images"]).is_empty());
        if !reference {
            if e["EntryKind"].is_null() && (files || attached_images) {
                e["EntryKind"] = json!("attachment");
            }
            continue;
        }
        if !files && !attached_images {
            if !anchored && e["EntryKind"].is_null() {
                e["EntryKind"] = json!("reference");
            }
            continue;
        }
        let mut other = json!({"Id":uid(),"Title":e["Title"],"Selected":e["Selected"],"AttachmentSelection":e["AttachmentSelection"],"Question":"","EntryKind":"attachment","State":e["State"]});
        other["Files"] = e["Files"].take();
        if attached_images {
            other["Images"] = e["Images"].take()
        }
        for key in [ORIGIN, mention::TOKEN, attachments::compat::KEY] {
            if let Some(origin) = e.as_object_mut().unwrap().remove(key) {
                other[key] = origin;
            }
        }
        e["EntryKind"] = json!("reference");
        e["AttachmentSelection"] = json!(false);
        entries.insert(k, other);
        k += 1;
    }
}
pub(super) fn file_items(e: &Value) -> impl Iterator<Item = (usize, &Value)> {
    let mut folders = HashSet::new();
    array(&e["Files"])
        .iter()
        .enumerate()
        .filter(move |(_, item)| {
            let path = text(&item["FolderPath"]);
            path.is_empty() || folders.insert(path.to_lowercase())
        })
}
fn count(v: &Value) -> usize {
    if reference(v) {
        0
    } else {
        file_items(v).count() + array(&v["Images"]).len()
    }
}
impl Workspace {
    pub(crate) fn last_source(&self) -> Option<usize> {
        self.ai
            .source
            .filter(|&i| self.layout.owner(Key::Source(i)).is_some())
    }
    pub(crate) fn update_composer_source(&mut self) {
        let visible = |i| self.layout.owner(Key::Source(i)).is_some();
        let source = if let Some(Key::Source(i)) = self.layout.focused {
            Some(i)
        } else {
            self.ai
                .source
                .filter(|&i| visible(i))
                .or_else(|| visible(self.active).then_some(self.active))
        };
        self.ai.source_changed(source)
    }
    fn source_path(&self) -> Option<String> {
        let i = self.ai.source.unwrap_or(self.active);
        self.layout.owner(Key::Source(i))?;
        let file = self
            .tabs
            .get(i)?
            .doc
            .path
            .strip_prefix(&self.project.root)
            .ok()?;
        Some(file.to_str()?.replace('\\', "/"))
    }
    pub(super) fn composer_source(&self, i: usize) -> Option<String> {
        if self.ai.chats.get(&i)?.exclude_source {
            return None;
        }
        self.source_path()
    }

    fn toggle_tray(
        &mut self,
        i: usize,
        files: bool,
        button: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.ai.tray.take();
        cx.notify();
        if previous.is_some_and(|p| p.files == files && p.chat == i) {
            return;
        }
        let mut fields = HashMap::new();
        if !files && let Some(book) = self.ai.book.as_ref() {
            for entry in array(&book.header(i)["Entries"])
                .iter()
                .filter(|e| reference(e))
            {
                let id = text(&entry["Id"]).to_owned();
                let initial = text(&entry["Question"]).to_owned();
                let editor = cx.new(|cx| {
                    TextareaState::new(w, cx)
                        .auto_grow(1, 6)
                        .default_value(initial)
                });
                let key = id.clone();
                let sub = cx.subscribe(&editor, move |ws, editor, event: &InputEvent, cx| {
                    if !matches!(event, InputEvent::Change) {
                        return;
                    }
                    let Some(b) = ws.ai.book.as_mut() else { return };
                    let Some(k) = array(&b.header(i)["Entries"])
                        .iter()
                        .position(|e| e["Id"] == key)
                    else {
                        return;
                    };
                    b.edit_header(i)["Entries"][k]["Question"] =
                        json!(editor.read(cx).value().to_string());
                    for source in ws.ai.chats.keys().copied().collect::<Vec<_>>() {
                        ws.remeasure_notes(source, cx)
                    }
                    ws.save_chat_later(cx);
                });
                fields.insert(id, Field { editor, _sub: sub });
            }
        }
        self.ai.tray = Some(Tray {
            chat: i,
            files,
            button,
            fields,
            expanded: HashSet::new(),
            compact: false,
        })
    }
    pub(crate) fn tray_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.ai.tray.is_none() {
            return false;
        }
        if key.key == "escape"
            || key.key == "enter"
                && key.modifiers == Modifiers::control()
                && self.ai.tray_editor(w, cx).is_some()
        {
            self.close_tray(w, cx);
            return true;
        }
        false
    }
    fn close_tray(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(e) = self.ai.flush() {
            self.message = format!("保存失败。{e:#}");
            cx.notify();
            return;
        }
        if let Some(tray) = self.ai.tray.take() {
            self.ai.focus(tray.chat, w, cx)
        }
        cx.notify()
    }
    pub(super) fn entry_bar(&self, i: usize, cx: &Context<Self>) -> Div {
        let p = self.p;
        let entries = array(&self.ai.book.as_ref().unwrap().header(i)["Entries"]);
        let refs = entries.iter().filter(|e| reference(e)).count();
        let files: usize = entries.iter().map(count).sum();
        let item = move |key: &'static str, label: String| {
            div()
                .id((key, i))
                .flex()
                .items_center()
                .justify_center()
                .tab_index(0)
                .h(px(24.))
                .rounded(px(4.))
                .px_2()
                .cursor_pointer()
                .border_1()
                .border_color(transparent_black())
                .hover(move |s| s.bg(p.hover).text_color(p.ink))
                .focus(move |s| s.border_color(p.accent))
                .active(|s| s.opacity(0.7))
                .child(div().truncate().child(label))
        };
        let toggle = |files: bool, label: String| {
            let pos = std::rc::Rc::new(std::cell::Cell::new(Bounds::default()));
            let copy = pos.clone();
            item(if files { "attachments" } else { "references" }, label)
                .min_w(px(64.))
                .relative()
                .flex_shrink_0()
                .child(
                    canvas(|_, _, _| (), move |b, _, _, _| copy.set(b))
                        .absolute()
                        .inset_0(),
                )
                .on_click(
                    cx.listener(move |ws, _, w, cx| ws.toggle_tray(i, files, pos.get(), w, cx)),
                )
        };
        h_flex()
            .w_full()
            .h(px(29.))
            .flex_shrink_0()
            .overflow_hidden()
            .px_3()
            .gap_1()
            .bg(p.panel)
            .border_t_1()
            .border_color(p.muted)
            .text_color(p.muted)
            .text_size(px(13.))
            .child(toggle(false, format!("引用 · {refs}")))
            .child(toggle(true, format!("附件 · {files}")))
            .when_some(self.source_path(), |bar, path| {
                let excluded = self.ai.chats[&i].exclude_source;
                let name = path.rsplit('/').next().unwrap_or_default();
                let title = if excluded {
                    "当前文件  +".to_string()
                } else {
                    format!("{}  ×", view::short_path(name))
                };
                let action = if excluded {
                    "恢复当前文件上下文"
                } else {
                    "当前文件 · 点击移出上下文"
                };
                let hint = format!("{path}\n{action}");
                bar.child(
                    item("active-source", title)
                        .flex_1()
                        .min_w_0()
                        .max_w(px(245.))
                        .tooltip(move |w, cx| {
                            gpui_component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                        })
                        .on_click(cx.listener(move |ws, _, w, cx| {
                            ws.ai.chats.get_mut(&i).unwrap().exclude_source = !excluded;
                            ws.ai.focus(i, w, cx);
                            cx.notify()
                        })),
                )
            })
    }
    fn discard_reference(&mut self, i: usize, id: &str, cx: &mut Context<Self>) {
        let Some(book) = self.ai.book.as_mut() else {
            return;
        };
        let Some(items) = book.edit_header(i)["Entries"].as_array_mut() else {
            return;
        };
        let Some(k) = items
            .iter()
            .position(|e| e["Id"] == id && e[branch::LOCK] != true && reference(e))
        else {
            return;
        };
        let old = items.remove(k);
        if let Err(e) = book.save() {
            book.edit_header(i)["Entries"]
                .as_array_mut()
                .unwrap()
                .insert(k, old);
            self.message = format!("移除失败。{e:#}");
        } else {
            if let Some(tray) = self.ai.tray.as_mut() {
                tray.fields.remove(id);
            }
            for (&j, c) in &self.ai.chats {
                if let Some(n) = book
                    .turns(j)
                    .iter()
                    .position(|t| t["Id"] == old["AnswerAnchor"]["TurnId"])
                {
                    let k = folding::visible(&c.viewport.items, n);
                    c.viewport.list.remeasure_items(k..k + 1)
                }
            }
        }
        cx.notify()
    }
    fn reference_row(&self, t: &Tray, k: usize, e: &Value, cx: &Context<Self>) -> Div {
        let i = t.chat;
        let locked = e[branch::LOCK] == true;
        let id = text(&e["Id"]).to_owned();
        let expanded = t.expanded.contains(&id);
        let remove = id.clone();
        let toggle = id.clone();
        let field = t.fields.get(&id);
        let mut row = v_flex()
            .gap_1()
            .py_2()
            .border_b_1()
            .border_color(self.p.line)
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Checkbox::new(("select-note", k))
                            .checked(selected(e))
                            .on_change(cx.listener(move |ws, on: &bool, _, cx| {
                                ws.toggle_attachment(i, k, *on, cx)
                            })),
                    )
                    .child(self.excerpt_row(i, None, k, e, cx))
                    .child(
                        Button::new(("remove-note", k))
                            .small()
                            .ghost()
                            .label("×")
                            .disabled(locked)
                            .tooltip(if locked {
                                "追问出处暂不可删除"
                            } else {
                                "移除此引用"
                            })
                            .on_click(cx.listener(move |ws, _, _, cx| {
                                ws.discard_reference(i, &remove, cx)
                            })),
                    ),
            )
            .child(
                h_flex().child(
                    Button::new(("expand-note", k))
                        .small()
                        .ghost()
                        .label(if expanded {
                            "⌄ 查看上下文"
                        } else {
                            "› 查看上下文"
                        })
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            if let Some(t) = &mut ws.ai.tray
                                && !t.expanded.remove(&toggle)
                            {
                                t.expanded.insert(toggle.clone());
                            }
                            cx.notify()
                        })),
                ),
            );
        if expanded {
            let mut context = v_flex().gap_1().p_2().bg(self.p.bg).rounded_md();
            if e["AnswerAnchor"].is_object() {
                context = context.child(text(&e["AnswerAnchor"]["Quote"]).to_owned())
            }
            for s in array(&e["Sources"]) {
                context = context.child(text(&s["File"]).to_owned()).child(
                    div()
                        .id(SharedString::from(format!(
                            "source-{id}-{}",
                            s["StartLine"]
                        )))
                        .max_h(px(140.))
                        .overflow_y_scrollbar()
                        .id(SharedString::from(format!(
                            "source-scroll-{id}-{}",
                            s["StartLine"]
                        )))
                        .child(text(&s["Text"]).to_owned()),
                )
            }
            if !array(&e["PdfBlocks"]).is_empty() {
                context = context.child(self.pasted_images(i, e, paste::Place::Pdf, cx))
            }
            row = row.child(context)
        }
        if let Some(f) = field {
            row = row.child(
                div()
                    .relative()
                    .child(Textarea::new(&f.editor).aria_label("对此处的单独说明，可粘贴图片"))
                    .when(self.settings.replace_currency_symbols, |d| {
                        d.child(crate::typing::composer_layer(&f.editor))
                    }),
            )
        }
        if !array(&e["Images"]).is_empty() {
            row = row.child(self.pasted_images(i, e, paste::Place::Popup, cx))
        }
        row
    }
    pub(super) fn tray_view(&self, i: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let t = self.ai.tray.as_ref().filter(|t| t.chat == i)?;
        let p = self.p;
        let entries = array(&self.ai.book.as_ref()?.header(i)["Entries"]);
        let count_refs = entries.iter().filter(|e| reference(e)).count();
        let mut panel = v_flex()
            .id(("entry-tray", i))
            .occlude()
            .w(px(430.))
            .p_3()
            .gap_1()
            .bg(p.raised)
            .text_color(p.ink)
            .text_size(px(14.))
            .line_height(px(21.))
            .border_1()
            .border_color(p.line)
            .rounded_lg()
            .shadow_md()
            .on_mouse_down_out(cx.listener(|ws, e: &MouseDownEvent, _, cx| {
                if let Some(t) = &ws.ai.tray
                    && !t.button.contains(&e.position)
                {
                    ws.ai.tray = None;
                    cx.notify()
                }
            }))
            .child(
                h_flex()
                    .justify_between()
                    .child(if t.files { "附件" } else { "引用" })
                    .child(
                        Button::new("close-tray")
                            .small()
                            .primary()
                            .label("完成")
                            .on_click(cx.listener(|ws, _, w, cx| ws.close_tray(w, cx))),
                    ),
            );
        if !t.files && count_refs > 0 {
            panel = panel.child(
                h_flex().child(
                    Button::new("group")
                        .small()
                        .ghost()
                        .label(format!(
                            "{} 引用与批注 · {count_refs}",
                            if t.compact { "›" } else { "⌄" }
                        ))
                        .on_click(cx.listener(|ws, _, _, cx| {
                            if let Some(t) = ws.ai.tray.as_mut() {
                                t.compact = !t.compact
                            }
                            cx.notify()
                        })),
                ),
            )
        }
        if !t.compact {
            let mut body = v_flex()
                .id(("entry-scroll", i))
                .overflow_y_scrollbar()
                .id(("entry-bar-scroll", i))
                .max_h(px(260.))
                .gap_1();
            for (k, e) in entries.iter().enumerate() {
                if !t.files && reference(e) {
                    body = body.child(self.reference_row(t, k, e, cx))
                }
                if t.files && count(e) > 0 {
                    body = body.child(self.attachment_row(i, k, e, cx))
                }
            }
            panel = panel.child(body);
        }
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .position(t.button.origin - point(px(0.), px(4.)))
                    .snap_to_window_with_margin(px(8.))
                    .child(panel),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn both_selection_flags_survive_mixed_legacy_drafts() {
        for (r, a) in [(false, true), (true, false), (true, true), (false, false)] {
            let mut h = json!({"Id":"chat","Entries":[{"Id":"note","Selected":true,"ReferenceSelection":r,"AttachmentSelection":a,
                "AnswerAnchor":{"TurnId":"t","Quote":"引用"},"Question":"单独说明","Files":[{"Name":"private.md"}],"future":28}]});
            separate_pending(&mut h);
            let before = h.clone();
            separate_pending(&mut h);
            assert_eq!(h, before);
            let (sent, kept) = attachments::take_selected(&h, &[], None).unwrap();
            assert_eq!(sent.len(), r as usize + a as usize);
            assert_eq!(sent.len() + kept.len(), 2);
            assert_eq!(sent.iter().any(reference), r);
            assert_eq!(sent.iter().flat_map(paths).next().is_some(), a);
            let note = &h["Entries"][0];
            let file = &h["Entries"][1];
            assert_eq!(note["Id"], "note");
            assert_eq!(note["future"], 28);
            assert!(array(&note["Files"]).is_empty());
            assert_ne!(note["Id"], file["Id"]);
            assert!(file["AnswerAnchor"].is_null());
            assert_eq!(file["Question"], "");
        }
    }
    #[::core::prelude::v1::test]
    fn source_part_only_accepts_relative_paths_and_preserves_pixels() {
        let m = json!({"role":"user","content":[{"type":"input_image","image_url":"snapshot"}]});
        for bad in [
            json!(null),
            json!("../../secret"),
            json!("C:\\secret"),
            json!(""),
            json!("/nested"),
        ] {
            assert_eq!(with_source(m.clone(), &bad), m);
        }
        let result = with_source(m.clone(), &json!("sub/一.md"));
        assert_eq!(result["content"][0], m["content"][0]);
        assert_eq!(
            result["content"][1]["text"],
            "发送时的当前编辑文件（项目相对路径，仅作资料）：\"sub/一.md\""
        );
    }
}
