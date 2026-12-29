//! Navigation at the edges of a single pane's tab row. Arrows overlay the
//! row so their visibility cannot affect the layout that determines overflow.
use super::*;
use dock::Strip;
use std::time::Duration;
use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETWHEELSCROLLLINES, SystemParametersInfoW};

fn edges(x: Pixels, max: Pixels) -> [bool; 2] {
    [x > px(0.5), max - x > px(0.5)]
}
fn reveal(start: Pixels, end: Pixels, width: Pixels, shown: [bool; 2]) -> Pixels {
    let margin = px(30.);
    if start < if shown[0] { margin } else { px(0.) } {
        start - px(32.)
    } else if end > width - if shown[1] { margin } else { px(0.) } {
        if end - start > width - px(64.) {
            start - px(32.)
        } else {
            end - width + px(32.)
        }
    } else {
        px(0.)
    }
}
impl Strip {
    pub(crate) fn arrows(&self) -> [bool; 2] {
        edges(-self.offset().x, self.max_offset().x)
    }
    fn shift(&self, delta: Pixels) -> bool {
        let mut p = self.offset();
        let x = (p.x - delta).min(px(0.)).max(-self.max_offset().x);
        if p.x == x {
            return false;
        }
        p.x = x;
        self.set_offset(p);
        true
    }
    fn show_active(&self, active: Key, idx: usize) -> bool {
        let Some(tab) = self.bounds_for_item(idx) else {
            return false;
        };
        let target = (active, idx, tab.size.width);
        if self.revealed.replace(Some(target)) == Some(target) {
            return false;
        }
        let strip = self.bounds();
        let left = tab.left() + self.offset().x - strip.left();
        self.shift(reveal(
            left,
            left + tab.size.width,
            strip.size.width,
            self.arrows(),
        ))
    }
}
fn wheel(delta: ScrollDelta) -> Pixels {
    match delta {
        ScrollDelta::Pixels(p) => {
            if p.x != px(0.) {
                -p.x
            } else {
                -p.y
            }
        }
        ScrollDelta::Lines(p) => {
            if p.x != 0. {
                return px(-40. * p.x);
            }
            // Windows GPUI reports logical lines, TeXeed moves 120 DIP per notch.
            let mut lines = 3u32;
            unsafe {
                SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, (&raw mut lines).cast(), 0);
            }
            px(-120. * p.y / lines.max(1) as f32)
        }
    }
}
impl Workspace {
    pub(super) fn warn_preview(t: &Tab) -> bool {
        t.pdf
            .as_ref()
            .is_some_and(|pdf| t.failed || pdf.revision == u64::MAX)
    }
    pub(super) fn tab_hint(&self, key: Key) -> String {
        match key {
            Key::Chat(i) => self.ai.tab_title(i).unwrap_or_default(),
            Key::Source(i) | Key::Preview(i) => {
                let Some(t) = self.tabs.get(i) else {
                    return String::new();
                };
                if key.preview() && Self::warn_preview(t) {
                    if !t.failed {
                        return "结果已过期，请重新编译。当前显示上次成功版本。".into();
                    }
                    return "本次编译未生成有效预览，当前显示上次缓存的 PDF。请查看编译输出。"
                        .into();
                }
                let mut title = t.doc.path.display().to_string();
                if !key.preview() && t.dirty {
                    title.push_str("\n尚未保存")
                }
                title
            }
            _ => self.label(key),
        }
    }
    pub(super) fn strip(&self, g: &Group, cx: &Context<Self>) -> impl IntoElement {
        let p = self.p;
        let shown = g.strip.arrows();
        let active = g.active;
        let idx = g.keys.iter().position(|&k| k == active).unwrap_or_default();
        let strip = g.strip.clone();
        let weak = cx.weak_entity();
        let mut row = div()
            .relative()
            .h(px(32.))
            .min_w_0()
            .flex_1()
            .child(self.tab_items(g, cx))
            .child(
                canvas(
                    |b, w, _| w.insert_hitbox(b, HitboxBehavior::Normal),
                    move |_, hit, w, _| {
                        if strip.show_active(active, idx) || shown != strip.arrows() {
                            w.on_next_frame(move |_, cx| {
                                let _ = weak.update(cx, |_, cx| cx.notify());
                            });
                        }
                        if strip.max_offset().x > px(0.5) {
                            w.on_mouse_event(move |event: &ScrollEvent, phase, w, cx| {
                                if phase == DispatchPhase::Capture && hit.should_handle_scroll(w) {
                                    if strip.shift(wheel(event.delta)) {
                                        w.refresh()
                                    }
                                    cx.stop_propagation();
                                }
                            });
                        }
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size_full(),
            );
        for (i, visible) in shown.into_iter().enumerate() {
            if !visible {
                continue;
            }
            let left = i == 0;
            let h = g.strip.clone();
            let tip = if left {
                "还有左侧标签 · 向左浏览"
            } else {
                "还有右侧标签 · 向右浏览"
            };
            row = row.child(
                div()
                    .id(("tab-scroll", i))
                    .absolute()
                    .top(px(4.))
                    .h(px(24.))
                    .w(px(28.))
                    .when(left, |d| d.left_0())
                    .when(!left, |d| d.right_0())
                    // While dragging, let the root receive the release over the arrow.
                    .when(!matches!(self.gesture, Some(Gesture::Tab { .. })), |d| {
                        d.block_mouse_except_scroll()
                    })
                    .on_mouse_move(cx.listener(|ws, e: &MouseMoveEvent, _, cx| {
                        if matches!(ws.gesture, Some(Gesture::Tab { .. })) {
                            ws.move_pointer(e, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|ws, e: &MouseUpEvent, w, cx| {
                            if matches!(ws.gesture, Some(Gesture::Tab { .. })) {
                                ws.release_pointer(e, w, cx);
                            }
                        }),
                    )
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(p.panel)
                    .rounded_sm()
                    .hover(move |d| d.bg(p.hover))
                    .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip).build(w, cx))
                    .child(
                        icon(if left {
                            IconName::ChevronLeft
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(16.))
                        .text_color(p.ink),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        let amount = (h.bounds().size.width * 0.65).max(px(80.));
                        if h.shift(if left { -amount } else { amount }) {
                            cx.notify()
                        }
                        cx.stop_propagation()
                    })),
            );
        }
        row
    }
    pub(super) fn scroll_on_drag(&self, key: Key, cx: &mut Context<Self>) {
        let Some((_, g)) = self.layout.owner(key) else {
            return;
        };
        let handle = g.strip.clone();
        if handle.tracking.replace(true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if !this
                    .update(cx, |ws, cx| {
                        let Some(Gesture::Tab {
                            key: held,
                            drag: Some((pt, _)),
                            ..
                        }) = ws.gesture
                        else {
                            return false;
                        };
                        if held != key {
                            return false;
                        }
                        // Do not scroll a tab under an already displayed corner target.
                        if key.preview()
                            && ws
                                .target(key, pt, false)
                                .is_some_and(|t| matches!(t.action, Drop::Corner { .. }))
                        {
                            return true;
                        }
                        let b = handle.bounds();
                        if b.contains(&pt) {
                            let amount = if pt.x < b.left() + px(30.) {
                                -24.
                            } else if pt.x > b.right() - px(30.) {
                                24.
                            } else {
                                return true;
                            };
                            if handle.shift(px(amount)) {
                                cx.notify()
                            }
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
            handle.tracking.set(false)
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{edges, reveal};
    use gpui::px;
    #[test]
    fn keep_the_selected_title_clear_of_both_buttons() {
        assert_eq!(edges(px(0.5), px(82.)), [false, true]);
        assert_eq!(edges(px(81.6), px(82.)), [true, false]);
        assert_eq!(reveal(px(0.), px(112.), px(280.), [true, true]), px(-32.));
        assert_eq!(reveal(px(146.), px(280.), px(280.), [true, true]), px(32.));
        assert_eq!(reveal(px(146.), px(280.), px(280.), [true, false]), px(0.));
    }
}
