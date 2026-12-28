//! Paper dimensions are PDF points. Zoom and the saved anchor do not depend
//! on the raster resolution, screen scaling or current split orientation.
use super::*;
use serde::{Deserialize, Serialize};
use typeset::Page;

const SIDE: f32 = 21.;
const SPACE: f32 = 9.;
const DIPS_PER_POINT: f32 = 96. / 72.;

#[derive(Clone, Copy, Serialize, Deserialize, Debug)]
pub struct Anchor {
    pub page: usize,
    pub sheet: [f32; 2],
    view: [f32; 2],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    points: bool,
}
impl Anchor {
    pub(crate) fn from_points(page: usize, sheet: [f32; 2]) -> Self {
        Self {
            page,
            sheet,
            view: [0.5, 0.5],
            points: true,
        }
    }
    fn normalized(self, page: &Page) -> [f32; 2] {
        if self.points {
            let full = &page.geometry.full;
            [self.sheet[0] / full.width, self.sheet[1] / full.height]
        } else {
            self.sheet
        }
    }
}
#[derive(Clone, Copy, Default)]
pub struct Zoom {
    pub manual: Option<f32>,
    pub pending: Option<Anchor>,
    padding: [f32; 4],
    pub last: Size<Pixels>,
}

pub struct Plan {
    pub scale: f32,
    pub width: f32,
    widest: f32,
    pad: [f32; 4],
}
impl Plan {
    fn sheet(&self, page: &Page) -> Size<f32> {
        size(
            page.points.width * self.scale,
            page.points.height * self.scale,
        )
    }
    fn left(&self, page: &Page) -> f32 {
        self.pad[0] + (self.widest - self.sheet(page).width) / 2.
    }
    fn top(&self, n: usize) -> f32 {
        SPACE + if n == 0 { self.pad[1] } else { 0. }
    }
    fn bottom(&self, last: bool) -> f32 {
        SPACE + if last { self.pad[3] } else { 0. }
    }
    pub fn paper(&self, n: usize, pages: &[Page], content: Div) -> Div {
        let s = self.sheet(&pages[n]);
        div()
            .w(px(self.width))
            .pl(px(self.left(&pages[n])))
            .pt(px(self.top(n)))
            .pb(px(self.bottom(n + 1 == pages.len())))
            .child(content.w(px(s.width)).h(px(s.height)))
    }
}

impl pages::Navigation {
    pub fn allow_center(&mut self, offset: Pixels) -> Pixels {
        if offset > px(0.) {
            self.zoom.padding[1] += f32::from(offset);
            return px(0.);
        }
        let overshoot = -offset - self.scroll.max_offset().y;
        if overshoot > px(0.) {
            self.zoom.padding[3] += f32::from(overshoot)
        }
        offset
    }
    pub fn plan(&self, pages: &[Page], limit: f32) -> Plan {
        let width = f32::from(self.scroll.bounds().size.width);
        let column = f32::from(self.retained_width.unwrap_or(px(width)));
        let max = pages.iter().map(|p| p.points.width).fold(1., f32::max);
        let scale = self
            .zoom
            .manual
            .map_or_else(
                || (column - 2. * SIDE).max(1.).min(limit * 96. / 2.54) / max,
                |z| z * DIPS_PER_POINT,
            )
            .min(
                pages.first().map_or(3., |p| {
                    if p.style == typeset::Display::Full {
                        3.
                    } else {
                        8.
                    }
                }) * DIPS_PER_POINT,
            );
        let widest = max * scale;
        let mut pad = self.zoom.padding;
        let side = SIDE.max((width - widest) * 0.5);
        pad[0] += side;
        pad[2] += side;
        Plan {
            scale,
            width: widest + pad[0] + pad[2],
            widest,
            pad,
        }
    }

