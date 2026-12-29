use super::*;
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::InputEvent,
    v_flex,
};
const BALL: f32 = 36.;
pub(super) struct Surface {
    search: Entity<InputState>,
    _observe: Subscription,
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    clip: ScrollHandle,
}
#[derive(Clone, Copy)]
pub(super) struct Drag {
    point: Point<Pixels>,
    start: Point<Pixels>,
    pos: Point<Pixels>,
    moved: bool,
}
fn matches(label: &str, quote: &str, q: &str) -> bool {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let label = label.to_lowercase();
    let bracket = q.starts_with('[') && q[1..].starts_with(char::is_numeric);
    let num = if bracket {
        q[1..].trim_end_matches(']')
    } else {
        &q
    };
    if num.starts_with(char::is_numeric) {
        if label.starts_with(num) || bracket && label.contains(&q) {
            return true;
        }
    } else if label.contains(&q) {
        return true;
    }
    quote.to_lowercase().contains(&q)
}
fn span(bounds: Bounds<Pixels>) -> Point<Pixels> {
    point(
        (bounds.size.width - px(BALL)).max(px(0.)),
        (bounds.size.height - px(BALL)).max(px(0.)),
    )
}
fn position(s: &Shelf, h: &Value) -> Point<Pixels> {
    let dim = span(s.bounds.get());
    s.drag.map(|d| d.pos).unwrap_or_else(|| {
        point(
            dim.x * (h["BookmarkBallX"].as_f64().unwrap_or(0.98).clamp(0., 1.) as f32),
            dim.y * (h["BookmarkBallY"].as_f64().unwrap_or(0.45).clamp(0., 1.) as f32),
        )
    })
}
impl Workspace {
    pub(crate) fn open_marks(
        &mut self,
        i: usize,
        keyboard: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return false;
        };
        if !keyboard && chat.marks.surface.take().is_some() {
            cx.notify();
            return true;
        }
        let search = cx.new(|cx| InputState::new(w, cx).placeholder("跳转到书签 · Ctrl+G"));
        let observe = cx.subscribe(&search, move |this, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change)
                && let Some(panel) = this
                    .ai
                    .chats
                    .get_mut(&i)
                    .and_then(|c| c.marks.surface.as_mut())
            {
                panel.chosen = None;
                panel.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify()
            }
        });
        chat.marks.surface = Some(Surface {
            search: search.clone(),
            _observe: observe,
            chosen: None,
            scroll: Default::default(),
            clip: Default::default(),
        });
        if keyboard {
            w.on_next_frame(move |w, cx| {
                search.update(cx, |e, cx| {
                    e.focus(w, cx);
                    e.select_all(w, cx)
                })
            })
        }
        cx.notify();
        true
    }
    fn choices(&self, i: usize, cx: &App) -> Vec<usize> {
        let shelf = &self.ai.chats[&i].marks;
        let Some(panel) = &shelf.surface else {
            return vec![];
        };
        let q = panel.search.read(cx).value();
        let mut indices = (0..shelf.entries.len())
            .filter(|&j| {
                let e = &shelf.entries[j];
                matches(&e.label, &e.quote, &q)
            })
            .collect::<Vec<_>>();
        if self.ai.book.as_ref().unwrap().header(i)["BookmarkSort"] == "alphabetical" {
            indices.sort_by_cached_key(|&j| shelf.entries[j].label.to_lowercase())
        }
        indices
    }
    pub(crate) fn intercept_mark_key(
        &mut self,
        k: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(k, "tab" | "up" | "down" | "enter" | "escape") {
            return false;
        }
        let Some(i) = self.ai.chats.iter().find_map(|(&i, c)| {
            c.marks
                .surface
                .as_ref()
                .filter(|p| {
                    p.search.read(cx).focus_handle(cx).is_focused(w)
                        && !p.search.read(cx).is_composing()
                })
                .map(|_| i)
        }) else {
            return false;
        };
        if matches!(k, "tab" | "enter") && self.choices(i, cx).is_empty() {
            return false;
        }
        self.mark_key(i, k, w, cx);
        true
    }
    fn mark_key(&mut self, i: usize, k: &str, w: &mut Window, cx: &mut Context<Self>) {
        let list = self.choices(i, cx);
        let chat = self.ai.chats.get_mut(&i).unwrap();
        let shelf = &mut chat.marks;
        let Some(panel) = &mut shelf.surface else {
            return;
        };
        match k {
            "escape" => {
                shelf.surface = None;
                chat.viewport.focus.focus(w, cx)
            }
            "up" | "down" if !list.is_empty() => {
                let j = if k == "up" {
                    panel.chosen.map_or(list.len() - 1, |n| n.saturating_sub(1))
                } else {
                    panel.chosen.map_or(0, |n| (n + 1).min(list.len() - 1))
                };
                panel.chosen = Some(j);
                panel.scroll.scroll_to_item(j, ScrollStrategy::Top)
            }
            "tab" | "enter" if !list.is_empty() => {
                let entry = &shelf.entries[list[panel.chosen.unwrap_or(0).min(list.len() - 1)]];
                if k == "tab" {
                    panel
                        .search
                        .update(cx, |s, cx| s.set_value(entry.label.clone(), w, cx))
                } else {
                    let id = entry.id.clone();
                    self.goto_mark(i, &id, w, cx)
                }
            }
            _ => return,
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify()
    }
    fn move_ball(
        &mut self,
        i: usize,
        p: Point<Pixels>,
        done: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(mut d) = chat.marks.drag else { return };
        let delta = p - d.point;
        let dim = span(chat.marks.bounds.get());
        d.moved |= delta.x.abs() >= px(4.) || delta.y.abs() >= px(4.);
        if d.moved {
            d.pos = point(
                (d.start.x + delta.x).clamp(px(0.), dim.x),
                (d.start.y + delta.y).clamp(px(0.), dim.y),
            );
        }
        chat.marks.drag = (!done).then_some(d);
        if done && d.moved {
            let h = self.ai.book.as_mut().unwrap().edit_header(i);
            h["BookmarkBallX"] = json!(d.pos.x / dim.x.max(px(1.)));
            h["BookmarkBallY"] = json!(d.pos.y / dim.y.max(px(1.)));
            self.save_chat_later(cx)
        } else if done {
            self.open_marks(i, false, w, cx);
        }
        cx.notify()
    }
    pub(in crate::ai) fn bookmark_layer(&self, i: usize, cx: &Context<Self>) -> Div {
        let s = &self.ai.chats[&i].marks;
        let h = self.ai.book.as_ref().unwrap().header(i);
        let p = self.p;
        let bounds = s.bounds.clone();
        let rect = bounds.get();
        let pos = position(s, h);
        let owner = cx.weak_entity();
        let dragging = s.drag.is_some();
        let layer = div().absolute().inset_0().child(
            canvas(
                |_, _, _| (),
                move |b, _, w, cx| {
                    if b != bounds.replace(b) {
                        let weak = owner.clone();
                        cx.defer(move |cx| {
                            let _ = weak.update(cx, |_, cx| cx.notify());
                        })
                    }
                    if dragging {
                        let weak = owner.clone();
                        w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture && e.dragging() {
                                let _ = weak
                                    .update(cx, |ws, cx| ws.move_ball(i, e.position, false, w, cx));
                            }
                        });
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                                let _ = owner
                                    .update(cx, |ws, cx| ws.move_ball(i, e.position, true, w, cx));
                                cx.stop_propagation()
                            }
                        });
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
        // Relative positioning also works on the first paint after a cold tab switch.
        // Leave exactly one diameter at the far edges of the positioning area.
        let x = h["BookmarkBallX"].as_f64().unwrap_or(0.98).clamp(0., 1.) as f32;
        let y = h["BookmarkBallY"].as_f64().unwrap_or(0.45).clamp(0., 1.) as f32;
        let area = div()
            .absolute()
            .top_0()
            .left_0()
            .right(px(BALL))
            .bottom(px(BALL));
        let layer = layer.child(
            area.child(
                div()
                    .absolute()
                    .when(dragging, |d| d.left(pos.x).top(pos.y))
                    .when(!dragging, |d| d.left(relative(x)).top(relative(y)))
                    .size(px(BALL))
                    .id(("bookmark-ball", i))
                    .rounded_full()
                    .bg(p.panel)
                    .border_1()
                    .border_color(p.line)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.muted)
                    .hover(move |d| d.bg(p.hover).text_color(p.ink))
                    .tooltip(|w, cx| {
                        gpui_component::tooltip::Tooltip::new("书签与跳转 · Ctrl+G").build(w, cx)
                    })
                    .child(
                        editor::icon(gpui_kit_assets::IconName::Bookmark)
                            .text_color(p.ink)
                            .flex_none(),
                    )
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |ws, e: &MouseDownEvent, w, cx| {
                            let dim = span(ws.ai.chats[&i].marks.bounds.get());
                            let pos = point(dim.x * x, dim.y * y);
                            ws.ai.chats.get_mut(&i).unwrap().marks.drag = Some(Drag {
                                point: e.position,
                                start: pos,
                                pos,
                                moved: false,
                            });
                            w.prevent_default();
                            cx.stop_propagation();
                            cx.notify()
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |ws, e: &MouseUpEvent, w, cx| {
                            ws.move_ball(i, e.position, true, w, cx);
                            cx.stop_propagation()
                        }),
                    ),
            ),
        );
        if rect.size.width < px(BALL) || rect.size.height < px(BALL) {
            return layer;
        }
        let Some(panel) = &s.surface else {
            return layer;
        };
        let list = self.choices(i, cx);
        let count = list.len();
        let width = px(360.).min(rect.size.width - px(8.));
        let left = if pos.x >= width + px(12.) {
            pos.x - width - px(8.)
        } else {
            (pos.x + px(BALL + 8.)).min(rect.size.width - width - px(4.))
        };
        let height = px((count.clamp(1, 4) * 29) as f32);
        let compact = rect.size.height < height + px(144.);
        let top = pos
            .y
            .min((rect.size.height - height - px(144.)).max(px(4.)));
        let alphabetical = h["BookmarkSort"] == "alphabetical";
        let order = view::menu_button(
            Button::new(("order", i))
                .small()
                .ghost()
                .label(if alphabetical {
                    "按字典序 ▾"
                } else {
                    "按行文顺序 ▾"
                }),
            cx.weak_entity(),
            {
                let owner = cx.weak_entity();
                move |mut menu, _, _| {
                    for (value, label) in [("document", "按行文顺序"), ("alphabetical", "按字典序")]
                    {
                        let owner = owner.clone();
                        menu=menu.item(PopupMenuItem::new(label).checked(alphabetical==(value=="alphabetical")).on_click(move|_,_,cx|{
                        let _=owner.update(cx,|ws,cx|{
                            ws.ai.book.as_mut().unwrap().edit_header(i)["BookmarkSort"]=json!(value);
                            if let Some(p)=ws.ai.chats.get_mut(&i).and_then(|c|c.marks.surface.as_mut()){p.chosen=None}
                            ws.save_chat_later(cx);cx.notify()
                        });
                    }))
                    }
                    menu
                }
            },
        );
        let mut body = v_flex()
            .id(("bookmarks", i))
            .absolute()
            .left(left)
            .top(top)
            .w(width)
            .max_h(rect.size.height - px(8.))
            .when(compact, |body| {
                body.track_scroll(&panel.clip)
                    .overflow_y_scroll()
                    .pr(px(21.))
            })
            .bg(p.raised)
            .border_1()
            .border_color(p.line)
            .rounded_lg()
            .shadow_md()
            .p_3()
            .gap_2()
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(p.ink)
            .capture_key_down(cx.listener(move |ws, e: &KeyDownEvent, w, cx| {
                ws.mark_key(i, &e.keystroke.key, w, cx)
            }))
            .on_mouse_down_out(cx.listener(move |ws, e: &MouseDownEvent, _, cx| {
                if !ws.ai.has_popup()
                    && !Bounds::new(rect.origin + pos, size(px(BALL), px(BALL)))
                        .contains(&e.position)
                {
                    if let Some(c) = ws.ai.chats.get_mut(&i) {
                        c.marks.surface = None
                    }
                    cx.notify()
                }
            }))
            .child(div().text_size(px(15.)).child("书签"))
            .child(Input::new(&panel.search).aria_label("跳转到书签"))
            .child(h_flex().justify_end().child(order));
        if count == 0 {
            body = body.child(
                div()
                    .text_color(p.muted)
                    .text_size(px(12.))
                    .child("没有匹配的书签"),
            )
        } else {
            body = body
                .child(
                    uniform_list(
                        ("mark-list", i),
                        count,
                        cx.processor(move |ws, range: Range<usize>, _, cx| {
                            let shelf = &ws.ai.chats[&i].marks;
                            range
                                .filter_map(|j| {
                                    let e = shelf.entries.get(*list.get(j)?)?;
                                    let id = e.id.clone();
                                    let remove = id.clone();
                                    let chosen =
                                        shelf.surface.as_ref().and_then(|p| p.chosen) == Some(j);
                                    let title = format!(
                                        "{}  {}",
                                        e.label,
                                        e.quote.chars().take(120).collect::<String>()
                                    );
                                    Some(
                                        h_flex()
                                            .id(("mark-row", j))
                                            .h(px(29.))
                                            .w_full()
                                            .rounded_sm()
                                            .when(count > 4, |d| d.pr(px(16.)))
                                            .when(chosen, |d| d.bg(p.selected))
                                            .hover(move |d| d.bg(p.hover))
                                            .child(
                                                div()
                                                    .id(("mark-target", j))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .cursor_pointer()
                                                    .child(title)
                                                    .on_click(cx.listener(move |ws, _, w, cx| {
                                                        ws.goto_mark(i, &id, w, cx)
                                                    })),
                                            )
                                            .child(
                                                Button::new(("delete-mark", j))
                                                    .ghost()
                                                    .xsmall()
                                                    .label("×")
                                                    .tooltip("删除标签")
                                                    .on_click(cx.listener(move |ws, _, _, cx| {
                                                        ws.change_marks(
                                                            i,
                                                            |v| v.retain(|b| b["Id"] != remove),
                                                            cx,
                                                        )
                                                    })),
                                            ),
                                    )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .w_full()
                    .h(height)
                    .flex_none()
                    .track_scroll(&panel.scroll),
                )
                .when(count > 4, |body| {
                    body.child(gpui_component::scroll::Scrollbar::vertical(&panel.scroll))
                })
        }
        layer.child(body).when(compact, |layer| {
            layer.child(
                gpui_component::scroll::Scrollbar::vertical(&panel.clip).id(("bookmark-clip", i)),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn distinguish_numeric_prefix_from_other_substrings() {
        assert!(!matches("312", "", "12"));
        assert!(matches("12 条件", "", "[12]"));
        assert!(matches("条件 [12]", "", "[12"));
        assert!(matches("A 条件", "proof", "PRO"));
        assert!(matches("A 条件", "", "a "));
    }
}
