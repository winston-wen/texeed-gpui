//! One clipped title per visible row. The chevron, caret, and TODO marker
//! are outside the moving strip. No document commands run in this view.
use super::*;
use crate::latex::title::Style;
use latex_rust::{MathFont, SvgOptions, latex_to_svg};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};
struct Formula {
    svg: String,
    key: SharedString,
    size: Size<Pixels>,
}
type Cache = HashMap<String, Option<Rc<Formula>>>;
thread_local! {
    static FONT:Option<MathFont>=MathFont::stix_two_math().ok();
    static CACHE:RefCell<Cache>=RefCell::default();
}
fn draw(source: &str) -> Option<Formula> {
    if source.encode_utf16().count() > 4096 {
        return None;
    }
    let mut level = 0;
    for c in source.chars() {
        if c == '{' {
            level += 1;
            if level > 32 {
                return None;
            }
        }
        if c == '}' {
            level -= 1;
        }
    }
    let svg = FONT.with(|font| latex_to_svg(source, font.as_ref()?, &SvgOptions::new()).ok())?;
    let view = usvg::Tree::from_str(&svg, &Default::default()).ok()?.size();
    // The renderer uses 12pt (16 CSS px) per em.
    let scale = (13f32 / 16.).min(24. / view.height());
    let size = size(px(view.width() * scale), px(view.height() * scale));
    if size.width > px(1500.) || size.width < px(0.5) {
        return None;
    }
    Some(Formula {
        key: format!("heading-{:x?}", &Sha256::digest(svg.as_bytes())[..16]).into(),
        svg,
        size,
    })
}
fn formula(source: &str) -> Option<Rc<Formula>> {
    CACHE.with_borrow_mut(|cache| {
        if let Some(hit) = cache.get(source) {
            return hit.clone();
        }
        let value = draw(source).map(Rc::new);
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(source.into(), value.clone());
        value
    })
}

