use super::*;
use gpui_component::Sizable;
use input::{Input, InputEvent, InputState};

pub struct Navigation {
    pub scroll: ScrollHandle,
    pub retained_width: Option<Pixels>,
    pub zoom: zoom::Zoom,
    pub settled_width: std::rc::Rc<std::cell::Cell<Option<Pixels>>>,
    field: Entity<InputState>,
    pub focus: FocusHandle,
    pub temporary_inversion: bool,
    _events: Subscription,
    pub current: usize,
    pub highlight: Option<synctex::Marker>,
    pub clear_marker: Option<Task<()>>,
    count: usize,
    displayed: String,
}

fn parse_page(text: &str, total: usize) -> Option<usize> {
    let text = text.trim();
    if text.len() > 10 || !text.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse::<usize>().ok().filter(|n| *n > 0 && *n <= total)
}
impl Navigation {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let field = cx.new(|cx| InputState::new(w, cx));
        let events = cx.subscribe_in(&field, w, |this, field, event: &InputEvent, w, cx| {
            let Some(tab) = this.tabs.iter_mut().find(|t| t.pages.field == *field) else {
                return;
            };
            let pages = &mut tab.pages;
            match event {
                InputEvent::Focus => {
                    // A mouse hit places the caret after focus dispatch. Select after that placement.
                    let field = field.downgrade();
                    let value = pages.displayed.clone();
                    w.on_next_frame(move |w, cx| {
                        let _ = field.update(cx, |e, cx| {
                            if e.focus_handle(cx).is_focused(w) && e.value().as_ref() == value {
                                e.select_all(w, cx)
                            }
                        });
                    });
                }
                InputEvent::Blur | InputEvent::PressEnter { .. } => {
                    pages.commit(w, cx);
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        field.update(cx, |e, cx| e.select_all(w, cx))
                    }
                    cx.notify();
                }
                _ => {}
            }
        });
        Self {
            scroll: ScrollHandle::new(),
            retained_width: None,
            zoom: Default::default(),
            settled_width: Default::default(),
            field,
            focus: cx.focus_handle(),
            temporary_inversion: false,
            _events: events,
            current: 0,
            highlight: None,
            clear_marker: None,
            count: 0,
            displayed: String::new(),
        }
    }
    pub fn focused(&self, w: &Window, cx: &App) -> bool {
        self.focus.is_focused(w) || self.field.read(cx).focus_handle(cx).is_focused(w)
    }
    pub fn key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Workspace>) -> bool {
        if !self.focus.is_focused(w) {
            return false;
        }
        let mut pos = self.scroll.offset();
        let step = self.scroll.bounds().size.height;
        let max = self.scroll.max_offset();
        match key {
            "home" => pos.y = px(0.),
            "end" => pos.y = -max.y,
            "up" => pos.y += px(16.),
            "down" => pos.y -= px(16.),
            "left" => pos.x += px(16.),
            "right" => pos.x -= px(16.),
            "pageup" => pos.y += step,
            "pagedown" => pos.y -= step,
            _ => return false,
        }
        self.scroll.set_offset(point(
            pos.x.clamp(-max.x, px(0.)),
            pos.y.clamp(-max.y, px(0.)),
        ));
        self.refresh(w, cx);
        // ScrollHandle::set_offset does not invalidate a frame. A key can move
        // within the same page without changing the number in the footer.
        cx.notify();
        true
    }
    fn commit(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        let text = self.field.read(cx).value();
        if text.as_ref() == self.displayed {
            return;
        }
        if let Some(n) = parse_page(&text, self.count) {
            self.current = n;
            self.scroll.scroll_to_top_of_item(n - 1);
        }
        self.display(w, cx);
        cx.notify();
    }
    fn display(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.displayed = self.current.to_string();
        self.field
            .update(cx, |e, cx| e.set_value(self.displayed.clone(), w, cx));
    }
    fn edited(&self, cx: &App) -> bool {
        self.field.read(cx).value().as_ref() != self.displayed
    }
    pub fn reset_count(&mut self, count: usize, w: &mut Window, cx: &mut Context<Workspace>) {
        if self.zoom.pending.is_none() && self.count == 0 && self.current > 1 && count > 0 {
            self.scroll
                .scroll_to_top_of_item(self.current.min(count) - 1)
        }
        self.count = count;
        self.current = self.current.max(1).min(count);
        if !self.edited(cx) {
            self.display(w, cx)
        }
    }
    pub fn refresh(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        if self.count == 0 {
            return;
        }
        let mut i = self.scroll.top_item().min(self.count - 1);
        let center = self.scroll.bounds().center().y - self.scroll.offset().y;
        while i + 1 < self.count
            && self
                .scroll
                .bounds_for_item(i)
                .is_some_and(|b| b.bottom() < center)
        {
            i += 1
        }
        if self.current != i + 1 {
            self.current = i + 1;
            if !self.edited(cx) {
                self.display(w, cx)
            }
        }
    }
    pub fn footer(&self, count: usize, p: Palette, cx: &Context<Workspace>) -> Div {
        let row = div().flex().items_center().gap_1();
        if count == 0 {
            return row.child("等待首次编译");
        }
        let field = self.field.clone();
        let id = field.entity_id();
        row.child("第")
            .child(
                div()
                    .id("page-field")
                    .on_mouse_down_out(cx.listener(move |this, _, w, cx| {
                        if let Some(tab) = this
                            .tabs
                            .iter_mut()
                            .find(|t| t.pages.field.entity_id() == id)
                            && tab.pages.edited(cx)
                        {
                            tab.pages.commit(w, cx)
                        }
                    }))
                    .capture_any_mouse_down(move |event, w, cx| {
                        if event.button == MouseButton::Left
                            && !field.read(cx).focus_handle(cx).is_focused(w)
                        {
                            field.update(cx, |e, cx| {
                                e.focus(w, cx);
                                e.select_all(w, cx)
                            });
                            cx.stop_propagation();
                        }
                    })
                    .w(px(42.))
                    .h(px(22.))
                    .bg(p.bg)
                    .rounded_sm()
                    .border_1()
                    .border_color(p.line)
                    .child(
                        Input::new(&self.field)
                            .xsmall()
                            .appearance(false)
                            .text_center()
                            .p_0()
                            .bordered(false)
                            .h(px(20.))
                            .aria_label("当前页码"),
                    ),
            )
            .child(format!("/ {count} 页"))
            .when(self.temporary_inversion, |d| {
                d.child("已反色，按 Ctrl+I 还原")
            })
    }
}
#[::core::prelude::v1::test]
fn validate_page_input() {
    assert_eq!(parse_page(" 002 ", 3), Some(2));
    for value in ["0", "-1", "+2", "3.5", "4", "", "x", "999999999999"] {
        assert_eq!(parse_page(value, 3), None)
    }
}

