use super::*;
use gpui_component::Sizable;
use input::{Input, InputEvent, InputState};

pub struct Navigation {
    pub scroll: ScrollHandle,
    pub thumb_moved: std::rc::Rc<std::cell::Cell<bool>>,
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
// Programmatic page jumps and layout restoration use the raw handle.
// Only direct track or thumb actions take ownership of source following.
#[derive(Clone)]
struct PaperTrack {
    scroll: ScrollHandle,
    moved: std::rc::Rc<std::cell::Cell<bool>>,
}

impl gpui_component::scroll::ScrollbarHandle for PaperTrack {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }
    fn offset(&self) -> Point<Pixels> {
        self.scroll.offset()
    }
    fn content_size(&self) -> Size<Pixels> {
        self.scroll.content_size()
    }
    fn set_offset(&self, offset: Point<Pixels>) {
        if offset != self.scroll.offset() {
            self.scroll.set_offset(offset);
            self.moved.set(true);
        }
    }
}

impl Navigation {
    pub fn scrollbar(&self, i: usize) -> gpui_component::scroll::Scrollbar {
        gpui_component::scroll::Scrollbar::new(&PaperTrack {
            scroll: self.scroll.clone(),
            moved: self.thumb_moved.clone(),
        })
        .id(("preview-scrollbar", i))
    }

    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let field = cx.new(|cx| InputState::new(w, cx));
        let events = cx.subscribe_in(&field, w, |this, field, event: &InputEvent, w, cx| {
            let Some((i, tab)) = this
                .tabs
                .iter_mut()
                .enumerate()
                .find(|(_, t)| t.pages.field == *field)
            else {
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
                    let previous = pages.current;
                    pages.commit(w, cx);
                    if previous != pages.current {
                        this.paper_scroll(i, w, cx)
                    }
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
            thumb_moved: Default::default(),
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
        self.set_visible(i + 1, w, cx)
    }
    pub fn set_visible(&mut self, page: usize, w: &mut Window, cx: &mut Context<Workspace>) {
        if self.current != page {
            self.current = page;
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
                const HINT: &str = "已反色，按 Ctrl+I 还原";
                d.child(
                    div()
                        .id(("pdf-inverted", id))
                        .ml(px(6.))
                        .min_w_0()
                        .truncate()
                        .child(HINT)
                        .tooltip(|w, cx| gpui_component::tooltip::Tooltip::new(HINT).build(w, cx)),
                )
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
// Cache only visible tiles and their recent neighbours. A key never retains
// PDF bytes. The renderer upgrades the weak document when its job starts.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct TileKey {
    generation: u64,
    page: usize,
    style: typeset::Display,
    dark: bool,
    region: pdfium::Tile,
}
#[derive(Clone)]
struct Request {
    key: TileKey,
    doc: std::sync::Weak<pdfium::Document>,
    geometry: Arc<pdfium::Geometry>,
}
impl std::hash::Hash for Request {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key.hash(state)
    }
}
#[derive(Default)]
struct Tiles {
    entries: std::collections::VecDeque<Request>,
    pixels: usize,
}
impl Global for Tiles {}
struct Loader;
impl Asset for Loader {
    type Source = Request;
    type Output = Option<Arc<RenderImage>>;
    fn load(request: Request, _: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        Self::decode(request)
    }
}
impl Loader {
    async fn decode(request: Request) -> Option<Arc<RenderImage>> {
        let doc = request.doc.upgrade()?;
        let key = request.key;
        let crop = match key.style {
            typeset::Display::Full => &request.geometry.full,
            typeset::Display::Edge => &request.geometry.edge,
            typeset::Display::Compressed => &request.geometry.compressed,
        };
        let mut data = doc.render(key.page, crop, key.region).ok()?;
        if key.dark {
            for pixel in data.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2)
            }
            recolor(&mut data);
        }
        let [w, h] = key.region.size;
        let pixels = image::RgbaImage::from_raw(w as u32, h as u32, data)?;
        Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
    }
}
impl Request {
    fn area(&self) -> usize {
        self.key.region.size.iter().product()
    }
    fn image(self, w: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
        let cache = cx.default_global::<Tiles>();
        if let Some(n) = cache.entries.iter().position(|r| r.key == self.key) {
            cache.entries.remove(n);
        } else {
            cache.pixels += self.area()
        }
        cache.entries.push_back(self.clone());
        let mut remove = vec![];
        while (cache.pixels > 24_000_000 || cache.entries.len() > 192) && cache.entries.len() > 1 {
            let old = cache.entries.pop_front().unwrap();
            cache.pixels -= old.area();
            remove.push(old)
        }
        for old in remove {
            if let Some(Some(image)) = cx.fetch_asset::<Loader>(&old) {
                cx.drop_image(image, Some(w))
            }
            cx.remove_asset::<Loader>(&old);
        }
        w.use_asset::<Loader>(&self, cx).flatten()
    }
}
pub fn raster(page: &typeset::Page, dark: bool) -> impl IntoElement {
    let doc = Arc::downgrade(&page.doc);
    let geometry = page.geometry.clone();
    let generation = page.generation;
    let index = page.index;
    let style = page.style;
    canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            let visible = w.content_mask().bounds.intersect(&bounds);
            if visible.size.width <= px(0.) || visible.size.height <= px(0.) {
                return;
            }
            let scale = w.scale_factor();
            let extent = [bounds.size.width, bounds.size.height]
                .map(|p| (f32::from(p) * scale).round().max(1.) as usize);
            const STEP: usize = 1024;
            let indices = |lo: Pixels, hi: Pixels, origin: Pixels, limit: usize| {
                let a = (f32::from(lo - origin) * scale) as usize / STEP * STEP;
                let b = ((f32::from(hi - origin) * scale).ceil() as usize).min(limit);
                (a..b).step_by(STEP)
            };
            let paper = if dark { 0x2c2525 } else { 0xffffff };
            w.paint_quad(fill(bounds, rgb(paper)));
            for y in indices(visible.top(), visible.bottom(), bounds.top(), extent[1]) {
                for x in indices(visible.left(), visible.right(), bounds.left(), extent[0]) {
                    let [tw, th] = [(extent[0] - x).min(STEP), (extent[1] - y).min(STEP)];
                    let region = pdfium::Tile {
                        extent,
                        origin: [x, y],
                        size: [tw, th],
                    };
                    let key = TileKey {
                        generation,
                        page: index,
                        style,
                        dark,
                        region,
                    };
                    let request = Request {
                        key,
                        doc: doc.clone(),
                        geometry: geometry.clone(),
                    };
                    let Some(data) = request.image(w, cx) else {
                        continue;
                    };
                    let area = Bounds::new(
                        bounds.origin + point(px(x as f32 / scale), px(y as f32 / scale)),
                        size(px(tw as f32 / scale), px(th as f32 / scale)),
                    );
                    let _ = w.paint_image(area, area, Corners::default(), data, 0, false);
                }
            }
        },
    )
    .size_full()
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

impl Tab {
    pub(super) fn visible_pdf_page(&self) -> Option<usize> {
        let pdf = self.pdf.as_ref()?;
        self.pages
            .anchor(&pdf.pages, self.pages.scroll.bounds().center())
            .map(|a| a.page + 1)
    }
}

impl Workspace {
    // A page input may have focus in a different pane from the compile target.
    pub(crate) fn focused_pdf(&self, w: &Window, cx: &App) -> Option<usize> {
        self.tabs.iter().enumerate().find_map(|(i, t)| {
            (t.pdf.as_ref().is_some_and(|pdf| !pdf.pages.is_empty())
                && t.pages.focused(w, cx)
                && self.shown(Key::Preview(i)))
            .then_some(i)
        })
    }
    pub(crate) fn preview_colors(&mut self, inverted: bool) {
        if self.settings.invert_pdf_colors != inverted {
            self.settings.invert_pdf_colors = inverted;
            for t in &mut self.tabs {
                t.pages.temporary_inversion = false;
            }
        }
    }
}
