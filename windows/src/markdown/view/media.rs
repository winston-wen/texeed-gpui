use super::*;
use crate::image_preview::{self, Picture};
pub(in crate::markdown) struct PictureHit {
    pub(super) start: usize,
    pub(super) bounds: Bounds<Pixels>,
    pub(super) cell: bool,
}
pub(super) type Loaded = Option<Option<Picture>>;
impl Surface {
    pub(super) fn render_with_images(
        &self,
        index: usize,
        w: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let block = &self.doc.blocks[index];
        if self.doc.pictures.is_empty() || matches!(block, Block::Code(_) | Block::Equation { .. })
        {
            return self.render_block(index, cx);
        }
        let start = self.doc.lines[block.start()].start;
        let end = self.doc.lines[block.end() - 1].end;
        let first = self.doc.pictures.partition_point(|p| p.range.start < start);
        if self
            .doc
            .pictures
            .get(first)
            .is_none_or(|p| p.range.end > end)
        {
            return self.render_block(index, cx);
        }
        let mut row = self.clone();
        for (j, p) in self
            .doc
            .pictures
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, p)| p.range.end <= end)
        {
            let image = self
                .path
                .parent()
                .and_then(|dir| picture::resolve(dir, &p.url))
                .map_or(Some(None), |path| image_preview::load(path, w, cx));
            row.images.push((j, image))
        }
        row.render_block(index, cx)
    }
    fn picture(&self, j: usize, image: &Picture, cell: bool) -> impl IntoElement + use<> {
        let owner = self.owner.clone();
        let i = self.tab;
        let epoch = self.epoch.clone();
        let pic = &self.doc.pictures[j];
        let start = pic.range.start;
        let geo = self.geometry.clone();
        let loaded = image.clone();
        let mut frame = div()
            .id(("md-image", start))
            .relative()
            .cursor_pointer()
            .flex_shrink_0()
            .on_mouse_down(MouseButton::Left, |e, w, cx| {
                if !e.modifiers.shift {
                    w.prevent_default();
                    cx.stop_propagation()
                }
            })
            .on_click(move |e, w, cx| {
                if e.modifiers().shift {
                    return;
                }
                let _ = owner.update(cx, |this, cx| {
                    let Some(t) = this.tabs.get_mut(i) else {
                        return;
                    };
                    let Some(page) = t
                        .markdown
                        .as_mut()
                        .filter(|p| p.instant && Arc::ptr_eq(&epoch, &p.epoch))
                    else {
                        return;
                    };
                    let pic = &page.doc.pictures[j];
                    if e.modifiers() == Modifiers::control() && loaded.zoomable {
                        image_preview::open(loaded.clone(), pic.alt.clone(), w, cx);
                    } else {
                        t.sequence.stop(&t.editor, cx);
                        let label = pic.label.clone();
                        page.drag = None;
                        page.focused = true;
                        page.cell = cell.then_some(label.start);
                        page.select(&t.editor, label.end, label.start, w, cx);
                        page.reveal(label.start);
                        this.markdown_caret(i, w, cx);
                        cx.notify()
                    }
                });
                cx.stop_propagation()
            });
        {
            let factor = (self.width.max(80.) / image.width).min(1.);
            frame = frame
                .w(px(image.width * factor))
                .h(px(image.height * factor))
                .child(img(image.image.clone()).id(("media", j)).size_full())
        }
        frame.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    geo.pictures.borrow_mut().push(PictureHit {
                        start,
                        bounds,
                        cell,
                    })
                },
            )
            .absolute()
            .inset_0(),
        )
    }
    pub(super) fn with_images(
        &self,
        range: Range<usize>,
        size: f32,
        height: f32,
        cell: bool,
    ) -> Option<Div> {
        let text = |r: Range<usize>| {
            self.mixed(r.clone(), size, height, cell)
                .unwrap_or_else(|| self.plain(r, size, height, cell, false))
        };
        let mut out = h_flex().flex_wrap().w_full().min_w_0().items_center();
        let mut at = range.start;
        for (j, loaded) in &self.images {
            let p = &self.doc.pictures[*j];
            if p.range.start < at || p.range.end > range.end {
                continue;
            }
            if p.range.start > at {
                out = out.child(text(at..p.range.start))
            }
            let active = self.focused && self.cursor > p.range.start && self.cursor < p.range.end;
            let standalone = p.range == range;
            // A quote embedded in a list aligns the image with its text column.
            if standalone
                && matches!(loaded, Some(Some(_)))
                && self.doc.listed(self.doc.line_at(range.start)).is_none()
                && self.doc.list_level(self.doc.line_at(range.start)) == 0
            {
                out = out.justify_center()
            }
            if active || matches!(loaded, Some(None)) {
                out = out.child(
                    div()
                        .when(standalone && matches!(loaded, Some(Some(_))), |d| {
                            d.w_full()
                        })
                        .child(self.plain(p.range.clone(), size, height, cell, true)),
                )
            }
            if let Some(Some(image)) = loaded {
                out = out.child(self.picture(*j, image, cell))
            } else {
                out = out.child(
                    div()
                        .text_size(px(12.))
                        .text_color(self.p.muted)
                        .px_2()
                        .child(if loaded.is_none() {
                            "正在读取"
                        } else {
                            "无法读取"
                        }),
                )
            }
            at = p.range.end
        }
        if at == range.start {
            return None;
        }
        if at < range.end {
            out = out.child(text(at..range.end))
        }
        Some(out)
    }
}