// Only the preview pixels change. Keep PDF exports and the cached source raster in original colors.
struct DarkPage;
const fn ramp(paper: u16, ink: u16) -> [u8; 256] {
    let mut result = [0; 256];
    let mut i = 0;
    while i < 256 {
        result[i] = (ink - ((ink - paper) * i as u16 + 127) / 255) as u8;
        i += 1
    }
    result
}
fn recolor(pixels: &mut [u8]) {
    const R: [u8; 256] = ramp(44, 216);
    const G: [u8; 256] = ramp(37, 204);
    const B: [u8; 256] = ramp(37, 200);
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let (r, g, b) = (pixel[0], pixel[1], pixel[2]);
        // GPUI stores BGRA on the rendering side.
        pixel[0] = B[b as usize];
        pixel[1] = G[g as usize];
        pixel[2] = R[r as usize];
    }
}
impl Asset for DarkPage {
    type Source = PathBuf;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;
    fn load(path: PathBuf, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        Self::decode(path)
    }
}
impl DarkPage {
    async fn decode(path: PathBuf) -> Result<Arc<RenderImage>, ImageCacheError> {
        let mut pixels = image::open(path)
            .map_err(|e| ImageCacheError::Image(Arc::new(e)))?
            .into_rgba8();
        recolor(pixels.as_mut());
        Ok(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
    }
}
pub fn raster(path: PathBuf, dark: bool) -> Img {
    if dark {
        img(move |w: &mut Window, cx: &mut App| w.use_asset::<DarkPage>(&path, cx))
    } else {
        img(path)
    }
}

#[::core::prelude::v1::test]
fn dark_palette_preserves_alpha_and_channel_order() {
    let mut pixels = [0, 0, 0, 255, 255, 255, 255, 255, 0, 255, 255, 42];
    recolor(&mut pixels);
    assert_eq!(
        pixels,
        [200, 204, 216, 255, 37, 37, 44, 255, 37, 37, 216, 42]
    );
}