enum Item {
    Text(Box<ShapedLine>),
    Math(Rc<Formula>),
}
impl Item {
    fn new(text: &str, style: Style, w: &Window) -> Self {
        if style.math
            && let Some(image) = formula(text)
        {
            return Self::Math(image);
        }
        let mut run = w.text_style().to_run(text.len());
        if style.bold {
            run.font.weight = FontWeight::BOLD;
        }
        if style.italic {
            run.font.style = FontStyle::Italic;
        }
        if style.mono {
            run.font.family = "Consolas".into();
        }
        if style.math {
            run.font.family = "Cambria Math".into();
        }
        if style.underline {
            run.underline = Some(UnderlineStyle {
                thickness: px(1.),
                color: None,
                wavy: false,
            });
        }
        Self::Text(Box::new(w.text_system().shape_line(
            text.to_owned().into(),
            px(13.),
            &[run],
            None,
        )))
    }
    fn width(&self) -> Pixels {
        match self {
            Self::Text(t) => t.width,
            Self::Math(m) => m.size.width + px(4.),
        }
    }
    fn paint(&self, x: Pixels, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        match self {
            Self::Text(t) => {
                let _ = t.paint(
                    point(x, b.top()),
                    b.size.height,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
            }
            Self::Math(m) => {
                let rect =
                    Bounds::new(point(x + px(2.), b.center().y - m.size.height / 2.), m.size);
                let _ = w.paint_svg(
                    rect,
                    m.key.clone(),
                    Some(m.svg.as_bytes()),
                    TransformationMatrix::default(),
                    w.text_style().color,
                    cx,
                );
            }
        }
    }
}
const DELAY: Duration = Duration::from_millis(400);
#[derive(Clone, Copy)]
pub(super) struct Hold {
    start: Instant,
    button: MouseButton,
    i: usize,
}
impl Hold {
    fn offset(self, overflow: f32) -> Option<Pixels> {
        let elapsed = self.start.elapsed().checked_sub(DELAY)?.as_secs_f32();
        if overflow <= 0.5 {
            return None;
        }
        let leg = overflow / 45. + 0.6;
        let t = elapsed % (leg * 2.);
        Some(px(if t < leg {
            (t * 45.).min(overflow)
        } else {
            (overflow - (t - leg) * 45.).max(0.)
        }))
    }
}
impl Index {
    pub(crate) fn stop_title(&mut self) {
        if let Some(hold) = self.hold.take()
            && hold.button == MouseButton::Left
        {
            self.suppress = Some(hold.i);
        }
    }
    pub(crate) fn release_title(&mut self, button: MouseButton) -> bool {
        if let Some(hold) = self.hold
            && hold.button == button
        {
            self.hold = None;
            if button == MouseButton::Left && hold.start.elapsed() >= DELAY {
                self.suppress = Some(hold.i);
            }
            return true;
        }
        false
    }
    pub(super) fn held(&self, i: usize) -> bool {
        self.hold.is_some_and(|h| h.i == i)
    }
    pub(super) fn begin(
        &mut self,
        i: usize,
        button: MouseButton,
        clipped: bool,
        cx: &mut Context<Workspace>,
    ) {
        self.suppress = None;
        self.hold = None;
        if !clipped {
            return;
        }
        let start = Instant::now();
        self.hold = Some(Hold { start, button, i });
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(DELAY).await;
            let _ = this.update(cx, |ws, cx| {
                if ws.project.index.hold.is_some_and(|h| h.start == start) {
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn title(
        &self,
        i: usize,
        clipped: Rc<Cell<bool>>,
        line: Hsla,
    ) -> impl IntoElement + use<> {
        let row = &self.tree.rows[i];
        let rich = row.rich.clone();
        let value = row.title.clone();
        let branch = self.tree.branch(i);
        let hold = self.hold.filter(|h| h.i == i);
        canvas(
            |_, _, _| (),
            move |b, _, w, cx| {
                // A ShapedLine includes inline space for its runs. Keep plain headings
                // and the optional ellipsis on the stack, even during pointer tracking.
                let shape = |s: &str| {
                    w.text_system().shape_line(
                        s.to_owned().into(),
                        px(13.),
                        &[w.text_style().to_run(s.len())],
                        None,
                    )
                };
                let plain = rich.is_none().then(|| shape(&value));
                let items: Vec<_> = rich
                    .iter()
                    .flat_map(|runs| runs.iter())
                    .map(|s| Item::new(&s.value, s.style, w))
                    .collect();
                let width = plain.as_ref().map_or_else(
                    || items.iter().map(Item::width).sum::<Pixels>(),
                    |t| t.width,
                );
                let overflow = f32::from(width - b.size.width);
                clipped.set(overflow > 0.5);
                let offset = hold.and_then(|h| h.offset(overflow));
                let mut mask = b;
                if clipped.get() && offset.is_none() {
                    let dots = shape("…");
                    mask.size.width = (mask.size.width - dots.width).max(px(0.));
                    let _ = dots.paint(
                        point(mask.right(), b.top()),
                        b.size.height,
                        TextAlign::Left,
                        None,
                        w,
                        cx,
                    );
                }
                if offset.is_some() {
                    w.request_animation_frame();
                }
                let leader = branch && !clipped.get();
                w.with_content_mask(Some(ContentMask { bounds: mask }), |w| {
                    let mut x = b.left() - offset.unwrap_or_default();
                    if let Some(t) = plain {
                        let _ = t.paint(
                            point(x, b.top()),
                            b.size.height,
                            TextAlign::Left,
                            None,
                            w,
                            cx,
                        );
                        x += t.width;
                    }
                    for item in items {
                        if x >= mask.right() {
                            break;
                        }
                        if x + item.width() > mask.left() {
                            item.paint(x, b, w, cx);
                        }
                        x += item.width();
                    }
                    if leader {
                        x += px(6.);
                        while x < mask.right() - px(1.) {
                            w.paint_quad(fill(
                                Bounds::new(point(x, b.center().y), size(px(1.), px(1.))),
                                line,
                            ));
                            x += px(4.);
                        }
                    }
                });
            },
        )
        .flex_1()
        .min_w_0()
        .h_full()
    }
}

#[::core::prelude::v1::test]
fn outline_math_including_matrices_is_bounded_and_cached() {
    for src in [
        r"\sum_{k=0}^{114}\frac{(-1)^{2k+1}}{(2k+1)!}",
        r"\frac{\frac{a}{b}}{\frac{c}{\frac{d}{e}}}",
        r"\begin{pmatrix}a&b\\c&d\end{pmatrix}",
        r"\sqrt{x^2+1}",
        r"x_i^2",
        r"\frac{1}{2}",
    ] {
        let image = formula(src).unwrap_or_else(|| panic!("{src}"));
        assert!(image.size.height <= px(24.001));
        assert!(Rc::ptr_eq(&image, &formula(src).unwrap()));
    }
    assert!(formula(r"\unknownCommand{x}").is_none());
    assert!(formula(&"x".repeat(4097)).is_none());
}