    // Item bounds come from the last completed layout and include padding.
    pub fn paper_bounds(&self, n: usize, pages: &[Page]) -> Option<Bounds<Pixels>> {
        let slot = self.scroll.bounds_for_item(n)?;
        let pad = self.zoom.padding;
        let top = SPACE + if n == 0 { pad[1] } else { 0. };
        let bottom = SPACE + if n + 1 == pages.len() { pad[3] } else { 0. };
        let height = slot.size.height - px(top + bottom);
        let width = height * pages.get(n)?.ratio;
        if height <= px(0.) || width <= px(0.) {
            return None;
        }
        let x = (slot.size.width - width + px(pad[0] - pad[2])) * 0.5;
        Some(Bounds::new(
            slot.origin + point(x, px(top)),
            size(width, height),
        ))
    }

    pub fn anchor(&self, pages: &[Page], screen: Point<Pixels>) -> Option<Anchor> {
        let viewport = self.scroll.bounds();
        if viewport.size.width <= px(0.) || viewport.size.height <= px(0.) {
            return None;
        }
        let target = screen - self.scroll.offset();
        let mut best = f32::INFINITY;
        let mut result = None;
        for n in self.scroll.top_item().saturating_sub(1)..pages.len() {
            let Some(b) = self.paper_bounds(n, pages) else {
                continue;
            };
            let near = point(
                target.x.clamp(b.left(), b.right()),
                target.y.clamp(b.top(), b.bottom()),
            );
            let d = f32::from(near.x - target.x).powi(2) + f32::from(near.y - target.y).powi(2);
            if d < best {
                let visible = near + self.scroll.offset() - viewport.origin;
                best = d;
                result = Some(Anchor {
                    page: n,
                    points: false,
                    sheet: pages[n].source([
                        (near.x - b.left()) / b.size.width,
                        (near.y - b.top()) / b.size.height,
                    ]),
                    view: [
                        visible.x / viewport.size.width,
                        visible.y / viewport.size.height,
                    ],
                });
            }
            if b.bottom() >= target.y {
                break;
            }
        }
        result
    }
    pub fn remember(&self, pages: &[Page]) -> Option<Anchor> {
        // The top of a short cropped document may be its only legal scroll
        // position. A center anchor there lands on the bottom of the last
        // band and can create artificial padding on the next layout.
        self.zoom.pending.or_else(|| {
            if self.scroll.offset() == Point::default() && self.zoom.padding == [0.; 4] {
                return None;
            }
            self.anchor(pages, self.scroll.bounds().center())
        })
    }
    // Taffy rounds each page edge at display scale. For an existing layout,
    // summing nominal heights accumulates an error even between identical runs.
    pub fn restore_after_layout(&mut self, pages: &[Page], limit: f32, anchor: Anchor) {
        if let Some(page) = pages.get(anchor.page)
            && let Some(rect) = self.paper_bounds(anchor.page, pages)
            && (self.plan(pages, limit).sheet(page).height - f32::from(rect.size.height)).abs()
                <= 1.0
        {
            let view = self.scroll.bounds();
            let sheet = page.visible(anchor.normalized(page));
            let delta = view.origin
                + point(
                    view.size.width * anchor.view[0],
                    view.size.height * anchor.view[1],
                )
                - rect.origin
                - point(rect.size.width * sheet[0], rect.size.height * sheet[1]);
            let max = self.scroll.max_offset();
            if delta.y <= px(0.01)
                && delta.y >= -max.y - px(0.01)
                && (self.zoom.manual.is_none()
                    || delta.x <= px(0.01) && delta.x >= -max.x - px(0.01))
            {
                let x = if self.zoom.manual.is_some() {
                    delta.x.clamp(-max.x, px(0.))
                } else {
                    px(0.)
                };
                self.scroll
                    .set_offset(point(x, delta.y.clamp(-max.y, px(0.))));
                return;
            }
        }
        self.restore(pages, limit, Some(anchor))
    }
    pub fn restore(&mut self, pages: &[Page], limit: f32, point: Option<Anchor>) {
        self.zoom.padding = [0.; 4];
        let Some(anchor) = point else { return };
        let view = self.scroll.bounds().size;
        if view.width <= px(65.) || view.height <= px(0.) || pages.is_empty() {
            self.zoom.pending = Some(anchor);
            return;
        }
        self.zoom.pending = None;
        let n = anchor.page.min(pages.len() - 1);
        let plan = self.plan(pages, limit);
        let sheet = pages[n].visible(anchor.normalized(&pages[n]));
        let x = if self.zoom.manual.is_some() {
            plan.left(&pages[n]) + plan.sheet(&pages[n]).width * sheet[0].clamp(0., 1.)
                - f32::from(view.width) * anchor.view[0].clamp(0., 1.)
        } else {
            0.
        };
        let mut height = 0.;
        let mut y = 0.;
        for (i, p) in pages.iter().enumerate() {
            if i == n {
                y = height + SPACE + plan.sheet(p).height * sheet[1].clamp(0., 1.)
                    - f32::from(view.height) * anchor.view[1].clamp(0., 1.);
            }
            height += plan.sheet(p).height + SPACE * 2.;
        }
        // A page narrower than the viewport needs extra space on one side
        // to keep the same letter under the pointer when zooming out.
        let (left, right, sx) = padding(x, plan.width, f32::from(view.width));
        let (top, bottom, sy) = padding(y, height, f32::from(view.height));
        self.zoom.padding = [left, top, right, bottom];
        self.scroll.set_offset(gpui::point(px(-sx), px(-sy)));
    }
}
fn padding(shift: f32, extent: f32, viewport: f32) -> (f32, f32, f32) {
    (
        (-shift).max(0.),
        (shift + viewport - extent).max(0.),
        shift.max(0.),
    )
}

