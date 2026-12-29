//! Left + right drag is a shared reading gesture. It consumes both releases,
//! including the one that would otherwise open a context menu.
use super::*;
use std::ops::Range;

#[derive(Default)]
pub struct Pan {
    first: Option<(Key, MouseButton)>,
    dragging: Option<(Key, Point<Pixels>)>,
    tail: Option<MouseButton>,
    selection: Option<(Range<usize>, bool, u64)>,
}

impl Pan {
    pub fn cancel_click(&mut self, button: MouseButton) {
        self.tail = Some(button);
    }
    pub fn grabbing(&self) -> bool {
        self.dragging.is_some()
    }
    pub fn release(&mut self, button: MouseButton) -> bool {
        if !matches!(button, MouseButton::Left | MouseButton::Right) {
            return false;
        }
        self.first = None;
        self.selection = None;
        if self.dragging.take().is_some() {
            self.tail = Some(if button == MouseButton::Left {
                MouseButton::Right
            } else {
                MouseButton::Left
            });
            return true;
        }
        self.tail.take() == Some(button)
    }
}
pub(crate) fn move_by(view: &ScrollHandle, delta: Point<Pixels>) {
    let dest = view.offset() + delta;
    let max = view.max_offset();
    view.set_offset(point(
        dest.x.clamp(-max.x, px(0.)),
        dest.y.clamp(-max.y, px(0.)),
    ))
}
impl Workspace {
    pub fn pan_press(
        &mut self,
        key: Key,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(e.button, MouseButton::Left | MouseButton::Right) {
            return;
        }
        let (scrollable, selection) = match key {
            Key::Source(i) => {
                let Some(t) = self.tabs.get(i) else { return };
                let Some(page) = t.markdown.as_ref().filter(|p| p.instant) else {
                    return;
                };
                let edit = t.editor.read(cx);
                let range = edit.selected_range();
                let reverse = range.end != edit.cursor();
                (
                    page.overflowing(e.position),
                    Some((range, reverse, t.revision)),
                )
            }
            Key::Preview(i) => {
                let Some(t) = self.tabs.get(i) else { return };
                let max = t.pages.scroll.max_offset();
                (max.x > px(0.) || max.y > px(0.), None)
            }
            Key::Chat(i) => (
                self.ai
                    .read_scroll(i)
                    .is_some_and(|s| s.max_offset_for_scrollbar().y > px(0.)),
                None,
            ),
            _ => return,
        };
        if !scrollable {
            return;
        }
        if self
            .pan
            .first
            .is_none_or(|(k, b)| k != key || b == e.button)
        {
            self.pan = Pan {
                first: Some((key, e.button)),
                selection,
                ..Pan::default()
            };
            return;
        }
        if let Key::Source(i) = key
            && let Some(t) = self.tabs.get_mut(i)
        {
            if let Some(page) = &mut t.markdown {
                page.begin_pan(e.position)
            }
            if let Some((range, reversed, revision)) = self.pan.selection.take()
                && t.revision == revision
            {
                t.editor.update(cx, |e, cx| {
                    e.set_selected_range_with_direction(range, reversed, cx)
                });
            }
        }
        self.clear_pdf_drag(cx);
        self.pan.dragging = Some((key, e.position));
        self.navigation = None;
        cx.stop_propagation();
        w.prevent_default();
        cx.notify()
    }
    pub fn pan_move(&mut self, pos: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let Some((key, prior)) = self.pan.dragging else {
            return;
        };
        self.pan.dragging = Some((key, pos));
        let delta = pos - prior;
        match key {
            Key::Preview(i) => {
                if let Some(t) = self.tabs.get_mut(i) {
                    move_by(&t.pages.scroll, delta);
                    t.pages.refresh(w, cx);
                    self.paper_scroll(i, w, cx);
                }
            }
            Key::Source(i) => {
                if let Some(page) = self.tabs.get(i).and_then(|t| t.markdown.as_ref()) {
                    page.pan(delta)
                }
            }
            Key::Chat(i) => {
                self.ai.cancel_read_jump(i);
                if let Some(view) = self.ai.read_scroll(i) {
                    view.scroll_by(-delta.y)
                }
            }
            _ => {}
        }
        cx.stop_propagation();
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn releases_are_consumed_exactly_once() {
        for (a, b) in [
            (MouseButton::Left, MouseButton::Right),
            (MouseButton::Right, MouseButton::Left),
        ] {
            let mut pan = Pan {
                dragging: Some((Key::Source(0), Point::default())),
                ..Pan::default()
            };
            assert!(pan.release(a));
            assert!(!pan.grabbing());
            assert!(pan.release(b));
            assert!(!pan.release(b));
        }
    }
}
