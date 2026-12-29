//! A single schema feeds both practice and decision forms. The component library
//! owns editing, selection, focus, and the field grid, including table cells.
mod grid;
mod traversal;
use super::*;
use attachments::Kind;
use form::{Control, Segment};
use gpui_component::menu::{PopupMenu, PopupMenuItem};
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    form::{field, v_form},
    h_flex,
    input::Input,
    radio::{Radio, RadioGroup},
    v_flex,
};
pub(super) use grid::Grids;
use models::Choice;
use std::ops::Range;
pub(super) use traversal::Traversal;

fn file_menu(
    button: Button,
    i: usize,
    origin: Option<(usize, String, String, String)>,
    cx: &Context<Workspace>,
) -> AnyElement {
    let owner = cx.weak_entity();
    menu_button(button, owner.clone(), move |mut menu, _, _| {
        for (name, kind) in [
            ("上传文件", Kind::Upload),
            ("引用文件", Kind::File),
            ("引用文件夹", Kind::Directory),
        ] {
            let target = owner.clone();
            let field = origin.clone();
            menu = menu.item(PopupMenuItem::new(name).on_click(move |_, w, cx| {
                let _ = target.update(cx, |this, cx| this.pick(i, field.clone(), kind, w, cx));
            }));
        }
        if origin.is_none() {
            let target = owner.clone();
            let refresh = owner.clone();
            menu = menu
                .separator()
                .item(PopupMenuItem::new("刷新模型").on_click(move |_, _, cx| {
                    let _ = refresh.update(cx, |this, cx| {
                        if this.ai.chats.get(&i).is_some_and(|c| c.pending.is_none()) {
                            this.refresh_models(cx)
                        }
                    });
                }))
                .item(PopupMenuItem::new("AI 设置").on_click(move |_, w, cx| {
                    let _ = target.update(cx, |this, cx| this.run(Cmd::AiSettings, w, cx));
                }));
        }
        menu
    })
    .into_any_element()
}
pub(super) fn short_path(path: &str) -> String {
    let parts = path.graphemes(true).collect::<Vec<_>>();
    if parts.len() <= 40 {
        return path.into();
    }
    format!(
        "{}…{}",
        parts[..15].concat(),
        parts[parts.len() - 24..].concat()
    )
}

