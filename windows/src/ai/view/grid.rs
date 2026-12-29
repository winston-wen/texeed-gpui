//! A table is a sequence of form rows with shared column proportions. Only the
//! horizontal offset belongs to the table. Reading and anchoring stay on the turn.
use super::*;
use std::cell::RefCell;

type Cells = [Vec<Range<usize>>];
#[derive(Default)]
struct Grid {
    scroll: ScrollHandle,
    widths: Vec<f32>,
}
#[derive(Default)]
pub(in crate::ai) struct Grids(RefCell<HashMap<(usize, usize), Grid>>);
impl Grids {
    pub(in crate::ai) fn invalidate(&self) {
        for grid in self.0.borrow_mut().values_mut() {
            grid.widths.clear();
        }
    }
}

fn minimum(content: f32, piece: f32) -> f32 {
    (content + 18.).clamp(80., 360.).max(piece + 18.)
}

impl Section<'_> {
    fn columns<'a>(&'a self, cells: &Cells, w: &Window, cx: &App) -> Vec<f32> {
        let mut widths = vec![80f32; cells.iter().map(Vec::len).max().unwrap_or(1).max(1)];
        let s = self.segment;
        let text = &s.text;
        let font = typography::reading(cx);
        let mut measured = HashMap::new();
        let mut measure = |value: &'a str| {
            let value = value.trim_matches([' ', '\t', '|', '\r']);
            if value.is_empty() {
                return 0.;
            }
            *measured.entry(value).or_insert_with(|| {
                let line = w.text_system().shape_line(
                    value.to_owned().into(),
                    px(18.),
                    &[TextRun {
                        len: value.len(),
                        font: font.clone(),
                        color: black(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                );
                f32::from(line.width)
            })
        };
        let mut boxes = Vec::new();
        for c in &s.controls {
            let width = match c.kind() {
                "file" => measure(&c.label) + 123.,
                "checkbox" | "radio" => measure(&c.label) + 30.,
                _ => 138.,
            };
            boxes.push((c.range.clone(), width, 0.));
        }
        if let Some(math) = &self.row.math {
            boxes.extend(math.inline_extents(self.s, 18., cx));
            boxes.sort_by_key(|b| b.0.start);
        }
        let mut boxes = boxes.into_iter().peekable();
        for row in cells {
            for (col, cell) in row.iter().enumerate() {
                let mut at = cell.start;
                let mut width = 0.;
                let mut widest = 0f32;
                while let Some((range, size, piece)) = boxes.next_if(|b| b.0.start < cell.end) {
                    if range.start < at || range.end > cell.end {
                        continue;
                    }
                    let before = measure(&text[at..range.start]);
                    width += before + size;
                    if before > 0. || at != cell.start {
                        width += 8.;
                    }
                    widest = widest.max(piece);
                    at = range.end;
                }
                let tail = measure(&text[at..cell.end]);
                if tail > 0. && at != cell.start {
                    width += 8.;
                }
                widths[col] = widths[col].max(minimum(width + tail, widest));
            }
        }
        widths
    }

    pub(super) fn grid(
        &self,
        pos: usize,
        table: &form::Table,
        w: &Window,
        cx: &Context<Workspace>,
    ) -> Div {
        use ::markdown::mdast::AlignKind;
        let cells = &table.cells;
        let mut cache = self.row.grids.0.borrow_mut();
        let state = cache.entry((self.s, pos)).or_default();
        if state.widths.is_empty() {
            state.widths = self.columns(cells, w, cx);
        }
        let total = state.widths.iter().sum::<f32>();
        let mut body = v_flex().min_w(px(total)).w_full().flex_none().pb(px(7.));
        for (row, cells) in cells.iter().enumerate() {
            let mut form = v_form().small().gap_0().flex().flex_row().items_center();
            for (col, width) in state.widths.iter().enumerate() {
                let content = cells.get(col).map(|range| {
                    let content = self.line(range.clone(), Some(&state.scroll), cx);
                    match table.align.get(col) {
                        Some(AlignKind::Right) => content.justify_end().text_right(),
                        Some(AlignKind::Center) => content.justify_center().text_center(),
                        _ => content,
                    }
                });
                form = form.child(
                    field()
                        .flex_none()
                        .min_w_0()
                        .w(relative(*width / total))
                        .child(
                            h_flex()
                                .w_full()
                                .min_h(px(34.))
                                .px(px(9.))
                                .children(content),
                        ),
                );
            }
            body = body.child(
                div()
                    .w_full()
                    .py_1()
                    .border_b_1()
                    .border_color(self.p.line)
                    .when(row == 0, |d| d.bg(self.p.panel))
                    .child(form),
            );
        }
        div()
            .w_full()
            .min_w_0()
            .relative()
            .child(
                div()
                    .id(("form-table", pos))
                    .track_scroll(&state.scroll)
                    .overflow_x_scroll()
                    .w_full()
                    .child(body),
            )
            .child(
                gpui_component::scroll::Scrollbar::horizontal(&state.scroll)
                    .id(("table-scrollbar", pos))
                    .mode(gpui_component::scroll::ScrollbarMode::Always),
            )
    }
}

#[cfg(test)]
mod tests {
    #[::core::prelude::v1::test]
    fn prose_can_wrap_but_unsplittable_math_fits() {
        assert_eq!(super::minimum(8., 0.), 80.);
        assert_eq!(super::minimum(138., 0.), 156.);
        assert_eq!(super::minimum(500., 200.), 360.);
        assert_eq!(super::minimum(500., 421.), 439.);
    }
}
