//! Keep GPUI's tab order (including radio groups and attachment buttons).
//! A keyboard move reveals just the new field in each enclosing viewport.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

type Slot = (usize, usize, usize);
struct FieldBounds {
    group: FocusHandle,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    table: Option<ScrollHandle>,
}
#[derive(Default)]
pub(in crate::ai) struct Traversal(RefCell<HashMap<Slot, FieldBounds>>);

fn displacement(start: Pixels, end: Pixels, low: Pixels, high: Pixels) -> Pixels {
    if start < low || end - start > high - low {
        start - low
    } else {
        (end - high).max(px(0.))
    }
}

impl Traversal {
    pub(super) fn prune(&self, w: &Window) {
        self.0.borrow_mut().retain(|_, f| f.group.is_rendered(w));
    }

    pub(super) fn wrap(
        &self,
        key: Slot,
        widget: Div,
        table: Option<&ScrollHandle>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let mut stops = self.0.borrow_mut();
        let f = stops.entry(key).or_insert_with(|| FieldBounds {
            group: cx.focus_handle(),
            bounds: Default::default(),
            table: None,
        });
        f.table = table.cloned();
        let bounds = f.bounds.clone();
        widget
            .on_children_prepainted(move |children, _, _| {
                if let Some(&b) = children.first() {
                    bounds.set(b)
                }
            })
            .track_focus(&f.group)
    }
}
impl Workspace {
    pub(crate) fn answer_tab(
        &self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = key.modifiers;
        if key.key != "tab" || (m != Modifiers::default() && m != Modifiers::shift()) {
            return false;
        }
        let Some(i) = self.ai.focused_chat(w, cx) else {
            return false;
        };
        let chat = &self.ai.chats[&i];
        if !chat.viewport.focus.contains_focused(w, cx) {
            return false;
        }
        chat.traversal.prune(w);
        let stops = chat.traversal.0.borrow();
        if !stops.values().any(|f| f.group.contains_focused(w, cx)) {
            return false;
        }
        if m.shift {
            w.focus_prev(cx)
        } else {
            w.focus_next(cx)
        }
        if let Some(f) = stops.values().find(|f| f.group.contains_focused(w, cx)) {
            let bounds = f.bounds.get().dilate(px(4.));
            if let Some(grid) = &f.table {
                let view = grid.bounds();
                let mut offset = grid.offset();
                offset.x -= displacement(bounds.left(), bounds.right(), view.left(), view.right());
                grid.set_offset(offset);
            }
            let view = chat.viewport.list.viewport_bounds();
            let dy = displacement(bounds.top(), bounds.bottom(), view.top(), view.bottom());
            if dy != px(0.) {
                chat.viewport.line.clear();
                chat.viewport.list.scroll_by(dy);
            }
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{displacement, px};
    #[test]
    fn reveal_the_clipped_edge_only() {
        for (a, b, d) in [
            (13., 95., 0.),
            (15., 105., 5.),
            (13., 105., 3.),
            (2., 85., -8.),
            (3., 150., -7.),
        ] {
            assert_eq!(displacement(px(a), px(b), px(10.), px(100.)), px(d))
        }
    }
}
