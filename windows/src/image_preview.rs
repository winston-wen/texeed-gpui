//! Decode a bounded local file or public web image. SVG references never
//! cause a second file or network read.
use super::*;
mod chat;
pub(crate) use chat::{clicked, label, resolver};

#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub(crate) enum Location {
    Local(PathBuf),
    Project(PathBuf),
    Remote(url::Url),
}
use gpui_component::{
    WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    scroll::ScrollableElement,
    v_flex,
};
use std::{io::Read, sync::LazyLock};
const BYTE_LIMIT: u64 = 32 * 1024 * 1024;
#[derive(Clone)]
pub struct Picture {
    pub image: Arc<RenderImage>,
    pub width: f32,
    pub height: f32,
    pub zoomable: bool,
    svg: Option<Arc<usvg::Tree>>,
}
fn render(tree: &usvg::Tree, factor: f32) -> Option<Arc<RenderImage>> {
    let size = tree.size();
    let factor = factor
        .min(8192. / size.width().max(size.height()))
        .min((12_000_000. / (size.width() * size.height())).sqrt());
    let mut map = resvg::tiny_skia::Pixmap::new(
        (size.width() * factor).ceil() as u32,
        (size.height() * factor).ceil() as u32,
    )?;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(factor, factor),
        &mut map.as_mut(),
    );
    let mut buffer = image::RgbaImage::from_raw(map.width(), map.height(), map.take())?;
    for pixel in buffer.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        let alpha = pixel[3] as u16;
        if alpha != 0 && alpha != 255 {
            for c in &mut pixel[..3] {
                *c = ((*c as u16 * 255 + alpha / 2) / alpha) as u8
            }
        }
    }
    Some(Arc::new(RenderImage::new([image::Frame::new(buffer)])))
}
fn vector(bytes: &[u8], scale: f32) -> Option<Picture> {
    static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    });
    let opts = usvg::Options {
        fontdb: FONTS.clone(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_string: Box::new(|_, _| None),
            resolve_data: Box::new(|_, _, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(bytes, &opts).ok()?;
    Some(Picture {
        image: render(&tree, scale)?,
        width: tree.size().width(),
        height: tree.size().height(),
        zoomable: true,
        svg: Some(Arc::new(tree)),
    })
}
// GPUI assets stay cached until explicitly removed. Retain the current
// viewport and a bounded set of recently used images, including failed reads.
#[derive(Default)]
struct Cache {
    files: std::collections::HashMap<Location, (u64, Option<Arc<RenderImage>>)>,
    generation: u64,
    scheduled: bool,
}
impl Global for Cache {}
fn discard(cx: &mut App, path: &Location, image: Option<Arc<RenderImage>>) {
    cx.remove_asset::<Decoded>(path);
    if let Some(image) = image {
        cx.drop_image(image, None)
    }
}
pub fn invalidate(mut changed: impl FnMut(&Path) -> bool, cx: &mut App) -> bool {
    if !cx.has_global::<Cache>() {
        return false;
    }
    let stale = cx
        .global_mut::<Cache>()
        .files
        .extract_if(|key, _| match key {
            Location::Project(path) | Location::Local(path) => changed(path),
            Location::Remote(_) => false,
        })
        .collect::<Vec<_>>();
    let any = !stale.is_empty();
    for (path, (_, img)) in stale {
        discard(cx, &path, img)
    }
    any
}
pub fn load(path: PathBuf, w: &mut Window, cx: &mut App) -> Option<Option<Picture>> {
    lookup(Location::Local(path), w, cx)
}
fn lookup(path: Location, w: &mut Window, cx: &mut App) -> Option<Option<Picture>> {
    let value = w.use_asset::<Decoded>(&path, cx);
    let cache = cx.default_global::<Cache>();
    cache.files.insert(
        path,
        (
            cache.generation,
            value
                .as_ref()
                .and_then(|v| v.as_ref())
                .map(|p| p.image.clone()),
        ),
    );
    if !cache.scheduled {
        cache.scheduled = true;
        cx.defer(|cx| {
            let cache = cx.global_mut::<Cache>();
            cache.scheduled = false;
            let now = cache.generation;
            cache.generation += 1;
            let mut files = cache
                .files
                .iter()
                .map(|(k, (gen_id, image))| {
                    let bytes = image.as_ref().map_or(0, |i| {
                        i.as_bytes(0).map_or(0, |b| b.len()) * i.frame_count()
                    });
                    (k.clone(), *gen_id, bytes)
                })
                .collect::<Vec<_>>();
            files.sort_unstable_by_key(|(_, g, _)| std::cmp::Reverse(*g));
            let mut used = 0usize;
            for (n, (key, g, size)) in files.into_iter().enumerate() {
                used = used.saturating_add(size);
                if g < now
                    && (n >= 96 || used > 128 * 1024 * 1024)
                    && let Some((_, img)) = cx.global_mut::<Cache>().files.remove(&key)
                {
                    discard(cx, &key, img)
                }
            }
        })
    }
    value
}
fn read_file(file: &std::fs::File) -> Option<Vec<u8>> {
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > BYTE_LIMIT {
        return None;
    }
    let mut bytes = vec![];
    file.take(BYTE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= BYTE_LIMIT).then_some(bytes)
}
pub(crate) enum Decoded {}
impl Asset for Decoded {
    type Source = Location;
    type Output = Option<Picture>;
    fn load(source: Location, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            // TextView derives the DIP size directly from the raster. The
            // standalone preview renders the SVG tree again when zoomed.
            let scale = if matches!(source, Location::Local(_)) {
                2.
            } else {
                1.
            };
            let bytes = match source {
                Location::Local(path) => read_file(&std::fs::File::open(path).ok()?)?,
                Location::Project(path) => read_file(&safe_path::checked(&path, false).ok()?.file)?,
                Location::Remote(url) => chat::fetch(url)?,
            };
            let Ok(format) = image::guess_format(&bytes) else {
                return vector(&bytes, scale);
            };
            let format = ImageFormat::from_mime_type(format.to_mime_type())?;
            let zoomable = matches!(format, ImageFormat::Gif);
            let image = Image::from_bytes(format, bytes)
                .to_image_data(renderer)
                .ok()?;
            let size = image.size(0);
            Some(Picture {
                width: size.width.0 as f32,
                height: size.height.0 as f32,
                image,
                zoomable,
                svg: None,
            })
        }
    }
}
struct Viewer {
    focus: FocusHandle,
    picture: Picture,
    resolution: Option<(f32, Arc<RenderImage>)>,
    request: f32,
    scale: Option<f32>,
}
fn fit(p: &Picture, size: Size<Pixels>) -> f32 {
    1f32.min((f32::from(size.width) - 2.).max(1.) / p.width)
        .min((f32::from(size.height) - 2.).max(1.) / p.height)
}
fn area(w: &Window) -> Size<Pixels> {
    let size = w.viewport_size();
    gpui::size(
        (size.width - px(100.)).clamp(px(100.), px(946.)),
        (size.height - px(200.)).clamp(px(80.), px(560.)),
    )
}
impl Viewer {
    fn zoom(&mut self, action: &str, w: &mut Window, cx: &mut Context<Self>) {
        let scale = self.scale.unwrap_or_else(|| fit(&self.picture, area(w)));
        self.scale = match action {
            "适应" => None,
            "100%" => Some(1.),
            "关闭" => {
                w.close_dialog(cx);
                return;
            }
            _ => Some(
                (if action == "+" {
                    scale * 1.25
                } else {
                    scale / 1.25
                })
                .clamp(0.05, 8.),
            ),
        };
        cx.notify()
    }
}
impl Render for Viewer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = area(w);
        let scale = self.scale.unwrap_or_else(|| fit(&self.picture, viewport));
        let factor = scale * w.scale_factor();
        if self.request != factor {
            self.request = factor;
            if factor > 2.
                && let Some(tree) = self.picture.svg.clone()
            {
                cx.spawn(async move |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(80))
                        .await;
                    if this
                        .read_with(cx, |v, _| v.request != factor)
                        .unwrap_or(true)
                    {
                        return;
                    }
                    if let Some(image) = cx
                        .background_executor()
                        .spawn(async move { render(&tree, factor) })
                        .await
                    {
                        let _ = this.update(cx, |v, cx| {
                            if v.request == factor {
                                if let Some((_, old)) = v.resolution.replace((factor, image)) {
                                    cx.drop_image(old, None)
                                }
                                cx.notify()
                            }
                        });
                    }
                })
                .detach()
            }
        }
        let image = self
            .resolution
            .as_ref()
            .filter(|(f, _)| *f == factor)
            .map(|(_, i)| i)
            .unwrap_or(&self.picture.image);
        let mut row = h_flex().justify_center().gap_1().flex_wrap();
        for action in ["−", "+", "适应", "100%", "关闭"] {
            if action == "+" {
                row = row.child(
                    div()
                        .w(px(64.))
                        .text_center()
                        .child(format!("{:.0}%", scale * 100.)),
                )
            }
            row = row.child(
                Button::new(action)
                    .ghost()
                    .label(action)
                    .on_click(cx.listener(move |this, _, w, cx| this.zoom(action, w, cx))),
            )
        }
        let width = px(self.picture.width * scale);
        let height = px(self.picture.height * scale);
        v_flex()
            .w_full()
            .gap_3()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                let key = match e.keystroke.key.as_str() {
                    "=" | "+" | "add" => "+",
                    "-" | "subtract" => "−",
                    "escape" => "关闭",
                    _ => return,
                };
                this.zoom(key, w, cx);
                cx.stop_propagation()
            }))
            .child(row)
            .child(
                div().w(viewport.width).h(viewport.height).child(
                    div()
                        .id("picture-scroll")
                        .size_full()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(width.max(viewport.width))
                                .h(height.max(viewport.height))
                                .child(img(image.clone()).id("zoomed").w(width).h(height)),
                        )
                        .overflow_scrollbar(),
                ),
            )
    }
}
pub fn open(picture: Picture, title: String, w: &mut Window, cx: &mut App) {
    let title = if title.trim().is_empty() {
        "图片预览".to_owned()
    } else {
        title
    };
    let focus = cx.focus_handle();
    let viewer = cx.new(|cx: &mut Context<Viewer>| {
        cx.on_release(|v, cx| {
            if let Some((_, image)) = v.resolution.take() {
                cx.drop_image(image, None)
            }
            if !cx.has_global::<Cache>()
                || !cx.global::<Cache>().files.values().any(|(_, p)| {
                    p.as_ref()
                        .is_some_and(|img| Arc::ptr_eq(img, &v.picture.image))
                })
            {
                cx.drop_image(v.picture.image.clone(), None);
            }
        })
        .detach();
        Viewer {
            focus: focus.clone(),
            picture,
            request: 0.,
            resolution: None,
            scale: None,
        }
    });
    w.open_dialog(cx, move |d, w, _| {
        d.title(title.clone())
            .width(area(w).width + px(54.))
            .margin_top(px(18.))
            .overlay_closable(false)
            .child(viewer.clone())
    });
    w.on_next_frame(move |w, cx| focus.focus(w, cx))
}
