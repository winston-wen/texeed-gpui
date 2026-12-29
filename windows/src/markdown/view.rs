use super::*;
mod equations;
mod media;
use block::{BREAK, HEADER};
pub(super) use equations::MathHit;
use gpui_component::{h_flex, v_flex};
pub(super) use media::PictureHit;
use regex::Regex;
use std::sync::LazyLock;
static INLINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\*\*[^*]+\*\*|__[^_]+__|~~[^~]+~~|\x60[^\x60]+\x60|\*[^*]+\*|\[[^\]]+\]\([^)]*\)|<br\s*/?>|\\\|)").unwrap()
});

pub(super) fn inline_intersects(raw: &str, r: Range<usize>) -> bool {
    INLINE
        .find_iter(raw)
        .any(|m| m.start() < r.end && m.end() > r.start)
}
pub(super) struct Line {
    pub range: Range<usize>,
    pub layout: TextLayout,
    map: Vec<usize>,
    pub cell: bool,
}
impl Line {
    pub fn offset(&self, p: Point<Pixels>) -> usize {
        let idx = self.layout.index_for_position(p).unwrap_or_else(|at| at);
        self.map[idx.min(self.map.len() - 1)]
    }
    pub fn index(&self, pos: usize) -> usize {
        let first = self.map.partition_point(|v| *v < pos);
        if self.map.get(first) == Some(&pos) {
            first
        } else {
            first.saturating_sub(1)
        }
    }
}
impl Geometry {
    pub fn nearest(&self, p: Point<Pixels>) -> Option<(usize, bool)> {
        if let Some(hit) = self
            .pictures
            .borrow()
            .iter()
            .find(|h| h.bounds.contains(&p))
        {
            return Some((hit.start, hit.cell));
        }
        if let Some(hit) = self
            .formulas
            .borrow()
            .iter()
            .find(|h| h.bounds.contains(&p))
        {
            return Some((
                if p.x < hit.bounds.center().x {
                    hit.range.start
                } else {
                    hit.range.end
                },
                hit.cell,
            ));
        }
        let hit = self.grid_hit(p);
        self.runs
            .borrow()
            .iter()
            .filter(|line| {
                hit.is_none_or(|h| line.cell && h.bounds.contains(&line.layout.bounds().center()))
            })
            .min_by_key(|line| {
                let b = line.layout.bounds();
                let dy = (b.top() - p.y).max(p.y - b.bottom()).max(px(0.));
                let dx = (b.left() - p.x).max(p.x - b.right()).max(px(0.));
                ((f32::from(dy) * 80. + f32::from(dx)) * 4.) as u32
            })
            .map(|l| (l.offset(p), l.cell))
    }
}
struct Display {
    text: String,
    map: Vec<usize>,
    styles: Vec<(Range<usize>, HighlightStyle)>,
}
impl Display {
    fn push(&mut self, s: &str, start: usize) {
        self.map.pop();
        self.map.extend(start..=start + s.len());
        self.text.push_str(s)
    }
    fn project(
        s: &str,
        start: usize,
        literal: bool,
        cell: bool,
        cursor: Option<usize>,
        p: Palette,
    ) -> Self {
        let mut d = Self {
            text: String::new(),
            map: vec![start],
            styles: vec![],
        };
        if literal {
            if cell {
                let mut from = 0;
                for br in INLINE
                    .find_iter(s)
                    .filter(|m| BREAK.is_match(m.as_str()) && m.as_str().starts_with('<'))
                {
                    d.push(&s[from..br.end()], start + from);
                    d.text.push('\n');
                    d.map.push(start + br.end());
                    from = br.end()
                }
                d.push(&s[from..], start + from);
                return d;
            }
            if s.contains('\t') {
                use unicode_width::UnicodeWidthStr;
                let mut from = 0;
                let mut column = 0;
                for (at, _) in s.match_indices('\t') {
                    let segment = &s[from..at];
                    column += segment.width();
                    d.push(segment, start + from);
                    let spaces = 4 - column % 4;
                    d.text.push_str(&"    "[..spaces]);
                    d.map.extend(std::iter::repeat_n(start + at, spaces - 1));
                    d.map.push(start + at + 1);
                    column += spaces;
                    from = at + 1;
                }
                d.push(&s[from..], start + from)
            } else {
                d.push(s, start)
            }
            return d;
        }
        let mut flags = 0;
        let mut prev = 0;
        for (marker, flag) in emphasis::markers(s, cursor.and_then(|c| c.checked_sub(start))) {
            d.inline(&s[prev..marker.start], start + prev, cell, cursor, p, flags);
            flags ^= flag;
            prev = marker.end;
        }
        d.inline(&s[prev..], start + prev, cell, cursor, p, flags);
        d
    }
    fn inline(
        &mut self,
        s: &str,
        start: usize,
        cell: bool,
        cursor: Option<usize>,
        p: Palette,
        flags: u8,
    ) {
        let d = self;
        let outer = HighlightStyle {
            font_weight: (flags & emphasis::BOLD != 0).then_some(FontWeight::BOLD),
            font_style: (flags & emphasis::ITALIC != 0).then_some(FontStyle::Italic),
            underline: (flags & emphasis::UNDERLINE != 0).then_some(UnderlineStyle {
                thickness: px(1.),
                ..Default::default()
            }),
            ..Default::default()
        };
        let push = |d: &mut Display, s: &str, offset: usize| {
            let before = d.text.len();
            d.push(s, offset);
            if flags != 0 && !s.is_empty() {
                d.styles.push((before..d.text.len(), outer))
            }
        };
        let mut at = 0;
        for m in INLINE.find_iter(s) {
            let raw = m.as_str();
            push(d, &s[at..m.start()], start + at);
            if cursor.is_some_and(|c| c >= start + m.start() && c <= start + m.end()) {
                push(d, raw, start + m.start());
                at = m.end();
                continue;
            }
            let mut style = HighlightStyle::default();
            let mut skip = 1;
            let mut end = raw.len() - 1;
            if raw.starts_with("**") || raw.starts_with("__") {
                skip = 2;
                end -= 1;
                style.font_weight = Some(FontWeight::BOLD)
            } else if raw.starts_with("~~") {
                skip = 2;
                end -= 1;
                style.strikethrough = Some(StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                })
            } else if raw.starts_with('\x60') {
                style.background_color = Some(p.code)
            } else if raw.starts_with('[') {
                end = raw.find("](").unwrap_or(end);
                style.color = Some(p.accent)
            } else if raw.starts_with('*') {
                style.font_style = Some(FontStyle::Italic)
            } else if raw.starts_with('\\') {
                end = raw.len()
            } else if cell && BREAK.is_match(raw) {
                let a = d.text.len();
                d.text.push_str("↵\n");
                d.map.extend([
                    start + m.start(),
                    start + m.start(),
                    start + m.start(),
                    start + m.end(),
                ]);
                d.styles.push((
                    a..a + 3,
                    HighlightStyle {
                        color: Some(p.muted),
                        ..Default::default()
                    },
                ));
                at = m.end();
                continue;
            } else {
                skip = 0;
                end = raw.len()
            }
            let a = d.text.len();
            d.push(&raw[skip..end], start + m.start() + skip);
            d.styles.push((a..d.text.len(), outer.highlight(style)));
            at = m.end()
        }
        push(d, &s[at..], start + at);
    }
}
#[derive(Clone)]
struct Surface {
    p: Palette,
    ink: Rc<ink::Ink>,
    geometry: Geometry,
    source: SharedString,
    doc: Rc<Document>,
    cursor: usize,
    destination: Option<(usize, bool, usize)>,
    selection: Range<usize>,
    focused: bool,
    caret: bool,
    cell: Option<usize>,
    font: Font,
    editor: Entity<EditorState>,
    revision: u64,
    owner: WeakEntity<Workspace>,
    tab: usize,
    epoch: Arc<()>,
    edited: Option<std::time::Instant>,
    previews: Vec<(usize, Result<math::Asset, SharedString>)>,
    editable: bool,
    width: f32,
    path: Rc<PathBuf>,
    images: Vec<(usize, media::Loaded)>,
}
impl Surface {
    fn line(&self, range: Range<usize>, size_px: f32, height: f32, cell: bool, code: bool) -> Div {
        if !code
            && !self.images.is_empty()
            && !(cell
                && self
                    .cell
                    .is_some_and(|c| c >= range.start && c <= range.end))
            && let Some(mixed) = self.with_images(range.clone(), size_px, height, cell)
        {
            return mixed;
        }
        if !code
            && !self.doc.formulas.is_empty()
            && !(cell
                && self
                    .cell
                    .is_some_and(|c| range.contains(&c) || c == range.end))
            && let Some(mixed) = self.mixed(range.clone(), size_px, height, cell)
        {
            return mixed;
        }
        self.plain(range, size_px, height, cell, code)
    }
    fn plain(&self, range: Range<usize>, size_px: f32, height: f32, cell: bool, code: bool) -> Div {
        let in_range = |n| range.start <= n && n <= range.end;
        let active =
            self.focused && in_range(self.cursor) && (!cell || self.cell.is_some_and(in_range));
        let active = active
            && !(code
                && self
                    .geometry
                    .outside
                    .get()
                    .is_some_and(|edge| edge.at == self.cursor));
        let s = &self.source[range.clone()];
        let mut d = Display::project(
            s,
            range.start,
            code || (cell && active),
            cell,
            active.then_some(self.cursor),
            self.p,
        );
        if code && !d.text.is_empty() {
            self.doc.colors.paint(
                &self.doc,
                &self.source,
                range.start,
                &d.map,
                &self.ink,
                &mut d.styles,
            );
        }
        if d.text.is_empty() {
            d.text.push(' ')
        }
        if !self.selection.is_empty()
            && self.selection.start < range.end
            && self.selection.end > range.start
        {
            let start = d.map.partition_point(|&a| a < self.selection.start);
            let end = d
                .map
                .partition_point(|&a| a < self.selection.end)
                .min(d.text.len());
            if end > start {
                d.styles.retain(|(r, _)| r.end <= start || r.start >= end);
                d.styles.push((
                    start..end,
                    HighlightStyle {
                        background_color: Some(self.p.selected),
                        ..Default::default()
                    },
                ));
                d.styles.sort_by_key(|(r, _)| r.start)
            }
        }
        let styled = StyledText::new(d.text).with_highlights(d.styles);
        let line = Line {
            layout: styled.layout().clone(),
            range,
            map: d.map,
            cell,
        };
        let geo = self.geometry.clone();
        let cursor = self.cursor;
        let show = self.caret;
        let color = self.p.caret;
        div()
            .relative()
            .min_w(px(2.))
            .min_h(px(height))
            .text_size(px(size_px))
            .line_height(px(height))
            .child(styled)
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        if active {
                            let at = line
                                .layout
                                .position_for_index(line.index(cursor))
                                .unwrap_or_else(|| line.layout.bounds().origin);
                            let rect = Bounds::new(
                                at + point(px(0.), px((height - size_px - 2.) / 2.)),
                                size(px(3.), px(size_px + 2.)),
                            );
                            geo.caret.set(Some(rect));
                            if code {
                                geo.reveal_code(cursor, rect, w)
                            }
                            if show {
                                w.paint_quad(fill(rect, color))
                            }
                        }
                        geo.runs.borrow_mut().push(line);
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
    fn prose(&self, n: usize) -> Div {
        let mut r = self.doc.lines[n].clone();
        let raw = &self.source[r.clone()];
        let active = self.focused && r.start <= self.cursor && self.cursor <= r.end;
        let (depth, body) = paragraph::quoted(raw);
        let prefix = raw.len() - body.len();
        if let Some(q) = self.doc.listed(n)
            && (!active || self.cursor >= q.content)
        {
            if q.first {
                r.start += prefix;
                return self.guides(q.outer, self.content(n, r, active));
            }
            r.start = q.content;
            let content = self.guides(q.inner, self.line(r, 18., 27., false, false));
            return self.guides(q.outer, div().pl(px(36. * q.level as f32)).child(content));
        }
        if depth == 0 || (active && self.cursor < r.start + prefix) {
            return self.content(n, r, active);
        }
        r.start += prefix;
        self.guides(depth, self.content(n, r, active))
    }
    fn guides(&self, depth: usize, content: Div) -> Div {
        if depth == 0 {
            return content;
        }
        let count = depth.min(16);
        let color = self.p.muted;
        let guides = canvas(
            |_, _, _| (),
            move |b, _, w, _| {
                for i in 0..count {
                    let rect = Bounds::new(
                        b.origin + point(px(i as f32 * 14.), px(0.)),
                        size(px(2.), b.size.height),
                    );
                    w.paint_quad(fill(rect, color));
                }
            },
        )
        .absolute()
        .inset_0();
        div()
            .relative()
            .pl(px(count as f32 * 14.))
            .text_color(color)
            .child(guides)
            .child(content)
    }
    fn content(&self, n: usize, mut r: Range<usize>, active: bool) -> Div {
        let raw = &self.source[r.clone()];
        if let Some(c) = HEADER.captures(raw) {
            let size = [30., 26., 23., 21., 19., 18.][c[1].len() - 1];
            if !active {
                r.start += c.get(0).unwrap().end()
            }
            return self
                .line(r, size, size * 1.4, false, false)
                .font_weight(FontWeight::SEMIBOLD);
        }
        if let Some(item) = flow::Item::parse(raw) {
            let quote = self
                .doc
                .listed(n)
                .filter(|q| q.first && (!active || self.cursor >= q.content));
            let level = self.doc.list_level(n);
            let indent = px(36. * level.saturating_sub(1) as f32);
            if active && self.cursor < r.start + item.width {
                return self.line(r, 18., 27., false, false);
            }
            let marker = if let Some((_, empty)) = item.task {
                if empty { "☐" } else { "☑" }
            } else if item.marker.len() == 1 {
                "•"
            } else {
                item.marker
            };
            let task = item.task.map(|(i, empty)| (r.start + i, empty));
            let e = self.editor.clone();
            let bullet = div()
                .id(("marker", n))
                .when_some(task, move |d, (offset, check)| {
                    d.cursor_pointer()
                        .on_mouse_down(MouseButton::Left, |_, w, cx| {
                            cx.stop_propagation();
                            w.prevent_default()
                        })
                        .on_click(move |_, w, cx| {
                            e.update(cx, |editor, cx| {
                                let content = editor.value();
                                if editor.is_editable()
                                    && content
                                        .get(offset..offset + 1)
                                        .is_some_and(|s| matches!(s, " " | "x" | "X"))
                                {
                                    // A task click changes one ASCII byte. Moving the caret
                                    // into the marker would turn it into raw Markdown.
                                    let selections = editor.selections();
                                    editor.end_undo_group();
                                    editor.begin_undo_group();
                                    editor.replace_ranges(
                                        [(offset..offset + 1, if check { "x" } else { " " })],
                                        w,
                                        cx,
                                    );
                                    editor.set_selections(selections, cx);
                                    editor.end_undo_group()
                                }
                            })
                        })
                })
                .w(px(36.))
                .flex_shrink_0()
                .text_color(self.p.muted)
                .text_size(px(18.))
                .line_height(px(27.))
                .child(marker.to_owned());
            r.start = quote.map_or(r.start + item.width, |q| q.content);
            let body = self.guides(
                quote.map_or(0, |q| q.inner),
                self.line(r, 18., 27., false, false),
            );

            return h_flex()
                .items_start()
                .pl(indent)
                .child(bullet)
                .child(div().flex_1().min_w_0().child(body));
        }
        if let Some(item) = self.doc.parent(&self.source, n)
            && (!active || self.cursor >= r.start + item.column)
        {
            r.start += item.column;
            return div()
                .pl(px(36. * self.doc.list_level(n).max(1) as f32))
                .child(self.line(r, 18., 27., false, false));
        }
        self.line(r, 18., 27., false, false)
    }
    fn indent_block(&self, wrap: Div, n: usize, gap: f32) -> Div {
        let depth = self.doc.list_level(n);
        if depth == 0 {
            return wrap;
        }
        let left = 32. + 36. * depth as f32;
        let mut out = wrap.pl(px(left));
        if let Some(item) = flow::Item::parse(&self.source[self.doc.lines[n].clone()]) {
            let mark = if item.marker.len() == 1 {
                "•"
            } else {
                item.marker
            };
            out = out.relative().child(
                div()
                    .absolute()
                    .left(px(left - 36.))
                    .top(px(gap))
                    .text_size(px(18.))
                    .line_height(px(27.))
                    .text_color(self.p.muted)
                    .child(mark.to_owned()),
            );
        }
        out
    }
    fn block(&self, index: usize) -> AnyElement {
        let p = self.p;
        let b = &self.doc.blocks[index];
        let before = index.checked_sub(1).map(|i| &self.doc.blocks[i]);
        let gap = match before {
            None => 22.,
            Some(_)
                if self
                    .doc
                    .pending(b.start())
                    .is_some_and(|r| r.start != b.start()) =>
            {
                0.
            }
            Some(_) if matches!(b,Block::Line(n) if self.doc.beside_fence(*n)) => 0.,
            Some(prev) if prev.end() < b.start() => 24.,
            Some(Block::Line(n)) if self.doc.lines[*n].is_empty() => 0.,
            Some(Block::Line(_)) if matches!(b, Block::Line(_)) => 0.,
            _ => 8.,
        };
        let mut wrap = v_flex()
            .w_full()
            .px(px(32.))
            .pt(px(gap))
            .when(index + 1 == self.doc.blocks.len(), |d| d.pb(px(80.)));
        match b {
            Block::Line(n) if self.doc.pending(*n).is_some() => {
                let r = self.doc.pending(*n).unwrap();
                let line = self
                    .line(self.doc.lines[*n].clone(), 15., 23., false, true)
                    .font(self.font.clone());
                wrap = wrap.child(
                    div()
                        .pl_3()
                        .when(*n == r.start, |d| d.pt_2())
                        .when(n + 1 == r.end, |d| d.pb_2())
                        .child(line),
                )
            }
            Block::Line(n) if self.doc.beside_fence(*n) => {
                wrap = wrap.child(self.line(self.doc.lines[*n].clone(), 18., 24., false, false))
            }
            Block::Line(n) => wrap = wrap.child(self.prose(*n)),
            Block::Equation { lines, token } => {
                wrap = self.indent_block(wrap, lines.start, gap);
                wrap = wrap.child(self.display_math(index, lines.clone(), *token))
            }
            Block::Code(lines) => {
                let outside = self.geometry.outside.get().filter(|edge| {
                    edge.at == self.cursor
                        && (if edge.before {
                            lines.start == 0
                        } else {
                            lines.end == self.doc.lines.len()
                        })
                });
                if let Some(edge) = outside.filter(|e| e.before) {
                    wrap = wrap.child(
                        self.line(edge.at..edge.at, 18., 27., false, false)
                            .mb(px(24.)),
                    )
                }
                let scroll = self
                    .geometry
                    .horizontal
                    .borrow_mut()
                    .entry(index)
                    .or_default()
                    .clone();
                let fence = |n: usize| {
                    self.line(self.doc.lines[n].clone(), 15., 23., false, true)
                        .ml(px(40.))
                        .text_color(p.editor)
                };
                let mut numbers = v_flex()
                    .flex_shrink_0()
                    .w(px(40.))
                    .text_size(px(12.))
                    .line_height(px(23.))
                    .text_color(p.muted);
                let mut body = v_flex()
                    .id(("code", index))
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scroll()
                    .track_scroll(&scroll);
                for n in lines.start + 1..lines.end - 1 {
                    numbers = numbers.child(div().h(px(23.)).child((n - lines.start).to_string()));
                    body = body.child(
                        self.line(self.doc.lines[n].clone(), 15., 23., false, true)
                            .whitespace_nowrap()
                            .pr(px(4.))
                            .flex_shrink_0()
                            .self_start()
                            .text_color(p.editor),
                    );
                }
                let footer = h_flex()
                    .w_full()
                    .items_center()
                    .child(fence(lines.end - 1))
                    .child(code::bar(index, scroll));
                wrap = wrap.child(
                    v_flex()
                        .w_full()
                        .px_3()
                        .py_2()
                        .bg(p.code)
                        .rounded_md()
                        .font(self.font.clone())
                        .child(fence(lines.start))
                        .child(h_flex().w_full().items_start().child(numbers).child(body))
                        .child(footer),
                );
                if let Some(edge) = outside.filter(|e| !e.before) {
                    wrap = wrap.child(
                        self.line(edge.at..edge.at, 18., 27., false, false)
                            .mt(px(24.)),
                    )
                }
            }
            Block::Table { cells, lines } => {
                wrap = self.indent_block(wrap, lines.start, gap);
                let align =
                    grid::Alignment::row(&self.source[self.doc.lines[lines.start + 1].clone()]);
                let target = self
                    .cell
                    .filter(|_| self.focused && self.editable)
                    .and_then(|at| {
                        grid::Target::new(
                            self.tab,
                            self.editor.entity_id(),
                            self.revision,
                            cells,
                            at,
                        )
                    });
                if index == 0 {
                    wrap = wrap.pt(px(26.))
                }
                let width = cells.iter().map(Vec::len).max().unwrap_or(1);
                let mut table = v_flex()
                    .min_w(px(width as f32 * 104.))
                    .w_full()
                    .border_l_1()
                    .border_t_1()
                    .border_color(p.line);
                for (y, row) in cells.iter().enumerate() {
                    let mut horizontal = h_flex()
                        .items_stretch()
                        .when(y == 0, |d| d.bg(p.code).font_weight(FontWeight::SEMIBOLD));
                    for col in 0..width {
                        let mut cell = div()
                            .flex_1()
                            .min_w_0()
                            .px_2()
                            .py_1()
                            .border_r_1()
                            .border_b_1()
                            .border_color(p.line);
                        if let Some(r) = row.get(col) {
                            cell = match align.get(col) {
                                Some(grid::Alignment::Right) => cell.flex().flex_col().items_end(),
                                Some(grid::Alignment::Center) => {
                                    cell.flex().flex_col().items_center()
                                }
                                _ => cell,
                            };
                            if self.focused && self.cell.is_some_and(|a| a >= r.start && a <= r.end)
                            {
                                cell = cell.bg(p.raised).border_color(p.accent)
                            }
                            cell = cell.child(
                                if self.images.is_empty() {
                                    self.line(r.clone(), 17., 27., true, false)
                                } else {
                                    let mut content = self.clone();
                                    content.width = (self.width / width as f32).max(104.) - 19.;
                                    content.line(r.clone(), 17., 27., true, false)
                                }
                                .max_w_full(),
                            );
                        }
                        if self.destination.is_some_and(|(b, column, n)| {
                            b == index && n == if column { col } else { y }
                        }) {
                            cell = cell.bg(p.selected)
                        }
                        horizontal = horizontal.child(cell)
                    }
                    let hit = self.geometry.cells.clone();
                    table = table.child(horizontal.on_children_prepainted(move |boxes, _, _| {
                        hit.borrow_mut().extend(boxes.into_iter().enumerate().map(
                            |(col, bounds)| grid::Hit {
                                block: index,
                                row: y,
                                col,
                                bounds,
                            },
                        ))
                    }))
                }
                let scroll = self
                    .geometry
                    .horizontal
                    .borrow_mut()
                    .entry(index)
                    .or_default()
                    .clone();
                wrap = wrap.child(
                    div()
                        .w_full()
                        .relative()
                        .child(
                            div()
                                .id(("sheet", index))
                                .track_scroll(&scroll)
                                .overflow_x_scroll()
                                .w_full()
                                .child(table),
                        )
                        .child(gpui_component::scroll::Scrollbar::horizontal(&scroll))
                        .when_some(target, |d, t| {
                            let alignment = self
                                .cell
                                .and_then(|at| grid::address(cells, at))
                                .and_then(|(_, c)| align.get(c))
                                .copied()
                                .unwrap_or_default();
                            d.child(t.bar(p, self.owner.clone(), alignment))
                        }),
                )
            }
        }
        wrap.into_any_element()
    }
}

impl Workspace {
    pub fn instant_surface(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let tab = &self.tabs[i];
        let page = tab.markdown.as_ref().unwrap();
        let editor = tab.editor.read(cx);
        let geometry = page.geometry.clone();
        geometry.runs.borrow_mut().clear();
        geometry.cells.borrow_mut().clear();
        geometry.formulas.borrow_mut().clear();
        geometry.pictures.borrow_mut().clear();
        geometry.caret.set(None);
        if geometry
            .outside
            .get()
            .is_some_and(|edge| edge.at != editor.cursor() || !editor.selected_range().is_empty())
        {
            geometry.outside.set(None);
        }
        geometry.set_separator(&page.doc, &page.text, editor.cursor());
        let surface = Surface {
            p: self.p,
            ink: cx.global::<ink::Colors>().0.clone(),
            source: page.text.clone(),
            doc: page.doc.clone(),
            geometry,
            cursor: editor.cursor(),
            destination: page.destination(),
            selection: editor.selected_range(),
            focused: page.focused,
            caret: page.show_caret && editor.is_editable() && editor.selected_range().is_empty(),
            cell: page.cell,
            font: self.editor_font.clone(),
            editor: tab.editor.clone(),
            revision: tab.revision,
            tab: i,
            owner: cx.weak_entity(),
            epoch: page.epoch.clone(),
            edited: page.edited,
            previews: vec![],
            path: Rc::new(tab.doc.path.clone()),
            images: vec![],
            editable: editor.is_editable(),
            width: (f32::from(page.list.viewport_bounds().size.width) - 64.).max(0.),
        };
        let state = page.list.clone();
        let t = tab.editor.clone();
        v_flex()
            .relative()
            .size_full()
            .overflow_hidden()
            .text_color(self.p.ink)
            .child(
                // Keep the input handler and undo state mounted while rendering blocks.
                div()
                    .w_full()
                    .h(px(0.))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        Editor::new(&t)
                            .readonly(t.read(cx).presentation().is_readonly())
                            .h(px(240.))
                            .appearance(false)
                            .bordered(false)
                            .aria_label("Markdown 即时编辑"),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .cursor_text()
                    .id(("markdown-body", i))
                    .on_hover(cx.listener(move |this, hover: &bool, _, cx| {
                        if !*hover {
                            this.hide_note(i, cx)
                        }
                    }))
                    .on_scroll(cx.listener(move |this, _, _, cx| this.hide_note(i, cx)))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |ws, e, w, cx| ws.auto_start(Key::Source(i), e, w, cx)),
                    )
                    .capture_any_mouse_down(
                        cx.listener(move |this, e, w, cx| this.pan_press(Key::Source(i), e, w, cx)),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                            if !this.marking_document(Key::Source(i))
                                && this.tabs[i].editor.read(cx).is_editable()
                                && this.tabs[i]
                                    .markdown
                                    .as_mut()
                                    .is_some_and(|p| p.begin_line(e.position))
                            {
                                w.prevent_default();
                                cx.stop_propagation();
                                return;
                            }
                            if e.modifiers == Modifiers::control()
                                && this.open_markdown_link(i, e.position, w, cx)
                            {
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            let t = &mut this.tabs[i];
                            let Some(page) = &mut t.markdown else { return };
                            page.note = None;
                            if !e.modifiers.shift
                                && let Some(hit) = page.math_hit(e.position)
                            {
                                t.sequence.stop(&t.editor, cx);
                                if page.edit_math(hit, e.modifiers.control, &t.editor, w, cx) {
                                    this.markdown_caret(i, w, cx);
                                }
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            let Some((pos, cell)) = page.geometry.nearest(e.position) else {
                                return;
                            };
                            t.sequence.stop(&t.editor, cx);
                            page.cell = cell.then_some(pos);
                            page.grid_x.set(None);
                            page.grid_entry.set(None);
                            let mut anchor = if e.modifiers.shift {
                                let editor = t.editor.read(cx);
                                let range = editor.selected_range();
                                let start = if editor.cursor() == range.start {
                                    range.end
                                } else {
                                    range.start
                                };
                                if cell
                                    && page.bridge(start, pos).is_none()
                                    && !page
                                        .doc
                                        .table(pos)
                                        .is_some_and(|rows| grid::address(rows, start).is_some())
                                {
                                    pos
                                } else {
                                    start
                                }
                            } else {
                                pos
                            };
                            let mut end = pos;
                            if e.click_count > 1 {
                                let line = page
                                    .doc
                                    .table(pos)
                                    .and_then(|rows| {
                                        rows.iter()
                                            .flatten()
                                            .find(|r| r.start <= pos && pos <= r.end)
                                    })
                                    .unwrap_or(&page.doc.lines[page.doc.line_at(pos)]);
                                if e.click_count >= 3 {
                                    anchor = line.start;
                                    end = line.end
                                } else {
                                    use unicode_segmentation::UnicodeSegmentation;
                                    if let Some((start, word)) = page.text[line.clone()]
                                        .split_word_bound_indices()
                                        .find(|(a, s)| line.start + a + s.len() > pos)
                                    {
                                        anchor = line.start + start;
                                        end = anchor + word.len()
                                    }
                                }
                            }
                            page.drag = Some(anchor);
                            page.focused = true;
                            w.prevent_default();
                            cx.stop_propagation();
                            page.select(&t.editor, anchor, end, w, cx);
                            this.markdown_caret(i, w, cx);
                            cx.notify()
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, w, cx| {
                        if !e.dragging() {
                            this.hover_note(i, e.position, false, cx);
                            return;
                        }
                        if this.move_table(i, e.position, cx) {
                            return;
                        }
                        let t = &mut this.tabs[i];
                        let Some(page) = &mut t.markdown else { return };
                        if let Some(anchor) = page.drag
                            && let Some((pos, _)) = page.geometry.nearest(e.position)
                        {
                            if let Some(cells) = page.doc.table(anchor) {
                                if cells.iter().any(|r| r.len() != cells[0].len())
                                    || (grid::address(cells, pos).is_none()
                                        && page.bridge(anchor, pos).is_none())
                                {
                                    return;
                                }
                            } else if page.doc.table(pos).is_some()
                                && page.bridge(anchor, pos).is_none()
                            {
                                return;
                            }
                            page.select(&t.editor, anchor, pos, w, cx);
                            cx.notify()
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                            this.drop_table(i, e.position, w, cx)
                        }),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, _| {
                            if let Some(page) = &mut this.tabs[i].markdown {
                                page.drag = None;
                                page.moving = None
                            }
                        }),
                    )
                    .child(
                        list(state.clone(), move |idx, w, cx| {
                            surface.render_with_images(idx, w, cx)
                        })
                        .size_full(),
                    ),
            )
            .when_some(page.moving.as_ref().and_then(|d| d.marker), |d, (_, y)| {
                d.child(
                    div()
                        .absolute()
                        .top(y)
                        .left(px(32.))
                        .right(px(32.))
                        .h(px(2.))
                        .bg(self.p.accent),
                )
            })
            .child(gpui_component::scroll::Scrollbar::vertical(&state))
            .children(page.note.as_ref().and_then(|n| n.popup(self.p, &state)))
    }
}
