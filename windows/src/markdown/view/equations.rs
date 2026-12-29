use super::*;
use crate::math;
use std::time::Duration;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
pub(in crate::markdown) struct MathHit {
    pub(super) bounds: Bounds<Pixels>,
    pub(super) range: Range<usize>,
    pub(super) cell: bool,
    index: usize,
}
impl Page {
    pub(super) fn math_hit(&self, p: Point<Pixels>) -> Option<MathHit> {
        self.geometry
            .formulas
            .borrow()
            .iter()
            .find(|hit| hit.bounds.contains(&p))
            .cloned()
    }
    pub(super) fn edit_math(
        &mut self,
        hit: MathHit,
        jump: bool,
        editor: &Entity<EditorState>,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(f) = self.doc.formulas.get(hit.index) else {
            return false;
        };
        self.drag = None;
        self.focused = true;
        if jump && let Some(pos) = f.reference {
            editor.read(cx).focus_handle(cx).focus(w, cx);
            self.reveal(pos);
            return false;
        }
        let (anchor, end) = if f.value.display {
            let first = self.doc.line_at(f.range.start);
            let pos = if self.doc.line_at(f.range.end) > first {
                let line = &self.doc.lines[first + 1];
                let pad = self.doc.block_column(&self.text, first);
                line.start
                    + self.text[line.clone()]
                        .bytes()
                        .take(pad)
                        .take_while(|b| *b == b' ')
                        .count()
            } else {
                f.body.start
            };
            (pos, pos)
        } else {
            (f.body.end, f.body.start)
        };
        self.cell = hit.cell.then_some(end);
        self.select(editor, anchor, end, w, cx);
        self.reveal(end);
        true
    }
}
impl Surface {
    fn active_math(&self, index: usize) -> bool {
        let f = &self.doc.formulas[index];
        self.focused
            && self.editable
            && (self.cursor > f.range.start || f.value.display && self.cursor == f.range.start)
            && self.cursor <= f.range.end
            && self.selection.start >= f.range.start
            && self.selection.end <= f.range.end
    }
    pub(super) fn render_block(&self, index: usize, cx: &mut App) -> AnyElement {
        let b = &self.doc.blocks[index];
        if self.doc.formulas.is_empty() || matches!(b, Block::Code(_)) {
            return self.block(index);
        }
        let start = self.doc.lines[b.start()].start;
        let end = self.doc.lines[b.end() - 1].end;
        let first = self.doc.formulas.partition_point(|f| f.range.start < start);
        if self
            .doc
            .formulas
            .get(first)
            .is_none_or(|f| f.range.end > end)
        {
            return self.block(index);
        }
        let mut surface = self.clone();
        for (j, f) in self
            .doc
            .formulas
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, f)| f.range.end <= end)
        {
            // Reuse a known box immediately. Do not spawn TeX for each IME
            // change. Refresh the current block only if its revision still exists.
            if self.active_math(j)
                && let Some(delay) = self
                    .edited
                    .and_then(|time| Duration::from_millis(240).checked_sub(time.elapsed()))
            {
                if let Some(a) = math::ready(&f.value, cx) {
                    surface.previews.push((j, Ok(a)))
                } else {
                    let owner = self.owner.clone();
                    let epoch = self.epoch.clone();
                    let tab = self.tab;
                    cx.spawn(async move |cx| {
                        cx.background_executor().timer(delay).await;
                        let _ = owner.update(cx, |this, cx| {
                            this.document_formula_ready(tab, index, &epoch, cx)
                        });
                    })
                    .detach()
                }
            } else if let Some(value) = math::document(
                &f.value,
                self.owner.clone(),
                self.tab,
                index,
                self.epoch.clone(),
                cx,
            ) {
                surface.previews.push((j, value))
            }
        }
        surface.block(index)
    }
    fn asset(&self, index: usize) -> Option<&Result<math::Asset, SharedString>> {
        self.previews
            .iter()
            .find(|(j, _)| *j == index)
            .map(|(_, a)| a)
    }
    fn hit(&self, index: usize, cell: bool) -> impl IntoElement + use<> {
        let geo = self.geometry.clone();
        let range = self.doc.formulas[index].range.clone();
        canvas(
            |_, _, _| (),
            move |bounds, _, _, _| {
                geo.formulas.borrow_mut().push(MathHit {
                    bounds,
                    index,
                    cell,
                    range,
                })
            },
        )
        .absolute()
        .inset_0()
    }
    pub(super) fn display_math(&self, index: usize, lines: Range<usize>, j: usize) -> Div {
        let f = &self.doc.formulas[j];
        let nested = self.doc.list_level(lines.start) > 0;
        let mut out = v_flex().w_full().min_w_0();
        let active = self.active_math(j);
        let asset = self.asset(j);
        if active || !matches!(asset, Some(Ok(_))) {
            let first = lines.start;
            let pad = self.doc.block_column(&self.source, first);
            for n in lines {
                let mut r = self.doc.lines[n].clone();
                if pad > 0 {
                    let raw = &self.source[r.clone()];
                    let skip = if n == first {
                        flow::Item::parse(raw).map(|m| m.width)
                    } else {
                        None
                    }
                    .unwrap_or_else(|| raw.bytes().take(pad).take_while(|b| *b == b' ').count());
                    if !active || self.cursor < r.start || self.cursor >= r.start + skip {
                        r.start += skip;
                    }
                }
                out = out.child(self.plain(r, 17., 27., false, true))
            }
        }
        let p = self.p;
        if let Some(Ok(a)) = asset {
            let selected = !self.selection.is_empty()
                && self.selection.start < f.range.end
                && self.selection.end > f.range.start;
            let scroll = self
                .geometry
                .horizontal
                .borrow_mut()
                .entry(index)
                .or_default()
                .clone();
            let picture = div()
                .relative()
                .flex_none()
                .when(selected && !active, |d| d.bg(p.selected))
                .child(math::glyph(a, px(20.7), p.ink))
                .child(self.hit(j, false));
            let row = h_flex()
                .gap_3()
                .w_full()
                .min_w_0()
                .py_1()
                .child(
                    div()
                        .id(("md-display", j))
                        .track_scroll(&scroll)
                        .overflow_x_scroll()
                        .min_w_0()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .when(!nested, |d| d.justify_center())
                                .w_full()
                                .min_w(px(20.7 * a.width + 2.))
                                .child(picture),
                        ),
                )
                .when_some(f.tag.clone(), |d, tag| {
                    d.child(
                        div()
                            .font_family("Cambria Math")
                            .text_size(px(18.))
                            .child(format!("({tag})")),
                    )
                });
            out = out.child(
                div()
                    .relative()
                    .child(row)
                    .child(gpui_component::scroll::Scrollbar::horizontal(&scroll)),
            )
        }
        out
    }
    // Keep prose fragments as normal StyledText, including their byte-to-source
    // maps. Word boundaries let the layout engine wrap around measured boxes.
    fn words(
        &self,
        mut out: Div,
        range: Range<usize>,
        size: f32,
        height: f32,
        cell: bool,
        baseline: f32,
    ) -> Div {
        let raw = &self.source[range.clone()];
        let add = |d: Div, span: Range<usize>| {
            let mut line = self.plain(
                (range.start + span.start)..(range.start + span.end),
                size,
                height,
                cell,
                false,
            );
            if self.focused && self.cursor == range.start + span.end && span.end < raw.len() {
                let mut unselected = self.clone();
                unselected.focused = false;
                line = unselected.plain(
                    (range.start + span.start)..(range.start + span.end),
                    size,
                    height,
                    cell,
                    false,
                )
            }
            d.child(line.mt(px(baseline)).max_w_full().flex_shrink_0())
        };
        let mut at = 0;
        for m in INLINE.find_iter(raw) {
            for (i, s) in raw[at..m.start()].split_word_bound_indices() {
                out = add(out, at + i..at + i + s.len())
            }
            out = add(out, m.range());
            at = m.end()
        }
        for (i, s) in raw[at..].split_word_bound_indices() {
            out = add(out, at + i..at + i + s.len())
        }
        out
    }
    pub(super) fn mixed(
        &self,
        range: Range<usize>,
        size: f32,
        height: f32,
        cell: bool,
    ) -> Option<Div> {
        let first = self
            .doc
            .formulas
            .partition_point(|f| f.range.start < range.start);
        let items = self
            .doc
            .formulas
            .iter()
            .enumerate()
            .skip(first)
            .take_while(|(_, f)| f.range.end <= range.end)
            .collect::<Vec<_>>();
        if items.is_empty() {
            return None;
        }
        let baseline = height * 0.5 + size * 0.355;
        let top = items
            .iter()
            .filter_map(|(j, _)| {
                if self.active_math(*j) {
                    None
                } else {
                    self.asset(*j)?
                        .as_ref()
                        .ok()
                        .map(|a| a.baseline * size + 1.)
                }
            })
            .fold(baseline, f32::max);
        let mut out = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_start()
            .text_size(px(size))
            .line_height(px(height));
        // Short lines keep a single shaped text run between adjacent equations.
        // Reserve the full width of the literal source as a conservative estimate.
        use unicode_width::UnicodeWidthStr;
        let available = if cell {
            self.doc.table(range.start).map_or(0., |rows| {
                self.width / rows.iter().map(Vec::len).max().unwrap_or(1).max(1) as f32 - 18.
            })
        } else {
            self.width
        };
        let fits = self.source[range.clone()].width() as f32 * size * 0.66 < available;
        let prose = |out: Div, part: Range<usize>| {
            if fits {
                out.child(
                    self.plain(part, size, height, cell, false)
                        .mt(px(top - baseline))
                        .max_w_full()
                        .flex_shrink_0(),
                )
            } else {
                self.words(out, part, size, height, cell, top - baseline)
            }
        };
        let mut pos = range.start;
        let p = self.p;
        for (index, f) in items {
            if pos < f.range.start {
                out = prose(out, pos..f.range.start)
            }
            let active = self.active_math(index);
            if !active && let Some(Ok(a)) = self.asset(index) {
                let selected = !self.selection.is_empty()
                    && self.selection.start < f.range.end
                    && self.selection.end > f.range.start;
                let color = if f.reference.is_some() {
                    p.accent
                } else {
                    p.ink
                };
                for piece in math::slices(a, px(size), color) {
                    out = out.child(
                        piece
                            .relative()
                            .mt(px(top - a.baseline * size - 1.))
                            .when(selected, |d| d.bg(p.selected))
                            .child(self.hit(index, cell)),
                    );
                }
            } else {
                let mut text = self
                    .plain(f.range.clone(), size, height, cell, true)
                    .max_w_full()
                    .mt(px(top - baseline))
                    .flex_shrink_0();
                if active
                    && !cell
                    && let Some(result) = self.asset(index)
                {
                    let tip = match result {
                        Ok(a) => math::glyph(a, px(size), p.ink),
                        Err(_) => div()
                            .text_color(p.error)
                            .text_size(px(13.))
                            .child("公式无法排版"),
                    };
                    text = text.child(deferred(
                        div()
                            .absolute()
                            .top(px(height + 3.))
                            .left_0()
                            .py_1()
                            .px_2()
                            .bg(p.panel)
                            .rounded_md()
                            .border_1()
                            .border_color(p.line)
                            .shadow_md()
                            .child(tip),
                    ))
                }
                out = out.child(text)
            }
            pos = f.range.end
        }
        if pos < range.end {
            out = prose(out, pos..range.end)
        }
        Some(out)
    }
}
