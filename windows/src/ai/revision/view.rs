use super::*;
use gpui_component::Disableable;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Sizable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::Textarea,
    menu::{PopupMenu, PopupMenuItem},
    v_flex,
};
use marks::Region;
impl Workspace {
    pub(in crate::ai) fn revision_actions(
        &self,
        i: usize,
        n: usize,
        hit: Option<(usize, usize)>,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu) -> PopupMenu + use<> {
        let can = self
            .ai
            .book
            .as_ref()
            .and_then(|b| b.turns(i).get(n))
            .is_some_and(model::can_edit)
            && self.ai.chats[&i]
                .pending
                .as_ref()
                .is_none_or(|(ix, _)| *ix != n);
        let a = cx.weak_entity();
        let b = a.clone();
        let c = a.clone();
        move |m| {
            if !can {
                return m;
            }
            let a = a.clone();
            let b = b.clone();
            let c = c.clone();
            m.separator()
                .item(
                    PopupMenuItem::new(if hit.is_some() {
                        "整理这一段"
                    } else {
                        "整理这一轮"
                    })
                    .on_click(move |_, w, cx| {
                        let _ = a.update(cx, |ws, cx| ws.start_revision(i, n, hit, w, cx));
                    }),
                )
                .item(
                    PopupMenuItem::new("请 AI 改这一轮").on_click(move |_, w, cx| {
                        let _ = b.update(cx, |ws, cx| {
                            if let Some(chat) = ws.ai.chats.get(&i) {
                                chat.composer.update(cx, |e, cx| {
                                    let old = e.value();
                                    let prior =
                                        regex::Regex::new(r"^请改写第 [0-9]+ 轮：").unwrap();
                                    let value = format!(
                                        "请改写第 {} 轮：{}",
                                        n + 1,
                                        prior.replace(&old, "")
                                    );
                                    let at = value.len();
                                    e.set_value(value, w, cx);
                                    e.focus(w, cx);
                                    e.set_selected_range(at..at, cx);
                                });
                                ws.ai.book.as_mut().unwrap().edit_header(i)["Draft"] =
                                    json!(chat.composer.read(cx).value().to_string());
                                ws.save_chat_later(cx);
                            }
                        });
                    }),
                )
                .item(PopupMenuItem::new("编辑历史").on_click(move |_, w, cx| {
                    let _ = c.update(cx, |ws, cx| ws.revision_history(i, n, w, cx));
                }))
        }
    }
    pub(in crate::ai) fn revision_menu(
        &mut self,
        i: usize,
        n: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let actions = self.revision_actions(i, n, None, cx);
        let m = PopupMenu::build(w, cx, move |m, _, _| actions(m));
        self.open_context(m, pos, w, cx)
    }
    fn revision_history(&self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let t = &self.ai.book.as_ref().unwrap().turns(i)[n];
        let mut versions = vec![];
        let mut numbered = array(&t["RevisionHistory"]).to_vec();
        if numbered.is_empty() {
            numbered.push(json!({"Author":"ai","Id":"original","At":t["AnsweredAt"]}))
        }
        for (k, v) in numbered.iter().enumerate().rev() {
            let label = match text(&v["Author"]) {
                "user" => "用户",
                _ => "AI",
            };
            let name = if k == 0 {
                "原答".to_owned()
            } else {
                format!("修订 {k}")
            };
            let title = format!("{name}　{label}　{}", folding::stamp(&v["At"]));
            let body = serde_json::from_value::<Vec<Block>>(v["Rows"].clone())
                .ok()
                .map(|rows| {
                    let mut segments = rows
                        .iter()
                        .map(|r| r.segment_id.as_str())
                        .collect::<Vec<_>>();
                    segments.dedup();
                    segments
                        .into_iter()
                        .map(|id| {
                            v["Sources"][id]
                                .as_str()
                                .map(str::to_owned)
                                .unwrap_or_else(|| assemble(&rows, id).0)
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n")
                })
                .unwrap_or_else(|| text(&t["Answer"]).into());
            versions.push((title, body))
        }
        let p = self.p;
        w.open_dialog(cx, move |d, _, _| {
            d.title(format!("第 {} 轮 · 编辑历史", n + 1))
                .width(px(680.))
                .child(
                    v_flex()
                        .gap_3()
                        .id("revisions")
                        .max_h(px(480.))
                        .overflow_y_scrollbar()
                        .children(versions.iter().map(|(label, body)| {
                            v_flex()
                                .gap_1()
                                .border_b_1()
                                .border_color(p.line)
                                .pb_3()
                                .child(div().text_color(p.accent).child(label.clone()))
                                .child(
                                    div()
                                        .text_size(px(16.))
                                        .line_height(px(26.))
                                        .child(body.clone()),
                                )
                        })),
                )
        });
    }
    fn block_menu(
        &mut self,
        key: (usize, usize),
        index: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (i, n) = key;
        let Some(s) = self.ai.chats.get(&i).and_then(|c| c.revisions.get(&n)) else {
            return;
        };
        let Some(row) = s.draft.rows.get(index) else {
            return;
        };
        if s.saving {
            return;
        }
        let current = (!row.locked).then_some(row.level);
        let count = s.selecting.as_ref().map(HashSet::len);
        let owner = cx.weak_entity();
        let m = PopupMenu::build(w, cx, move |mut menu, w, cx| {
            if count.is_none()
                && let Some(current) = current
            {
                let owner = owner.clone();
                menu = menu.submenu("段落类型", w, cx, move |mut child, _, _| {
                    for level in 0..=6 {
                        let label = if level == 0 {
                            "正文".to_owned()
                        } else {
                            format!("{level} 级标题")
                        };
                        let owner = owner.clone();
                        child = child.item(
                            PopupMenuItem::new(label)
                                .checked(current == level)
                                .on_click(move |_, w, cx| {
                                    let _ = owner.update(cx, |ws, cx| {
                                        ws.set_level(key, index, level, w, cx)
                                    });
                                }),
                        )
                    }
                    child
                });
            }
            let toggle = owner.clone();
            menu = menu.item(
                PopupMenuItem::new(if count.is_some() {
                    "取消选择"
                } else {
                    "选择段落"
                })
                .on_click(move |_, w, cx| {
                    let _ = toggle.update(cx, |ws, cx| ws.toggle_paragraph_mode(key, w, cx));
                }),
            );
            if let Some(count) = count {
                let delete = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(format!("删除所选 {count} 段"))
                        .disabled(count == 0)
                        .on_click(move |_, w, cx| {
                            let _ = delete.update(cx, |ws, cx| ws.delete_paragraphs(key, w, cx));
                        }),
                );
            }
            menu.item(PopupMenuItem::new("取消整理").on_click(move |_, w, cx| {
                let _ = owner.update(cx, |ws, cx| {
                    if ws
                        .ai
                        .chats
                        .get(&i)
                        .and_then(|c| c.revisions.get(&n))
                        .is_some_and(|s| !s.saving)
                    {
                        ws.cancel_revision(i, n, w, cx)
                    }
                });
            }))
        });
        self.open_context(m, pos, w, cx)
    }
    pub(in crate::ai) fn revision_view(
        &self,
        i: usize,
        n: usize,
        state: &Editing,
        cx: &Context<Self>,
    ) -> Div {
        let p = self.p;
        let mut levels = [0usize; 6];
        let mut rows = v_flex().track_focus(&state.focus).w_full().gap(px(12.));
        for (index, r) in state.draft.rows.iter().enumerate() {
            let mut row = h_flex()
                .id(("paragraph", index))
                .items_start()
                .min_h(px(28.125))
                .gap_2()
                .w_full();
            if r.level > 0 {
                let l = r.level as usize;
                levels[l - 1] += 1;
                levels[l..].fill(0);
                let number = levels[..l]
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(".");
                row = row.child(
                    div()
                        .text_color(p.heading)
                        .id(("revision-heading", index))
                        .when(
                            !state.saving && state.selecting.is_none() && !r.locked,
                            |d| {
                                d.cursor_text().on_click(cx.listener(move |ws, _, w, cx| {
                                    ws.focus_revision((i, n), index, 0, w, cx)
                                }))
                            },
                        )
                        .child(if state.input(index).is_some() {
                            "#".repeat(l)
                        } else {
                            format!("[{}:{number}]", n + 1)
                        }),
                )
            }
            if !state.saving {
                row =
                    row.capture_any_mouse_down(cx.listener(move |ws, e: &MouseDownEvent, w, cx| {
                        if e.button == MouseButton::Right {
                            ws.block_menu((i, n), index, e.position, w, cx);
                            cx.stop_propagation();
                            w.prevent_default()
                        }
                    }))
            }
            if let Some(picked) = &state.selecting
                && !state.saving
                && !r.locked
            {
                row = row
                    .cursor_pointer()
                    .when(picked.contains(&index), |r| r.bg(p.selected))
                    .when(!picked.contains(&index), |r| {
                        r.hover(move |r| r.bg(p.hover))
                    })
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        if let Some(s) = ws
                            .ai
                            .chats
                            .get_mut(&i)
                            .and_then(|c| c.revisions.get_mut(&n))
                            && !s.saving
                            && let Some(picked) = &mut s.selecting
                        {
                            if !picked.insert(index) {
                                picked.remove(&index);
                            }
                            s.focus.focus(w, cx);
                            cx.notify()
                        }
                    }));
            }
            if let Some(field) = state.input(index) {
                row = row.child(
                    div()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .ml(px(-4.))
                        .child(
                            Textarea::new(field)
                                .xsmall()
                                .appearance(false)
                                .text_size(px(18.))
                                .line_height(px(28.125))
                                .px_0()
                                .py_0()
                                .bordered(false)
                                .disabled(state.saving)
                                .aria_label("整理段落"),
                        )
                        .when(
                            self.settings.replace_currency_symbols && !state.saving,
                            |d| d.child(crate::typing::composer_layer(field)),
                        ),
                )
            } else {
                let range = 0..r.text.len();
                let projection = state
                    .math
                    .as_ref()
                    .map(|m| m.projected(index, &r.text, range.clone(), cx));
                let region = Region {
                    i,
                    n,
                    s: (!r.locked && !state.saving && state.selecting.is_none()).then_some(index),
                };
                let mut content = marks::Rich::new(
                    cx.weak_entity(),
                    region,
                    "draft",
                    &r.text,
                    range,
                    projection,
                )
                .selectable(false);
                if !r.links.is_empty() {
                    content.add_links(branch_links::Links::draft(
                        region,
                        r.links.iter().map(|l| {
                            (
                                marks::utf8(&r.text, l.offset).unwrap_or(r.text.len()),
                                l.label.clone(),
                                l.id.starts_with("bookmark:"),
                            )
                        }),
                    ));
                }
                row = row.child(div().flex_1().min_w_0().min_h(px(28.)).child(content));
            }
            rows = rows.child(row)
        }
        if !state.error.is_empty() {
            rows = rows.child(
                div()
                    .text_size(px(14.))
                    .text_color(p.error)
                    .child(state.error.clone()),
            )
        }
        rows.child(
            h_flex()
                .justify_end()
                .pr(px(48.))
                .gap_2()
                .child(
                    Button::new("discard-revision")
                        .ghost()
                        .small()
                        .label("放弃整理")
                        .disabled(state.saving)
                        .on_click(cx.listener(move |ws, _, w, cx| ws.cancel_revision(i, n, w, cx))),
                )
                .child(
                    Button::new("save-revision")
                        .primary()
                        .small()
                        .label(if state.saving {
                            "正在校验"
                        } else {
                            "完成整理"
                        })
                        .tooltip("Ctrl+S")
                        .disabled(state.saving)
                        .on_click(cx.listener(move |ws, _, w, cx| ws.commit_revision(i, n, w, cx))),
                ),
        )
    }
}