fn editor(e: &Entity<EditorState>, cx: &App) -> Editor {
    let state = e.read(cx);
    let lines = state.display_map().display_row_count().clamp(3, 8);
    let height = state.line_height().unwrap_or(px(22.)) * lines as f32 + px(12.);
    Editor::new(e).h(height)
}
struct Section<'a> {
    chat: &'a Chat,
    i: usize,
    n: usize,
    s: usize,
    row: &'a Row,
    partial: Option<&'a live::Chunk>,
    segment: &'a Segment,
    sections: &'a Value,
    p: Palette,
    owner: WeakEntity<Workspace>,
}
impl Section<'_> {
    fn control(
        &self,
        group: &[&Control],
        alone: bool,
        table: Option<&ScrollHandle>,
        cx: &Context<Workspace>,
    ) -> AnyElement {
        let Self {
            i,
            n,
            s,
            row,
            segment,
            ..
        } = *self;
        let c = group[0];
        let stretch = (c.block || alone) && matches!(c.kind(), "text" | "textarea");
        let key = c.key.clone();
        let value = if let Some(snapshot) = &segment.frozen {
            snapshot["Values"][&key]
                .as_str()
                .unwrap_or_else(|| text(&snapshot["Values"][c.id()]))
        } else {
            row.form.values.get(&key).map(String::as_str).unwrap_or("")
        };
        let disabled = row.form.locked || segment.frozen.is_some();
        let start = c.range.start;
        // The components expose their accessible names to UI Automation.
        // A sibling symbol and its mouse tooltip are not read with the field.
        let feedback = segment
            .frozen
            .is_none()
            .then(|| row.form.feedback.get(&c.key))
            .flatten();
        let describe = |label: &str| match feedback {
            Some((_, detail)) if c.kind() == "radio" => format!("{label}，本题上次作答，{detail}"),
            Some((_, detail)) => format!("{label}，{detail}"),
            None => label.to_owned(),
        };
        let widget = match c.kind() {
            "checkbox" => Checkbox::new(("check", start))
                .label(c.label.clone())
                .when(feedback.is_some(), |check| {
                    check.accessibility_label(describe(&c.label))
                })
                .checked(value == "true")
                .disabled(disabled)
                .on_change(cx.listener(move |this, on: &bool, w, cx| {
                    this.form_change(i, n, &key, on.to_string(), w, cx)
                }))
                .into_any_element(),
            "radio" => {
                let options = group.iter().map(|o| o.option.clone()).collect::<Vec<_>>();
                let radios = group.iter().map(|o| {
                    Radio::new(("option", o.range.start))
                        .label(o.label.clone())
                        .when(feedback.is_some(), |radio| {
                            radio.accessibility_label(describe(&o.label))
                        })
                });
                RadioGroup::horizontal(("options", start))
                    .selected_index(options.iter().position(|v| v == value))
                    .disabled(disabled)
                    .children(radios)
                    .on_change(cx.listener(move |this, k: &usize, w, cx| {
                        this.form_change(i, n, &key, options[*k].clone(), w, cx)
                    }))
                    .into_any_element()
            }
            "file" => {
                let files = if let Some(snapshot) = &segment.frozen {
                    array(&snapshot["Attachments"][c.id()])
                        .iter()
                        .map(|v| text(v).to_string())
                        .collect()
                } else {
                    row.form.files.get(c.id()).cloned().unwrap_or_default()
                };
                let origin = (n, c.id().to_string(), c.label.clone(), segment.id.clone());
                let mut label = format!("{} · 添加附件", c.label);
                if !files.is_empty() {
                    label.push_str(&format!(
                        " · {} {} 项",
                        if disabled { "已提交" } else { "已选择" },
                        files.len()
                    ))
                }
                let mut hover = Vec::new();
                if let Some(items) = row
                    .form
                    .previous
                    .get(c.id())
                    .filter(|items| !items.is_empty() && !disabled)
                {
                    label.push_str(&format!(" · 上次提交 {} 项", items.len()));
                    hover.push(format!(
                        "上次提交（不会自动再次上传）：\n{}",
                        items.join("\n")
                    ));
                }
                if !files.is_empty() {
                    hover.push(files.join("\n"))
                }
                let button = Button::new(("files", start))
                    .when(feedback.is_some(), |button| {
                        button.accessibility_label(describe(&label))
                    })
                    .small()
                    .label(label)
                    .disabled(disabled)
                    .tooltip(if hover.is_empty() {
                        c.label.clone()
                    } else {
                        hover.join("\n")
                    });
                if disabled {
                    button.into_any_element()
                } else {
                    file_menu(button, i, Some(origin), cx)
                }
            }
            _ if segment.frozen.is_some() => div()
                .rounded_md()
                .bg(self.p.code)
                .border_1()
                .border_color(self.p.line)
                .px_2()
                .py_1()
                .text_size(px(15.))
                .line_height(px(22.))
                .text_color(self.p.ink)
                .when(stretch, |d| d.w_full())
                .child(if value.is_empty() { "未填写" } else { value }.to_string())
                .into_any_element(),
            _ => match &row.fields[&(s, start)].0 {
                Field::Single(e) => div()
                    .when(stretch, |d| d.w_full())
                    .when(!stretch, |d| d.w(px(138.)).max_w_full())
                    .child(
                        Input::new(e)
                            .aria_label(describe(c.id()))
                            .readonly(disabled),
                    )
                    .into_any_element(),
                Field::Multi(e) => editor(e, cx)
                    .aria_label(describe(c.id()))
                    .readonly(disabled)
                    .into_any_element(),
            },
        };
        let widget = if let Some((mark, detail)) = feedback {
            let detail = detail.clone();

            h_flex()
                .when(stretch, |d| d.w_full())
                .gap(px(5.))
                .child(div().min_w_0().when(stretch, |d| d.flex_1()).child(widget))
                .child(
                    div()
                        .id(("grade", start))
                        .text_size(px(15.))
                        .text_color(self.p.accent)
                        .child(*mark)
                        .tooltip(move |w, cx| {
                            gpui_component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
                        }),
                )
                .into_any_element()
        } else {
            widget
        };
        let widget = if segment.frozen.is_none()
            && let Some(old) = row.form.old_value(c)
        {
            let label = format!(
                "旧记录的同名不同类型字段有冲突，无法判断旧值归属。请核对。\n保留的旧值：\n{old}"
            );
            div()
                .id(("old-value", start))
                .when(stretch, |d| d.w_full())
                .child(widget)
                .tooltip(move |w, cx| {
                    gpui_component::tooltip::Tooltip::new(label.clone()).build(w, cx)
                })
                .into_any_element()
        } else {
            widget
        };
        if !disabled {
            return self
                .chat
                .traversal
                .wrap(
                    (n, s, start),
                    div()
                        .when(stretch, |d| d.w_full())
                        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                        .child(widget),
                    table,
                    cx,
                )
                .into_any_element();
        }
        if row.form.locked && segment.frozen.is_none() {
            let gate = &row.locks[&(s, start)];
            gate.wrap(widget, (i, n, self.chat), start, stretch, self.p, cx)
        } else {
            widget
        }
    }
    fn prose(&self, kind: &'static str, r: Range<usize>, cx: &App) -> marks::Rich {
        let region = marks::Region::answer(self.i, self.n, self.s);
        let text = &self.segment.text;
        let (kind, projected) = if let Some(chunk) = self.partial {
            (
                "partial",
                chunk
                    .math
                    .as_ref()
                    .map(|math| math.projected(0, text, r.clone(), cx)),
            )
        } else {
            (
                kind,
                self.row
                    .math
                    .as_ref()
                    .map(|math| math.projected(self.s, text, r.clone(), cx)),
            )
        };
        marks::Rich::new(self.owner.clone(), region, kind, text, r, projected)
    }
    fn fragment(&self, range: Range<usize>, table: bool, cx: &App) -> Option<AnyElement> {
        let src = &self.segment.text[range.clone()];
        let trim = |c| matches!(c, ' ' | '\t' | '\r') || table && c == '|';
        let content = src.trim_start_matches(trim);
        let start = range.end - content.len();
        let content = content.trim_end_matches(trim);
        (!content.is_empty()).then(|| {
            self.prose("form-fragment", start..start + content.len(), cx)
                .selectable(true)
                .into_any_element()
        })
    }
    fn line(
        &self,
        range: Range<usize>,
        table: Option<&ScrollHandle>,
        cx: &Context<Workspace>,
    ) -> Div {
        let items = self
            .segment
            .controls
            .iter()
            .filter(|c| range.contains(&c.range.start))
            .collect::<Vec<_>>();
        let mut out = h_flex().w_full().min_w_0().flex_wrap().gap_2();
        let alone = table.is_some()
            && items.len() == 1
            && self.segment.text[range.clone()].trim_matches([' ', '\t', '|', '\r'])
                == &self.segment.text[items[0].range.clone()];
        let mut pos = range.start;
        let mut j = 0;
        while j < items.len() {
            let c = items[j];
            out = out.children(self.fragment(pos..c.range.start, table.is_some(), cx));
            let start = j;
            j += 1;
            // RadioGroup selects one index. Split before a repeated option
            // so every occurrence can reflect the same stored value.
            while c.kind() == "radio"
                && j < items.len()
                && items[j].key == c.key
                && !items[start..j]
                    .iter()
                    .any(|prev| prev.option == items[j].option)
                && self.segment.text[items[j - 1].range.end..items[j].range.start]
                    .trim()
                    .is_empty()
            {
                j += 1
            }
            out = out.child(self.control(&items[start..j], alone, table, cx));
            pos = items[j - 1].range.end
        }
        out.children(self.fragment(pos..range.end, table.is_some(), cx))
    }
    fn render(&self, w: &Window, cx: &Context<Workspace>) -> Div {
        let s = self.segment;
        let mut out = v_flex().w_full().gap_2();
        let mut pos = 0;
        let mut plain = 0;
        let markdown = |r: Range<usize>| {
            let i = self.i;
            div()
                .id(("prose", r.start))
                .w_full()
                .capture_key_down(cx.listener(move |this, e, w, cx| {
                    if let Some(chat) = this.ai.chats.get(&i) {
                        chat.viewport.key(e, w, cx)
                    }
                }))
                .child(self.prose("answer", r, cx).selectable(true))
        };
        let (i, n, p) = (self.i, self.n, self.p);
        let mut headings = s.headings.iter().peekable();
        while pos < s.text.len() {
            while headings.peek().is_some_and(|h| h.start < pos) {
                headings.next();
            }
            let end = s.text[pos..]
                .find('\n')
                .map_or(s.text.len(), |len| pos + len);
            if let Some(h) = headings.next_if(|h| h.start <= end) {
                if !s.text[plain..pos].trim().is_empty() {
                    out = out.child(markdown(plain..pos))
                }
                let closed = self.sections[&h.key] == true;
                let key = h.key.clone();
                let caption = if s.controls.iter().any(|c| h.title.contains(&c.range.start)) {
                    self.line(h.title.clone(), None, cx).into_any_element()
                } else {
                    self.prose("caption", h.title.clone(), cx)
                        .selectable(false)
                        .into_any_element()
                };
                let label = format!("[{}:{}]\u{2002}", n + 1, h.number);
                out = out.child(
                    div()
                        .id(("heading", h.start))
                        .self_start()
                        .focusable()
                        .cursor_pointer()
                        .flex()
                        .items_start()
                        .min_w_0()
                        .max_w_full()
                        .rounded_sm()
                        .focus_visible(move |d| d.bg(p.hover))
                        .child(
                            div()
                                .relative()
                                .top(px(1.75))
                                .text_color(p.heading)
                                .flex_none()
                                .child(label),
                        )
                        .child(div().min_w_0().flex_initial().child(caption))
                        .when(closed, |d| {
                            d.child(
                                div()
                                    .text_size(px(12.8))
                                    .text_color(p.muted)
                                    .flex_none()
                                    .child("（已折叠）"),
                            )
                        })
                        .on_click(cx.listener(move |ws, _, _, cx| {
                            cx.stop_propagation();
                            ws.toggle_section(i, n, &key, cx)
                        })),
                );
                pos = if closed { h.end } else { h.body };
                plain = pos;
                continue;
            }
            if let Some(table) = s.tables.iter().find(|rows| {
                rows.cells
                    .first()
                    .and_then(|r| r.first())
                    .is_some_and(|c| (pos..end).contains(&c.start))
            }) {
                if !s.text[plain..pos].trim().is_empty() {
                    out = out.child(markdown(plain..pos))
                }
                out = out.child(self.grid(pos, table, w, cx));
                let last = table
                    .cells
                    .iter()
                    .flatten()
                    .next_back()
                    .map_or(end, |c| c.end);
                pos = s.text[last..]
                    .find('\n')
                    .map_or(s.text.len(), |len| last + len + 1);
                plain = pos;
            } else {
                let next = (end + 1).min(s.text.len());
                if s.controls
                    .iter()
                    .any(|c| (pos..end).contains(&c.range.start))
                {
                    if !s.text[plain..pos].trim().is_empty() {
                        out = out.child(markdown(plain..pos))
                    }
                    out = out.child(v_form().small().child(field().child(self.line(
                        pos..end,
                        None,
                        cx,
                    ))));
                    plain = next;
                }
                pos = next
            }
        }
        if !s.text[plain..].trim().is_empty() {
            out = out.child(markdown(plain..s.text.len()))
        }
        out
    }
}
impl Workspace {
    fn reading_turn(&self, i: usize, ix: usize, w: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.p;
        let Some(chat) = self.ai.chats.get(&i) else {
            return Empty.into_any_element();
        };
        let Some(&item) = chat.viewport.items.get(ix) else {
            return Empty.into_any_element();
        };
        let n = item.n;
        let Some(row) = chat.rows.get(n) else {
            return Empty.into_any_element();
        };
        let turns = self.ai.book.as_ref().unwrap().turns(i);
        let turn = &turns[n];
        let collapsed = turn["Collapsed"] == true;
        let running = chat
            .pending
            .as_ref()
            .is_some_and(|(target, _)| *target == n);
        let show_on_answer = !collapsed
            && !running
            && !turn::incomplete(turn)
            && row.form.segments.iter().any(|s| s.final_answer);
        let mut block = v_flex().id(("turn", n)).w_full().relative();
        if collapsed {
            block = block.child(self.folded_row(i, item, cx));
        } else {
            block = block.pl(px(turn::gutter(item)));
            if !show_on_answer {
                block = block.child(
                    div()
                        .relative()
                        .w_full()
                        .h(px(0.))
                        .child(self.ordinal(i, item, false, cx)),
                );
            }
        }
        let mut block = block
            .when(!collapsed && !text(&turn["Question"]).is_empty(), |d| {
                d.child(div().bg(p.code).ml(px(-8.)).p_2().rounded_md().child(
                    marks::Rich::question(cx.weak_entity(), i, n, text(&turn["Question"])),
                ))
            })
            .when(!collapsed, |d| {
                d.children(
                    array(&turn["SentAnnotations"])
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e["AnswerAnchor"].is_object() || document::is_note(e))
                        .map(|(idx, e)| self.excerpt_row(i, Some(n), idx, e, cx)),
                )
                .children(
                    array(&turn["SentAnnotations"])
                        .iter()
                        .filter(|e| !array(&e["Images"]).is_empty())
                        .map(|e| self.pasted_images(i, e, paste::Place::Sent, cx)),
                )
                .children(
                    array(&turn["SentAnnotations"])
                        .iter()
                        .flat_map(paths)
                        .map(|name| {
                            div()
                                .text_size(px(14.))
                                .text_color(p.muted)
                                .child(short_path(name))
                        }),
                )
            });
        let mut cursor = 0;
        if !collapsed {
            if let Some((owner, idx)) = chat.snapshot
                && owner == n
                && let Some(e) = array(&turn["SentAnnotations"]).get(idx)
            {
                block = block.child(self.excerpt_preview(i, n, idx, e, cx));
            }
            let stamp = folding::stamp(
                turn.get("SentAt")
                    .filter(|v| v.is_string())
                    .unwrap_or(&turn["CreatedAt"]),
            );
            block =
                block.child(self.metadata(i, item, turn::Part::Sent, format!("{stamp} 发送"), cx));
            let mut number = show_on_answer;
            if let Some(state) = chat.revisions.get(&n) {
                if let Some(group) = self.process_row(i, n, turn, &mut cursor, cx) {
                    block = block.child(group);
                }
                block = block.child(self.divider(i, item, number, cx));
                block = block.child(self.revision_view(i, n, state, cx));
            } else {
                for (s, segment) in row.form.segments.iter().enumerate() {
                    if let Some(group) = self.process_row(i, n, turn, &mut cursor, cx) {
                        block = block.child(group)
                    }
                    if segment.final_answer {
                        block = block.child(self.divider(i, item, number, cx));
                        number = false;
                    }
                    block = block.child(
                        div().id(("part", s)).pt(px(2.)).child(
                            Section {
                                chat,
                                i,
                                n,
                                s,
                                row,
                                partial: None,
                                segment,
                                sections: &turn["CollapsedSections"],
                                owner: cx.weak_entity(),
                                p,
                            }
                            .render(w, cx),
                        ),
                    )
                }
            }
            if !chat.revisions.contains_key(&n)
                && let Some(process) = self.process_row(i, n, turn, &mut cursor, cx)
            {
                block = block.child(process);
            }
            let partial = if running {
                &chat.live
            } else {
                text(&turn["gpuiInterruptedText"])
            };
            if !partial.is_empty() {
                let id = turn["gpuiResponseId"].as_str().unwrap_or("partial");
                let preview = row
                    .live
                    .show(partial, &row.form.segments, (i, n, id), cx, |chunk| {
                        Section {
                            chat,
                            i,
                            n,
                            s: row.form.segments.len(),
                            row,
                            partial: Some(chunk),
                            segment: &chunk.segment,
                            sections: &turn["CollapsedSections"],
                            owner: cx.weak_entity(),
                            p,
                        }
                        .render(w, cx)
                    });
                block = block.child(
                    div()
                        .id("partial-answer")
                        .w_full()
                        .pt(px(2.))
                        .child(preview),
                );
            }
            if running {
                block = block.child(
                    h_flex()
                        .gap_2()
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child(div().min_w_0().child(chat.status.clone()))
                        .child(
                            div()
                                .flex_none()
                                .relative()
                                .top(px(2.))
                                .size(px(13.))
                                .child(live::Lamp(cx.global::<palette::themes::Definition>().colors["ChatThinking"],13.)),
                        ),
                );
            } else if row.form.waiting {
                block = block.child(
                    h_flex()
                        .on_mouse_down(MouseButton::Middle,|_,_,cx|cx.stop_propagation())
                        .flex_wrap()
                        .gap_2()
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child("等待你确认答案")
                        .child(
                            div()
                                .flex_none()
                                .relative()
                                .top(px(2.))
                                .size(px(13.))
                                .child(live::Lamp(cx.global::<palette::themes::Definition>().colors["ChatThinking"],13.)),
                        )
                        .child(
                            Button::new("resume")
                                .small()
                                .primary()
                                .label("确认并继续")
                                .disabled(
                                    !row.form.complete()
                                        || chat.pending.is_some()
                                        || chat.reading > 0,
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.submit(i, Some(n), w, cx)
                                })),
                        )
                        .child(
                            Button::new("end-turn")
                                .small()
                                .outline()
                                .label("结束本轮")
                                .on_click(
                                    cx.listener(move |this, _, w, cx| this.end_turn(i, n, w, cx)),
                                ),
                        ),
                )
            } else {
                let mut footer = h_flex().w_full().flex_wrap().gap_x_2().child(self.metadata(
                    i,
                    item,
                    turn::Part::Footer,
                    turn::footer(turn),
                    cx,
                ));
                if chat.pending.is_none()
                    && send::can_retry(turns, n)
                    && let Some(focus) = row.retry.clone()
                {
                    let retry = Button::new(("retry", n))
                        .track_focus(&focus)
                        .small()
                        .label("重试")
                        .on_click(cx.listener(move |this, _, w, cx| this.retry_chat(i, n, w, cx)));
                    footer = footer.child(
                        h_flex()
                            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
                            .on_mouse_down(MouseButton::Left, move |_, w, cx| focus.focus(w, cx))
                            .capture_key_down(|e: &KeyDownEvent, w, cx| {
                                if e.keystroke.key == "space"
                                    || (e.keystroke.key == "enter" && e.is_held)
                                {
                                    w.prevent_default();
                                    cx.stop_propagation()
                                }
                            })
                            .capture_key_up(|e: &KeyUpEvent, w, cx| {
                                if e.keystroke.key == "space" {
                                    w.prevent_default();
                                    cx.stop_propagation()
                                }
                            })
                            .child(retry),
                    );
                }
                block = block.child(footer)
            }
            block = block.child(turn::rule(cx).mt(px(16.)));
        }
        v_flex()
            .w_full()
            .pr_4()
            .on_scroll(cx.listener(move |this, e, _, cx| {
                this.ai.end_press();
                this.ai.dismiss_math();
                if let Some(chat) = this.ai.chats.get_mut(&i) {
                    chat.marks.jump = None;
                    chat.viewport.wheel(e, cx)
                }
            }))
            .pt(if n == 0 {
                px(12.)
            } else if collapsed && item.first < n {
                px(0.)
            } else {
                px(16.)
            })
            .when(ix + 1 == chat.viewport.items.len(), |d| d.pb_3())
            .font(typography::reading(cx))
            .text_size(px(18.))
            .line_height(px(28.125))
            .child(block)
            .into_any_element()
    }
    pub(super) fn attachment_row(
        &self,
        i: usize,
        idx: usize,
        e: &Value,
        cx: &Context<Self>,
    ) -> Div {
        let row =
            h_flex().gap_1().w_full().child(
                Checkbox::new(("entry", idx))
                    .checked(selected(e))
                    .on_change(cx.listener(move |this, v: &bool, _, cx| {
                        this.toggle_attachment(i, idx, *v, cx)
                    })),
            );
        let mut names = v_flex().flex_1().min_w_0();
        if !array(&e["Images"]).is_empty() {
            names = names.child(self.pasted_images(i, e, paste::Place::Attachment, cx))
        } else if array(&e["Files"]).is_empty() {
            names = names.child(text(&e["Title"]).to_owned())
        }
        let o = &e[ORIGIN];
        if o["Version"] == 1 && o["FieldId"].is_string() {
            names = names.child(
                div()
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .text_color(self.p.muted)
                    .child(format!(
                        "来自 AI 表单 · {} · 第 {} 轮 · {}\n用途：{}",
                        text(&o["ConversationTitle"]),
                        o["TurnNumber"],
                        text(&o["FieldId"]),
                        text(&o["Purpose"])
                    )),
            );
        }
        for (f, file) in context::file_items(e) {
            let folder = text(&file["FolderPath"]);
            let name = if folder.is_empty() {
                text(&file["Name"]).to_string()
            } else if folder.ends_with(['/', '\\']) {
                folder.to_string()
            } else {
                format!("{folder}\\")
            };
            names = names.child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .text_ellipsis()
                            .text_size(px(13.))
                            .child(short_path(&name)),
                    )
                    .when(e["EntryKind"] == "attachment", |d| {
                        d.child(
                            Button::new(SharedString::from(format!("remove-file-{idx}-{f}")))
                                .small()
                                .ghost()
                                .label("×")
                                .tooltip(format!("移除 {name}"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.remove_file(i, idx, f, cx)
                                })),
                        )
                    }),
            );
        }
        row.child(names)
    }
    pub fn chat_view(&self, i: usize, cx: &Context<Self>) -> Div {
        let p = self.p;
        let chat = &self.ai.chats[&i];
        let b = self.ai.book.as_ref().unwrap();
        let turns = b.turns(i);
        let header = b.header(i);
        let waiting = chat.rows.iter().rposition(|row| row.form.waiting);
        let sendable = !text(&header["Draft"]).trim().is_empty()
            || array(&header["Entries"])
                .iter()
                .any(|e| selected(e) && !attachments::waiting_entry(e, header, turns));
        let stop = chat.pending.is_some() || waiting.is_some() && !sendable;
        let view = cx.weak_entity();
        let reading = list(chat.viewport.list.clone(), move |n, w, cx| {
            view.update(cx, |this, cx| this.reading_turn(i, n, w, cx))
                .unwrap_or_else(|_| Empty.into_any_element())
        })
        .size_full();
        let bounds = chat.panel_bounds.clone();
        let owner = cx.weak_entity();
        let mut panel = v_flex()
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, _, cx| {
                        if b != bounds.replace(b) {
                            let weak = owner.clone();
                            let bounds = bounds.clone();
                            cx.defer(move |cx| {
                                let _ = weak.update(cx, |ws, cx| {
                                    if ws.ai.chats.get(&i).is_some_and(|chat| {
                                        std::rc::Rc::ptr_eq(&chat.panel_bounds, &bounds)
                                    }) {
                                        ws.fit_composer(i, bounds.get().size.height);
                                        cx.notify();
                                    }
                                });
                            })
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .track_focus(&chat.panel_focus)
            .min_w_0()
            .flex_1()
            .min_h_0()
            .bg(p.bg)
            .text_color(p.ink)
            .children(self.message_search(i, cx))
            .child(
                div()
                    .id(("chat", i))
                    .track_focus(&chat.viewport.focus)
                    .when(self.marking(i), |d| {
                        d.on_mouse_down_out(cx.listener(move |ws, _, _, cx| {
                            if ws.marking(i) && !ws.ai.has_popup() {
                                ws.stop_marking(cx);
                            }
                        }))
                    })
                    .capture_action(cx.listener(|this, _: &gpui_base::input::Copy, w, cx| {
                        let text = gpui_base::TextSelection::selected_text(w, cx);
                        if let Some(value) = this.math_selection(text.trim()) {
                            cx.write_to_clipboard(ClipboardItem::new_string(value));
                            cx.stop_propagation()
                        } else {
                            cx.propagate()
                        }
                    }))
                    .capture_key_down(cx.listener(move |this, e, w, cx| {
                        if let Some(chat) = this.ai.chats.get(&i)
                            && chat.viewport.focus.is_focused(w)
                        {
                            chat.viewport.key(e, w, cx)
                        }
                    }))
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |ws, e, w, cx| ws.auto_start(Key::Chat(i), e, w, cx)),
                    )
                    .capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.pan_press(Key::Chat(i), e, w, cx);
                        if e.button == MouseButton::Left
                            && !this.pan.grabbing()
                            && let Some(chat) = this.ai.chats.get_mut(&i)
                        {
                            chat.marks.jump = None;
                            chat.viewport.focus.focus(w, cx);
                        }
                    }))
                    .child(
                        self.branch_preview(i, cx)
                            .unwrap_or_else(|| reading.into_any_element()),
                    )
                    .child(chat.viewport.tracker(i, chat.pending.is_none(), cx))
                    .child(gpui_component::scroll::Scrollbar::vertical(
                        &chat.viewport.list,
                    )),
            );
        let notice = self.model_notice(header);
        if !notice.is_empty() && chat.status != notice {
            panel = panel.child(
                div()
                    .text_color(p.muted)
                    .text_size(px(13.))
                    .px_3()
                    .child(notice),
            )
        }
        if chat.pending.is_none() && !chat.status.is_empty() {
            panel = panel.child(
                div()
                    .px_3()
                    .py_1()
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child(chat.status.clone()),
            )
        }
        if chat.reading > 0 && (chat.pending.is_some() || chat.status != attachments::FORM_READING)
        {
            panel = panel.child(
                div()
                    .px_3()
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .child("正在读取附件…"),
            )
        }
        if let Some(dock) = self.pending_view(i, cx) {
            panel = panel.child(dock)
        }
        panel = panel
            .child(self.entry_bar(i, cx))
            .children(self.tray_view(i, cx));
        panel
            .relative()
            .child(
                v_flex()
                    .border_t_1()
                    .border_color(p.muted)
                    .bg(p.panel)
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .child(
                        h_flex()
                            .relative()
                            .items_start()
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .min_w_0()
                                    .capture_action(cx.listener(
                                        move |ws, _: &input::Undo, _, cx| ws.mention_replay(i, cx),
                                    ))
                                    .capture_action(cx.listener(
                                        move |ws, _: &input::Redo, _, cx| ws.mention_replay(i, cx),
                                    ))
                                    .children(self.mention_menu(i, cx))
                                    .child({
                                        let input = Editor::new(&chat.composer)
                                            .h(chat.height.editor)
                                            .text_size(px(15.))
                                            .line_height(px(20.))
                                            // Medium Editor already insets by 8 DIP per side.
                                            .pt(px(4.))
                                            .pb(px(1.))
                                            .appearance(false)
                                            .bordered(false)
                                            .aria_label("AI 对话输入");
                                        if self.settings.replace_currency_symbols {
                                            div()
                                                .relative()
                                                .child(input)
                                                .child(crate::typing::composer_layer(
                                                    &chat.composer,
                                                ))
                                                .into_any_element()
                                        } else {
                                            input.into_any_element()
                                        }
                                    }),
                            )
                            .child(
                                v_flex()
                                    .w(px(56.))
                                    .items_center()
                                    .gap(px(7.))
                                    .pt(px(8.))
                                    .children(
                                        [
                                            (
                                                true,
                                                "引导当前任务",
                                                gpui_kit_assets::IconName::CornerRightUp,
                                            ),
                                            (
                                                false,
                                                "排队作为下一轮",
                                                gpui_kit_assets::IconName::ListEnd,
                                            ),
                                        ]
                                        .map(
                                            |(steer, label, icon)| {
                                                Button::new(label)
                                                    .small()
                                                    .ghost()
                                                    .tooltip(label)
                                                    .icon(gpui_component::Icon::new(icon))
                                                    .disabled(
                                                        chat.pending.is_none() || chat.reading > 0,
                                                    )
                                                    .on_click(cx.listener(move |this, _, w, cx| {
                                                        this.change_queue(
                                                            i,
                                                            "",
                                                            queue::Action::Add(steer),
                                                            w,
                                                            cx,
                                                        )
                                                    }))
                                            },
                                        ),
                                    ),
                            )
                            .child(self.composer_handle(i, cx)),
                    )
                    .child(
                        h_flex()
                            .px_2()
                            .pb_1()
                            .gap_1()
                            .child(file_menu(
                                Button::new(("add-file", i))
                                    .ghost()
                                    .small()
                                    .label("＋")
                                    .tooltip("添加附件"),
                                i,
                                None,
                                cx,
                            ))
                            .child(self.picker(i, Choice::Permission, cx))
                            .child(self.picker(i, Choice::Effort, cx))
                            .child(div().flex_1())
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(p.muted)
                                    .child(self.ai.models.usage(header)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .max_w(px(118.))
                                    .text_ellipsis()
                                    .text_color(p.muted)
                                    .text_size(px(12.))
                                    .child(self.connection_name().to_owned()),
                            )
                            .child(self.picker(i, Choice::Model, cx))
                            .child(
                                Button::new(("send", i))
                                    .primary()
                                    .small()
                                    .disabled(!stop && chat.reading > 0)
                                    .when(stop, |d| {
                                        d.tooltip(if chat.pending.is_some() {
                                            "停止回答"
                                        } else {
                                            "停止等待并结束本轮"
                                        })
                                    })
                                    .label(if stop { "停止" } else { "发送" })
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        if stop {
                                            let chat = &this.ai.chats[&i];
                                            if let Some(n) = chat
                                                .pending
                                                .as_ref()
                                                .map(|(n, _)| *n)
                                                .or_else(|| {
                                                    chat.rows.iter().rposition(|r| r.form.waiting)
                                                })
                                            {
                                                this.end_turn(i, n, w, cx)
                                            }
                                        } else {
                                            this.submit(i, None, w, cx)
                                        }
                                    })),
                            ),
                    ),
            )
            .child(self.bookmark_layer(i, cx))
    }
}

