use super::*;
use crate::Palette;
use std::{cell::Cell, rc::Rc};

#[derive(Clone)]
pub struct Location {
    pub chat: usize,
    pub turn: usize,
    pub index: usize,
    pub segment: usize,
    pub start: usize,
    pub identity: Arc<()>,
    tag: String,
    formula: tex::Formula,
    target: Target,
}
pub struct Preview {
    pub location: Option<Location>,
    pos: Point<Pixels>,
}
impl Preview {
    pub fn draw(&self, p: Palette, w: &Window, cx: &mut App) -> AnyElement {
        let mut body = div()
            .id("equation-preview")
            .occlude()
            .rounded_md()
            .border_1()
            .border_color(p.line)
            .bg(p.panel)
            .shadow_lg()
            .px_4()
            .py_3()
            .flex()
            .items_center()
            .gap_3()
            .text_color(p.ink)
            .text_size(px(18.))
            .line_height(px(28.125))
            .max_w(w.viewport_size().width - px(40.))
            .max_h(w.viewport_size().height - px(60.))
            .overflow_scroll();
        if let Some(t) = &self.location {
            let image = match cache::request(&t.formula, &t.target, cx) {
                Some(Ok(a)) => glyph(&a, px(18. * 1.15), p.ink),
                Some(Err(e)) => div().text_color(p.error).child(e),
                None => div().text_color(p.muted).child(t.formula.source.clone()),
            };
            body = body
                .child(image)
                .child(number(t.tag.rsplit(':').next().unwrap_or(&t.tag)))
        } else {
            body = body.child("未找到引用的公式")
        }
        deferred(
            anchored()
                .position(self.pos)
                .snap_to_window_with_margin(px(12.))
                .child(body),
        )
        .into_any_element()
    }
}
pub(super) fn number(tag: &str) -> Div {
    div()
        .flex_none()
        .font_family("Times New Roman")
        .text_size(px(18.))
        .line_height(px(28.125))
        .child(format!("({tag})"))
}
impl Equations {
    pub fn find(&self, key: &str, segment: Option<usize>, from: usize) -> Option<Location> {
        let mut matches = self.data.tokens.iter().enumerate().filter(|(_, t)| {
            segment.is_none_or(|s| s == t.segment)
                && t.formula.as_ref().is_some_and(|f| f.display)
                && (t.label.as_deref() == Some(key)
                    || t.tag.as_deref() == Some(key)
                    || key
                        .strip_prefix("eq-")
                        .is_some_and(|n| Some(n) == t.tag.as_deref()))
        });
        let (index, t) = matches.next()?;
        if matches.next().is_some() {
            return None;
        }
        let target = self.data.target.clone();
        let tag = t.tag.as_ref()?;
        Some(Location {
            chat: target.chat,
            turn: target.turn,
            index,
            segment: t.segment,
            start: t.range.start,
            identity: target.identity.clone(),
            tag: if from == target.turn {
                tag.clone()
            } else {
                format!("{}:{tag}", target.turn + 1)
            },
            formula: t.formula.clone()?,
            target,
        })
    }
}
impl Data {
    pub(super) fn reference(
        &self,
        index: usize,
        em: Pixels,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let token = &self.tokens[index];
        let label = token.reference.as_deref()?;
        let target = &self.target;
        let owner = target.owner.upgrade()?;
        let view = owner.read(cx);
        let p = view.p;
        let dest = view.resolve_math(target.chat, target.turn, token.segment, label);
        let tag = dest
            .as_ref()
            .map_or_else(|| format!("{label} ?"), |loc| loc.tag.clone());
        let text = if token.parentheses {
            format!("({tag})")
        } else {
            tag
        };
        let direct = !token.parentheses
            && !label
                .split_once(':')
                .is_some_and(|(n, _)| n.parse::<usize>().is_ok());
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let anchor = bounds.clone();
        let owner = target.owner.clone();
        let activate = Rc::new(move |jump: bool, w: &mut Window, cx: &mut App| {
            let b: Bounds<Pixels> = anchor.get();
            let preview = Preview {
                location: dest.clone(),
                pos: point(b.left(), b.bottom() + px(3.)),
            };
            let _ = owner.update(cx, |this, cx| {
                this.open_equation(preview, direct || jump, w, cx)
            });
            cx.stop_propagation()
        });
        let click = activate.clone();
        let link = div()
            .on_children_prepainted(move |boxes, _, _| {
                if let Some(b) = boxes.first() {
                    bounds.set(*b)
                }
            })
            .id(("equation-link", index))
            .focusable()
            .cursor_pointer()
            .text_color(p.accent)
            .font_family("Times New Roman")
            .text_size(em)
            .line_height(em * 1.25)
            .hover(|s| s.underline())
            .focus_visible(|s| s.bg(p.selected))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |e, w, cx| click(e.click_count() == 2, w, cx))
            .on_key_down(move |e, w, cx| {
                let m = e.keystroke.modifiers;
                if e.keystroke.key == "enter" && !m.shift && !m.alt && !m.platform {
                    w.prevent_default();
                    activate(m.control, w, cx)
                }
            })
            .child(text);
        Some(InlineElement::new(link).with_baseline(em * 0.95))
    }
}
