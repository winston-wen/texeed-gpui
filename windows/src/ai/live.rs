//! Keep partial output outside the persisted form. A streamed text delta cannot
//! create a submission, change the saved answers, or claim a bookmark.
use super::*;
use std::{cell::RefCell, time::Duration};

pub(super) struct Chunk {
    pub segment: form::Segment,
    pub math: Option<math::Equations>,
}
#[derive(Default)]
pub(super) struct Preview(RefCell<Option<Box<Chunk>>>);
impl Preview {
    pub fn owns(&self, id: &std::sync::Arc<()>) -> bool {
        self.0
            .borrow()
            .as_ref()
            .and_then(|c| c.math.as_ref())
            .is_some_and(|m| m.owns(id))
    }
    pub fn has(&self, key: &str) -> bool {
        self.0
            .borrow()
            .as_ref()
            .is_some_and(|c| c.segment.headings.iter().any(|h| h.key == key))
    }
    pub fn show<T>(
        &self,
        text: &str,
        prev: &[form::Segment],
        target: (usize, usize, &str),
        cx: &Context<Workspace>,
        f: impl FnOnce(&Chunk) -> T,
    ) -> T {
        let mut state = self.0.borrow_mut();
        if state.as_ref().is_none_or(|c| c.segment.text != text) {
            let (i, n, id) = target;
            let mut segment = form::Segment::parse(id, text, false);
            sections::continue_numbering(prev, &mut segment);
            let math = math::Equations::new(cx.weak_entity(), i, n, std::iter::once(text));
            *state = Some(Box::new(Chunk { segment, math }));
        }
        f(state.as_ref().unwrap())
    }
}

#[derive(IntoElement)]
pub(super) struct Lamp(pub Hsla, pub f32);

impl RenderOnce for Lamp {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        if !cx.reduce_motion() {
            // Only the composited sprite changes. The reading list does not
            // remeasure text, equations or forms at the display refresh rate.
            svg().data(br#"<svg xmlns="http://www.w3.org/2000/svg" width="13" height="13" viewBox="0 0 13 13"><circle cx="6.5" cy="6.5" r="6.5"/></svg>"#)
                .flex_none().size(px(self.1)).text_color(self.0)
                .with_timed_transformation(TimedTransformation::new(Duration::from_millis(1600))
                    .from(Transformation::alpha(0.35)).to(Transformation::alpha(1.)).alternate().with_max_fps(30.))
                .into_any_element()
        } else {
            let state = w.use_keyed_state("reply-blink", cx, |_, _| Blink {
                color: self.0,
                size: self.1,
                filled: true,
                next: None,
            });
            state.update(cx, |s, _| {
                s.color = self.0;
                s.size = self.1
            });
            state.into_any_element()
        }
    }
}
struct Blink {
    color: Hsla,
    size: f32,
    filled: bool,
    next: Option<Task<()>>,
}
impl Render for Blink {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let weak = cx.weak_entity();
        div()
            .flex_none()
            .size(px(self.size))
            .rounded_full()
            .border(px(1.5))
            .border_color(self.color)
            .when(self.filled, |d| d.bg(self.color))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        if !bounds.intersects(&w.content_mask().bounds) {
                            return;
                        }
                        let _ = weak.update(cx, |s, cx| {
                            if s.next.is_none() {
                                s.next = Some(cx.spawn(async move |this, cx| {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(500))
                                        .await;
                                    let _ = this.update(cx, |s, cx| {
                                        s.next = None;
                                        s.filled = !s.filled;
                                        cx.notify()
                                    });
                                }));
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}
