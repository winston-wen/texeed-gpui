//! Only visible cell hit boxes are retained. Cache legal block boundaries
//! for this drag so long documents are not parsed on pointer moves.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::markdown) struct Hit {
    pub block: usize,
    pub row: usize,
    pub col: usize,
    pub bounds: Bounds<Pixels>,
}
enum Kind {
    Line {
        block: usize,
        row: usize,
        col: usize,
        column: bool,
    },
    Whole {
        edges: Vec<(usize, usize)>,
    },
}
pub(in crate::markdown) struct Drag {
    origin: Point<Pixels>,
    at: usize,
    point: Point<Pixels>,
    kind: Kind,
    pub(in crate::markdown) over: Option<Hit>,
    pub(in crate::markdown) marker: Option<(usize, Pixels)>,
    scroll: Option<Task<()>>,
}
impl Geometry {
    pub(in crate::markdown) fn grid_hit(&self, pt: Point<Pixels>) -> Option<Hit> {
        self.cells.borrow().iter().copied().find(|h| {
            h.bounds.contains(&pt)
                && self
                    .horizontal
                    .borrow()
                    .get(&h.block)
                    .is_some_and(|s| s.bounds().contains(&pt))
        })
    }
}
impl Page {
    pub(super) fn begin_move(&mut self, at: usize, pt: Point<Pixels>) {
        self.drag = None;
        let mut edges = Vec::new();
        if let Some(tree) = links::parse(&self.text) {
            for node in tree.children().into_iter().flatten() {
                let Some(pos) = node.position() else { continue };
                let line = self.doc.line_at(pos.start.offset);
                let i = self.doc.blocks.partition_point(|b| b.end() <= line);
                if self.doc.blocks.get(i).is_some_and(|b| b.start() == line) {
                    edges.push((i, self.doc.lines[line].start))
                }
            }
        }
        edges.push((self.doc.blocks.len(), self.text.len()));
        self.moving = Some(Drag {
            origin: pt,
            point: pt,
            at,
            kind: Kind::Whole { edges },
            over: None,
            marker: None,
            scroll: None,
        });
    }
    pub(in crate::markdown) fn begin_line(&mut self, pt: Point<Pixels>) -> bool {
        let Some(h) = self.geometry.grid_hit(pt) else {
            return false;
        };
        let column = h.row == 0 && pt.y <= h.bounds.top() + px(5.);
        if !column && !(h.row > 0 && h.col == 0 && pt.x <= h.bounds.left() + px(6.)) {
            return false;
        }
        let Some(Block::Table { cells, .. }) = self.doc.blocks.get(h.block) else {
            return false;
        };
        let Some(cell) = cells[h.row].get(h.col) else {
            return false;
        };
        self.drag = None;
        self.moving = Some(Drag {
            origin: pt,
            point: pt,
            at: cell.start,
            kind: Kind::Line {
                block: h.block,
                row: h.row,
                col: h.col,
                column,
            },
            over: None,
            marker: None,
            scroll: None,
        });
        true
    }
    pub(in crate::markdown) fn destination(&self) -> Option<(usize, bool, usize)> {
        let d = self.moving.as_ref()?;
        let Kind::Line { column, block, .. } = d.kind else {
            return None;
        };
        let h = d.over?;
        Some((block, column, if column { h.col } else { h.row }))
    }
    fn track_move(&mut self, pt: Point<Pixels>) -> Pixels {
        let Some(d) = &mut self.moving else {
            return px(0.);
        };
        let bounds = self.list.viewport_bounds();
        d.over = None;
        d.marker = None;
        d.point = pt;
        if !bounds.contains(&pt)
            || ((pt.x - d.origin.x).abs() < px(4.) && (pt.y - d.origin.y).abs() < px(4.))
        {
            return px(0.);
        }
        match &d.kind {
            Kind::Line { block, column, .. } => {
                d.over = self
                    .geometry
                    .grid_hit(pt)
                    .filter(|h| h.block == *block && (*column || h.row > 0));
                px(0.)
            }
            Kind::Whole { edges } => {
                let top = self.list.logical_scroll_top().item_ix;
                let start = edges.partition_point(|(i, _)| *i < top);
                let last = self.doc.blocks.len();
                let mut nearest = None;
                let mut diff = px(f32::MAX);
                for &(i, at) in &edges[start..] {
                    let y = if i == last {
                        let Some(b) = self.list.bounds_for_item(last - 1) else {
                            break;
                        };
                        b.bottom() - px(80.)
                    } else {
                        let Some(b) = self.list.bounds_for_item(i) else {
                            break;
                        };
                        b.top() + px(10.)
                    };
                    if y > bounds.bottom() {
                        break;
                    }
                    if y >= bounds.top() && (pt.y - y).abs() <= diff {
                        nearest = Some((at, y - bounds.top()));
                        diff = (pt.y - y).abs();
                    }
                }
                if let Some((_, cut)) = transfer::bounds(&self.doc, d.at) {
                    d.marker = nearest.filter(|(at, _)| *at < cut.start || *at > cut.end)
                }
                (pt.y - bounds.top() - px(32.)).min(px(0.))
                    + (pt.y - bounds.bottom() + px(32.)).max(px(0.))
            }
        }
    }
}
impl Workspace {
    pub(in crate::markdown) fn move_table(
        &mut self,
        i: usize,
        p: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let tab = &mut self.tabs[i];
        let Some(page) = tab.markdown.as_mut().filter(|p| p.moving.is_some()) else {
            return false;
        };
        let dy = page.track_move(p);
        cx.notify();
        let drag = page.moving.as_mut().unwrap();
        if dy == px(0.) {
            drag.scroll = None
        } else if drag.scroll.is_none() {
            let id = tab.editor.entity_id();
            drag.scroll = Some(cx.spawn(async move |ws, cx| {
                loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(20))
                        .await;
                    if !ws
                        .update(cx, |ws, cx| {
                            let Some(page) = ws
                                .tabs
                                .get_mut(i)
                                .filter(|t| t.editor.entity_id() == id)
                                .and_then(|t| t.markdown.as_mut())
                            else {
                                return false;
                            };
                            let Some(d) = &page.moving else { return false };
                            let pos = d.point;
                            let dy = page.track_move(pos);
                            if dy == px(0.) {
                                return false;
                            }
                            page.list.scroll_by(dy);
                            cx.notify();
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            }));
        }
        true
    }
    pub(in crate::markdown) fn drop_table(
        &mut self,
        i: usize,
        pt: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = &mut self.tabs[i];
        let Some(page) = &mut tab.markdown else {
            return;
        };
        page.drag = None;
        page.track_move(pt);
        let Some(d) = page.moving.take() else { return };
        cx.notify();
        if !tab.editor.read(cx).is_editable() {
            return;
        }
        tab.sequence.stop(&tab.editor, cx);
        match d.kind {
            Kind::Line {
                row, col, column, ..
            } => {
                page.focused = true;
                page.cell = Some(d.at);
                page.select(&tab.editor, d.at, d.at, w, cx);
                if let Some(h) = d.over {
                    let op = if column {
                        Action::Col(h.col as isize - col as isize)
                    } else {
                        Action::Row(h.row as isize - row as isize)
                    };
                    page.apply_structure(&tab.editor, d.at, op, false, w, cx);
                }
            }
            Kind::Whole { .. } => {
                if let Some((target, _)) = d.marker
                    && let Some(op) = transfer::relocate(&page.doc, &page.text, d.at, target)
                {
                    page.cell = Some(op.at);
                    page.focused = true;
                    edit(&tab.editor, op, w, cx);
                }
            }
        }
    }
    pub(crate) fn cancel_table_move(&mut self) -> bool {
        self.tabs
            .iter_mut()
            .filter_map(|t| t.markdown.as_mut())
            .any(|p| p.moving.take().is_some())
    }
}
