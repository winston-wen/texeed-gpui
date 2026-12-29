//! The GPUI editor owns the source, selections, IME and undo stack in both
//! modes. The reading surface projects source spans to measured glyphs.
mod block;
mod code;
mod code_menu;
pub(crate) use block::open_fences;
pub(crate) use code_menu::CodeTarget;
mod edge;
mod edit;
mod emphasis;
mod fences;
mod flow;
mod formula;
mod grid;
pub(crate) use grid::{read_plain, write_plain};
mod indent;
pub(crate) mod ink;
pub(crate) use grid::Target as GridTarget;
mod links;
mod list_quote;
pub(crate) use links::heading_text;
mod paragraph;
pub(crate) mod picture;
mod prose;
mod rich;
mod split;
pub(crate) use grid::cell_input;
mod table;
mod view;
use self::block::{Block, Document};
use super::*;
use std::{
    cell::{Cell, RefCell},
    ops::Range,
    rc::Rc,
};
use view::Line;
type SourceSnapshot = (Rc<Document>, SharedString);
#[derive(Clone, Default)]
pub(crate) struct Geometry {
    shared: Rc<HitMap>,
    pub in_cell: bool,
    table_source: Option<SourceSnapshot>,
}
// Each painted row needs the same viewport state. Cloning Geometry must not
// duplicate a dozen handles in every paint callback.
impl std::ops::Deref for Geometry {
    type Target = HitMap;
    fn deref(&self) -> &HitMap {
        &self.shared
    }
}
#[derive(Default)]
pub(crate) struct HitMap {
    runs: RefCell<Vec<Line>>,
    cells: Rc<RefCell<Vec<grid::Hit>>>,
    formulas: RefCell<Vec<view::MathHit>>,
    pictures: RefCell<Vec<view::PictureHit>>,
    pub caret: Cell<Option<Bounds<Pixels>>>,
    code: RefCell<Option<SourceSnapshot>>,
    outside: Cell<Option<edge::Edge>>,
    follow: Cell<Option<(usize, usize)>>,
    typed: Cell<Option<(usize, u8)>>,
    gap: Cell<Option<Separator>>,
    continuation: RefCell<Option<Rc<flow::Pending>>>,
    horizontal: RefCell<std::collections::HashMap<usize, ScrollHandle>>,
}
#[derive(Clone, Copy)]
struct Separator {
    at: usize,
    before: bool,
    after: bool,
}
impl Geometry {
    // No synthetic offsets. Until text is committed the only thing at this
    // position is the original empty source line.
    fn set_separator(&self, doc: &Document, text: &str, at: usize) {
        let n = doc.line_at(at);
        let content = |i: usize| {
            doc.lines
                .get(i)
                .is_some_and(|r| !text[r.clone()].trim().is_empty())
        };
        self.gap.set(doc.beside_fence(n).then(|| Separator {
            at: doc.lines[n].start,
            before: n > 0 && content(n - 1),
            after: content(n + 1),
        }));
    }
    pub fn insert_paragraph(&self, sel: Range<usize>, text: &str) -> Option<(String, usize)> {
        if sel.is_empty()
            && let Some(edge) = self.outside.get().filter(|edge| edge.at == sel.start)
        {
            return Some(edge.insert(text));
        }
        if let Some(p) = self.continuation.borrow().as_ref()
            && self
                .code
                .borrow()
                .as_ref()
                .is_some_and(|(d, _)| d.live.is_some())
            && let Some(edit) = p.write(&sel, text)
        {
            return Some(edit);
        }
        let gap = self.gap.get()?;
        if text.is_empty() || !sel.is_empty() || sel.start != gap.at {
            return None;
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let prefix = if gap.before && !text.starts_with('\n') {
            "\n"
        } else {
            ""
        };
        let suffix = if gap.after && !text.ends_with('\n') {
            "\n"
        } else {
            ""
        };
        let at = gap.at + prefix.len() + text.len();
        Some((format!("{prefix}{text}{suffix}"), at))
    }
}
pub(crate) struct Page {
    pub instant: bool,
    pub focused: bool,
    pub focus: Option<Subscription>,
    text: SharedString,
    epoch: Arc<()>,
    edited: Option<std::time::Instant>,
    doc: Rc<Document>,
    list: ListState,
    geometry: Geometry,
    cell: Option<usize>,
    grid_x: Cell<Option<Pixels>>,
    grid_entry: Cell<Option<usize>>,
    drag: Option<usize>,
    moving: Option<grid::Drag>,
    show_caret: bool,
    blink: Option<Task<()>>,
    panning: Option<ScrollHandle>,
    drop_caret: Cell<Option<Point<Pixels>>>,
    note: Option<links::Note>,
}
impl Page {
    pub fn new(text: &str) -> Self {
        let doc = Rc::new(Document::parse(text));
        let geometry = Geometry::default();
        let text: SharedString = text.to_owned().into();
        geometry.code.replace(Some((doc.clone(), text.clone())));
        Self {
            list: ListState::new(doc.blocks.len(), ListAlignment::Top, px(350.)),
            doc,
            epoch: Arc::new(()),
            edited: None,
            text,
            instant: true,
            focused: false,
            focus: None,
            geometry,
            cell: None,
            grid_x: Cell::default(),
            grid_entry: Cell::default(),
            drag: None,
            moving: None,
            show_caret: true,
            blink: None,
            panning: None,
            drop_caret: Cell::new(None),
            note: None,
        }
    }
    fn horizontal(&self, p: Point<Pixels>) -> Option<ScrollHandle> {
        let line = self.doc.line_at(self.geometry.nearest(p)?.0);
        let idx = self.doc.blocks.partition_point(|b| b.end() <= line);
        self.geometry
            .horizontal
            .borrow()
            .get(&idx)
            .filter(|s| s.bounds().contains(&p) && s.max_offset().x > px(0.))
            .cloned()
    }
    pub fn auto_view(&self, p: Point<Pixels>) -> Option<(ListState, Option<ScrollHandle>)> {
        if self.cell.is_some()
            && self
                .geometry
                .nearest(p)
                .is_some_and(|(at, _)| self.doc.table(at).is_some())
        {
            return None;
        }
        Some((self.list.clone(), self.horizontal(p)))
    }
    pub fn overflowing(&self, p: Point<Pixels>) -> bool {
        self.list.max_offset_for_scrollbar().y > px(0.) || self.horizontal(p).is_some()
    }
    pub fn begin_pan(&mut self, p: Point<Pixels>) {
        self.drag = None;
        self.moving = None;
        self.panning = self.horizontal(p)
    }
    pub fn pan(&self, delta: Point<Pixels>) {
        self.list.scroll_by(-delta.y);
        if let Some(scroll) = &self.panning {
            pan::move_by(scroll, point(delta.x, px(0.)))
        }
    }
    pub fn refresh_editor(&mut self, editor: &EditorState, text: SharedString) {
        self.refresh_with(text, editor.undo_context::<flow::Pending>());
    }
    pub fn refresh(&mut self, text: SharedString) {
        self.refresh_with(text, None);
    }
    fn refresh_with(&mut self, text: SharedString, next: Option<Rc<flow::Pending>>) {
        if text == self.text {
            let prior = self.geometry.continuation.borrow();
            match (&*prior, &next) {
                (None, None) => return,
                (Some(a), Some(b)) if Rc::ptr_eq(a, b) => return,
                _ => {}
            }
        }
        self.geometry.continuation.replace(next);
        self.rebuild(text)
    }
    fn rebuild(&mut self, text: SharedString) {
        self.geometry.outside.set(None);
        let doc = Document::updated(&text, self.instant.then_some(self));
        let count = doc.blocks.len();
        let old = self.doc.blocks.len();
        let prefix = self
            .doc
            .blocks
            .iter()
            .zip(doc.blocks.iter())
            .take_while(|(a, b)| {
                if a != b {
                    return false;
                }
                let left = self.doc.lines[a.start()].start..self.doc.lines[a.end() - 1].end;
                let right = doc.lines[b.start()].start..doc.lines[b.end() - 1].end;
                self.text[left] == text[right]
            })
            .count()
            .saturating_sub(1);
        let top = self.list.logical_scroll_top();
        if old == count {
            self.list.remeasure_items(prefix..count)
        } else {
            self.list.splice(prefix..old, count - prefix);
            if top.item_ix >= prefix && top.item_ix < count {
                self.list.scroll_to(top)
            }
        }
        self.note = None;
        self.text = text;
        self.grid_x.set(None);
        self.grid_entry.set(None);
        self.moving = None;
        self.epoch = Arc::new(());
        self.edited = Some(std::time::Instant::now());
        self.doc = Rc::new(doc);
        self.geometry
            .code
            .replace(Some((self.doc.clone(), self.text.clone())));
        if self.cell.is_some_and(|a| self.doc.table(a).is_none()) {
            self.cell = None
        }
    }
    pub fn visible_lines(&self) -> Option<Range<usize>> {
        let top = self.list.logical_scroll_top().item_ix;
        let first = self.doc.blocks.get(top)?.start();
        let bottom = self.list.viewport_bounds().bottom();
        let mut end = first;
        for (i, block) in self.doc.blocks.iter().enumerate().skip(top) {
            if !self
                .list
                .bounds_for_item(i)
                .is_some_and(|b| b.top() < bottom)
            {
                break;
            }
            end = block.end();
        }
        Some(first..end)
    }
    pub fn follow_edit(&self, at: usize, panning: bool) {
        if at == self.text.len() && !panning && self.drag.is_none() {
            self.reveal(at);
        } else {
            self.follow_code(at);
        }
    }
    fn follow_code(&self, at: usize) {
        let line = self.doc.line_at(at);
        let idx = self.doc.blocks.partition_point(|b| b.end() <= line);
        self.geometry.follow.set(match self.doc.blocks.get(idx) {
            Some(Block::Code(r)) if line > r.start && line + 1 < r.end => Some((at, idx)),
            _ => None,
        });
    }
    pub fn reveal(&self, at: usize) {
        let line = self.doc.line_at(at);
        let idx = self
            .doc
            .blocks
            .partition_point(|b| b.end() <= line)
            .min(self.doc.blocks.len() - 1);
        self.follow_code(at);
        // A newly spliced line has no measured height. A pixel-based reveal
        // would stop at the last measured paragraph and hide the new line.
        if at == self.text.len() && matches!(self.doc.blocks[idx], Block::Line(_)) {
            self.list.scroll_to_end();
            return;
        }
        let bounds = self.list.viewport_bounds();
        if let Some(item) = self.list.bounds_for_item(idx)
            && bounds.size.height > px(0.)
        {
            if item.size.height > bounds.size.height {
                let target = match self.doc.blocks[idx] {
                    Block::Code(ref r) => item.top() + px(8. + 23. * (line - r.start) as f32),
                    _ => self
                        .geometry
                        .runs
                        .borrow()
                        .iter()
                        .find(|l| l.range.start <= at && at <= l.range.end)
                        .and_then(|l| l.layout.position_for_index(l.index(at)))
                        .map_or(item.top(), |p| p.y),
                };
                if target < bounds.top() {
                    self.list.scroll_by(target - bounds.top())
                } else if target + px(27.) > bounds.bottom() {
                    self.list.scroll_by(target + px(27.) - bounds.bottom())
                }
                return;
            }
            if item.top() >= bounds.top() && item.bottom() <= bounds.bottom() {
                return;
            }
        }
        // Remeasure temporarily drops the measured bounds. Revealing the
        // current item here resets the scroll offset inside a long code block.
        if self.list.logical_scroll_top().item_ix != idx {
            self.list.scroll_to_reveal_item(idx)
        }
    }
    pub fn geometry(&self) -> Option<Geometry> {
        self.instant.then(|| Geometry {
            in_cell: self.cell.is_some(),
            table_source: self.cell.map(|_| (self.doc.clone(), self.text.clone())),
            ..self.geometry.clone()
        })
    }
    fn select(
        &mut self,
        e: &Entity<EditorState>,
        anchor: usize,
        head: usize,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.geometry.outside.set(None);
        if anchor != head {
            self.cell = self
                .doc
                .table(head)
                .and_then(|rows| grid::address(rows, head).map(|_| head))
                .or_else(|| self.bridge(anchor, head));
        } else if self.doc.table(head).is_none() {
            self.cell = None;
        }
        e.update(cx, |editor, cx| {
            editor.focus(w, cx);
            editor.set_selected_range_with_direction(
                anchor.min(head)..anchor.max(head),
                head < anchor,
                cx,
            )
        });
        self.show_caret = true;
    }
}
pub(crate) fn current_match(e: &EditorState) -> Option<Range<usize>> {
    let s = e.search_session();
    if !s.is_active() {
        return None;
    }
    s.matcher
        .matched_ranges()
        .get(s.matcher.current()?)
        .cloned()
}
impl Tab {
    /// Anchor keyboard menus to the rendered caret. Infer the target from
    /// the document cursor, never by hit-testing the line below it.
    pub(crate) fn context_anchor(&self, cx: &App) -> Point<Pixels> {
        let state = self.editor.read(cx);
        if let Some(page) = self.markdown.as_ref().filter(|p| p.instant) {
            if let Some(caret) = page.geometry.caret.get() {
                return caret.bottom_left();
            }
            if let Some(pos) = self.annotation_point(state.cursor(), cx) {
                return pos + point(px(0.), px(22.));
            }
        } else if let Some(caret) = state.prepaint_caret_geometry() {
            let viewport = caret.input_bounds();
            let pos = caret.cursor_bounds().origin;
            return point(
                pos.x
                    .clamp(viewport.left(), viewport.right().max(viewport.left())),
                (pos.y + caret.scroll_offset().y + caret.line_height())
                    .clamp(viewport.top(), viewport.bottom().max(viewport.top())),
            );
        }
        state.input_bounds().origin
    }
    pub(crate) fn annotation_point(&self, at: usize, cx: &App) -> Option<Point<Pixels>> {
        if let Some(page) = self.markdown.as_ref().filter(|p| p.instant) {
            let lines = page.geometry.runs.borrow();
            let line = lines
                .iter()
                .find(|l| l.range.start <= at && at <= l.range.end)
                .or_else(|| lines.iter().find(|l| l.range.start == at + 2))?;
            return line
                .layout
                .position_for_index(line.index(at))
                .or_else(|| Some(line.layout.bounds().origin));
        }
        self.editor
            .read(cx)
            .range_to_bounds(&(at..at))
            .map(|r| r.origin)
    }
    pub(crate) fn annotation_cells(
        &self,
        pos: Point<Pixels>,
    ) -> Option<(std::ops::Range<usize>, std::ops::Range<usize>)> {
        let page = self.markdown.as_ref().filter(|p| p.instant)?;
        let (at, cell) = page.geometry.nearest(pos)?;
        if !cell {
            return None;
        }
        let rows = page.doc.table(at)?;
        let cell = rows
            .iter()
            .flatten()
            .find(|r| r.start <= at && at <= r.end)?;
        let first = rows.first()?.first()?.start;
        let last = rows.last()?.last()?.end;
        let lines = &page.doc.lines;
        Some((
            cell.clone(),
            lines[page.doc.line_at(first)].start..lines[page.doc.line_at(last)].end,
        ))
    }
    pub fn editing_cell(&self) -> bool {
        self.markdown
            .as_ref()
            .is_some_and(|p| p.instant && p.focused && p.cell.is_some())
    }
    pub fn instant(&self) -> bool {
        self.markdown.as_ref().is_some_and(|m| m.instant)
    }
}
impl Workspace {
    pub fn toggle_markdown(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        if !tab.editor.read(cx).is_editable() {
            return;
        }
        let Some(page) = &mut tab.markdown else {
            return;
        };
        page.note = None;
        page.instant = !page.instant;
        page.geometry.outside.set(None);
        page.cell = None;
        page.drag = None;
        let e = tab.editor.read(cx);
        if page.instant {
            page.focused = true;
            page.refresh_editor(e, e.value());
            let at = e.cursor();
            let dest = if e.selected_range().is_empty() {
                page.doc.snap(&page.text, at)
            } else {
                at
            };
            if dest != at {
                page.select(&tab.editor, dest, dest, w, cx);
            }
            page.reveal(dest)
        } else {
            page.blink = None
        }
        tab.editor.read(cx).focus_handle(cx).focus(w, cx);
        cx.notify()
    }
    pub fn markdown_caret(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let t = &mut self.tabs[i];
        let Some(page) = t.markdown.as_mut().filter(|p| p.instant) else {
            return;
        };
        let e = t.editor.read(cx);
        if page.doc.live.is_some() && page.text == e.value() {
            page.leave_break(e.cursor());
        }
        if page.drag.is_none() && !self.pan.grabbing() {
            page.reveal(e.cursor())
        }
        page.show_caret = true;
        let editor = t.editor.downgrade();
        if !e.focus_handle(cx).is_focused(w) {
            page.blink = None;
            return;
        }
        // A restored editor can already own focus when the page subscribes.
        // Keep cell tools and formula editing in sync with GPUI's actual focus.
        page.focused = true;
        page.blink = Some(cx.spawn_in(w, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                let Ok(true) = this.update_in(cx, |this, w, cx| {
                    let Some(t) = this
                        .tabs
                        .get_mut(i)
                        .filter(|t| t.instant() && t.editor.downgrade() == editor)
                    else {
                        return false;
                    };
                    let Some(page) = &mut t.markdown else {
                        return false;
                    };
                    let e = t.editor.read(cx);
                    if !e.focus_handle(cx).is_focused(w) || !e.selected_range().is_empty() {
                        return false;
                    }
                    page.show_caret = !page.show_caret;
                    cx.notify();
                    true
                }) else {
                    break;
                };
            }
        }));
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn fence_blank_is_empty_until_input() {
        let original = "开头\n\n~~~rs\nlet n=1;\n~~~\n\n结尾";
        let d = Document::parse(original);
        let geo = Geometry::default();
        for n in [1, 5] {
            let at = d.lines[n].start;
            assert!(d.beside_fence(n));
            geo.set_separator(&d, original, at);
            let (insert, offset) = geo.insert_paragraph(at..at, "文字\r\n第二行").unwrap();
            assert_eq!(insert, "\n文字\n第二行\n");
            assert_eq!(offset, at + insert.len() - 1);
            assert_eq!(
                geo.insert_paragraph(at..at, "\r\n换行\n").unwrap().0,
                "\n换行\n"
            );
        }
        let d = Document::parse("甲\n\n乙");
        assert!(!d.beside_fence(1));
        assert!(d.block(1).is_none());
    }
}