impl Workspace {
    pub fn set_zoom(
        &mut self,
        i: usize,
        value: Option<f32>,
        pointer: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(t) = self.tabs.get_mut(i) else {
            return;
        };
        let limit = self.settings.auto_width_maximum_cm;
        let pos = pointer.unwrap_or_else(|| t.pages.scroll.bounds().center());
        let anchor = if let Some(pdf) = &mut t.pdf {
            let anchor = t.pages.anchor(&pdf.pages, pos).or(t.pages.zoom.pending);
            let style = typeset::Display::from_settings(&self.settings);
            if pdf.pages.first().is_some_and(|p| p.style != style) {
                pdf.set_style(style)
            }
            anchor
        } else {
            t.pages.zoom.pending
        };
        let pages = t.pdf.as_ref().map_or(&[][..], |p| p.pages.as_slice());
        t.pages.retained_width = None;
        t.pages.zoom.manual =
            value.map(|z| z.clamp(0.2, if self.settings.auto_crop_pdf { 8. } else { 3. }));
        t.pages.restore(pages, limit, anchor);
        let id = t.editor.entity_id();
        let weak = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = weak.update(cx, |this, cx| {
                if let Some(t) = this.tabs.get_mut(i)
                    && t.editor.entity_id() == id
                {
                    t.pages.refresh(w, cx)
                }
            });
        });
        self.navigation = None;
        cx.notify()
    }
    pub fn wheel(
        &mut self,
        i: usize,
        event: &ScrollEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !event.modifiers.control {
            return false;
        }
        let Some(t) = self.tabs.get(i) else {
            return false;
        };
        let Some(pdf) = t.pdf.as_ref() else {
            return false;
        };
        let delta = event.delta.pixel_delta(px(16.)).y;
        if delta == px(0.) {
            return false;
        }
        let z = t
            .pages
            .plan(&pdf.pages, self.settings.auto_width_maximum_cm)
            .scale
            / DIPS_PER_POINT;
        let z = if delta > px(0.) { z * 1.1 } else { z / 1.1 };
        self.follow.cancel();
        self.set_zoom(i, Some(z), Some(event.position), w, cx);
        w.prevent_default();
        cx.stop_propagation();
        true
    }
}
#[::core::prelude::v1::test]
fn padding_only_extends_the_edge_that_would_clip_the_anchor() {
    assert_eq!(padding(-8., 900., 800.), (8., 0., 0.));
    assert_eq!(padding(109., 900., 800.), (0., 9., 109.));
    assert_eq!(padding(72., 900., 800.), (0., 0., 72.));
}