// The menu entity and its item list live only while the menu is open.
// The component handles keyboard navigation, dismissal, scrolling and checks.
pub(super) struct Menu {
    pub(super) entity: Entity<PopupMenu>,
    pub(super) pos: Point<Pixels>,
    pub(super) _dismiss: Subscription,
}
impl Session {
    pub fn has_popup(&self) -> bool {
        self.popup.is_some()
    }
    pub fn popup_layer(&self) -> Option<AnyElement> {
        self.popup.as_ref().map(|m| {
            deferred(
                anchored()
                    .position(m.pos)
                    .snap_to_window_with_margin(px(14.))
                    .child(m.entity.clone()),
            )
            .into_any_element()
        })
    }
}
pub(super) fn menu_button(
    button: Button,
    owner: WeakEntity<Workspace>,
    build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
) -> Button {
    button.on_click(move |event, w, cx| {
        let mut pos = event.position();
        pos.x -= px(10.);
        let prev = w.focused(cx);
        let menu = PopupMenu::build(w, cx, |menu, w, cx| {
            let menu = if let Some(focus) = prev {
                menu.action_context(focus)
            } else {
                menu
            };
            build(menu, w, cx)
        });
        if menu.read(cx).is_empty() {
            return;
        }
        menu.focus_handle(cx).focus(w, cx);
        let _ = owner.update(cx, |this, cx| {
            let dismiss = cx.subscribe_in(&menu, w, |this, target, _: &DismissEvent, _, cx| {
                if this.ai.popup.as_ref().is_some_and(|m| &m.entity == target) {
                    this.ai.popup = None;
                    cx.notify()
                }
            });
            this.ai.popup = Some(Menu {
                entity: menu,
                pos,
                _dismiss: dismiss,
            });
            cx.notify();
        });
    })
}
