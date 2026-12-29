//! Each open chat has its own editor height. The size is local to the panel
//! and never changes the source text, line count or saved conversation.
use super::*;

const MIN: f32 = 20. + 12. + 9.;
pub(super) struct Height {
    pub editor: Pixels,
    max: Pixels,
}
impl Default for Height {
    fn default() -> Self {
        Self {
            editor: px(MIN + 40.),
            max: px(MIN + 40.),
        }
    }
}
impl Height {
    fn fit(&mut self, panel: Pixels) {
        if panel > px(0.) {
            self.max = (panel * 0.65).max(px(MIN));
            self.editor = self.editor.min(self.max);
        }
    }
    fn drag(&mut self, wanted: Pixels) {
        self.editor = wanted.clamp(px(MIN), self.max);
    }
}
impl Workspace {
    pub(super) fn fit_composer(&mut self, i: usize, height: Pixels) {
        if let Some(chat) = self.ai.chats.get_mut(&i) {
            chat.height.fit(height)
        }
    }
    pub(crate) fn resize_composer(&mut self, i: usize, height: Pixels) {
        if let Some(chat) = self.ai.chats.get_mut(&i) {
            chat.height.drag(height)
        }
    }
    pub(super) fn composer_handle(&self, i: usize, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id(("composer-resize", i))
            .absolute()
            .left_0()
            .right_0()
            .top_0()
            .h(px(4.))
            .cursor_row_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |ws, e: &MouseDownEvent, w, cx| {
                    let bottom = e.position.y + ws.ai.chats[&i].height.editor;
                    ws.gesture = Some(crate::panes::Gesture::Composer(i, bottom));
                    w.prevent_default();
                    cx.stop_propagation();
                }),
            )
    }
}
#[::core::prelude::v1::test]
fn local_height_limits_survive_layout_changes() {
    let mut size = Height::default();
    size.fit(px(600.));
    assert_eq!(size.editor, px(81.));
    size.drag(px(600.));
    assert_eq!(size.editor, px(390.));
    size.fit(px(200.));
    size.fit(px(500.));
    assert_eq!(size.editor, px(130.));
    size.fit(px(0.));
    assert_eq!(size.editor, px(130.));
    size.drag(px(-40.));
    assert_eq!(size.editor, px(41.));
    assert_eq!(Height::default().editor, px(81.));
}
