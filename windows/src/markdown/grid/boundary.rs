//! A prose/table selection has a linear anchor and head in the document,
//! but a partial grid edit must leave its delimiters and separators intact.
use super::*;

pub(super) struct Boundary<'a> {
    before: Option<Range<usize>>,
    after: Option<Range<usize>>,
    table: range::Span<'a>,
    lines: Range<usize>,
    doc: &'a Document,
}

fn neighboring_line(
    doc: &Document,
    text: &str,
    lines: &Range<usize>,
    before: bool,
) -> Option<usize> {
    let mut n = if before {
        lines.start.checked_sub(1)?
    } else {
        lines.end
    };
    loop {
        let line = doc.lines.get(n)?;
        if !text[line.clone()].trim().is_empty() {
            return matches!(doc.block(n), Some(Block::Line(_))).then_some(n);
        }
        n = n.checked_add_signed(if before { -1 } else { 1 })?;
    }
}

impl<'a> Boundary<'a> {
    pub(super) fn new(doc: &'a Document, text: &str, sel: Range<usize>) -> Option<Self> {
        if sel.is_empty() {
            return None;
        }
        let a = doc.line_at(sel.start);
        let b = doc.line_at(sel.end);
        if a == b {
            return None;
        }
        let start = doc.blocks.partition_point(|v| v.end() <= a);
        let mut tables = doc.blocks[start..]
            .iter()
            .take_while(|v| v.start() <= b)
            .filter(|v| !matches!(v, Block::Line(_)));
        let Block::Table { lines, cells } = tables.next()? else {
            return None;
        };
        if tables.next().is_some() || (a >= lines.start && b < lines.end) {
            return None;
        }
        let before = if a < lines.start {
            let first = neighboring_line(doc, text, lines, true)?;
            if first < a || !matches!(doc.block(a), Some(Block::Line(_))) {
                return None;
            }
            Some(sel.start.max(doc.start_of_content(text, a))..doc.lines[first].end)
        } else {
            None
        };
        let after = if b >= lines.end {
            let last = neighboring_line(doc, text, lines, false)?;
            if last > b || !matches!(doc.block(b), Some(Block::Line(_))) {
                return None;
            }
            let from = doc.start_of_content(text, last);
            Some(from..sel.end.max(from))
        } else {
            None
        };
        let left = if before.is_some() {
            cells.first()?.first()?.start
        } else {
            sel.start
        };
        let right = if after.is_some() {
            cells.last()?.last()?.end
        } else {
            sel.end
        };
        Some(Self {
            before,
            after,
            table: range::Span::new(doc, left..right)?,
            lines: lines.clone(),
            doc,
        })
    }
    pub(super) fn copy(&self, text: &str) -> String {
        let (fields, _) = self.table.copy(text);
        let mut parts = Vec::with_capacity(3);
        if let Some(r) = &self.before {
            parts.push(text[r.clone()].replace('\n', "\r\n"))
        }
        parts.push(fields);
        if let Some(r) = &self.after {
            parts.push(text[r.clone()].replace('\n', "\r\n"))
        }
        parts.join("\r\n")
    }
    pub(super) fn replace(&self, text: &str, value: &str) -> Option<Edit> {
        let doc = self.doc;
        if let Some(r) = &self.before {
            let value = value.replace("\r\n", "\n").replace('\r', "\n");
            if let Some(end) = &self.after {
                return Some(change(r.start..end.end, value));
            }
            let op = self.table.replace(text, "", None)?;
            let mut retained = r.end;
            let line = doc.line_at(r.start);
            // Only consume the usual single separator if the entire paragraph
            // was removed. Keep intentional extra blank lines and list markers.
            if value.is_empty()
                && r.start == doc.lines[line].start
                && (line == 0 || doc.lines[line - 1].is_empty())
                && self.lines.start >= 2
                && doc.lines[self.lines.start - 1].is_empty()
                && doc.lines[self.lines.start - 2].end == r.end
            {
                retained = op.range.start;
            }
            let caret = r.start + value.len();
            let mut out = value;
            out.push_str(text.get(retained..op.range.start)?);
            out.push_str(&op.text);
            return Some(Edit {
                range: r.start..op.range.end,
                text: out,
                at: caret,
                cell: false,
            });
        }
        let r = self.after.as_ref()?;
        let mut op = self.table.replace(text, &range::paste_text(value), None)?;
        op.text.push_str(text.get(op.range.end..r.start)?);
        let line = doc.line_at(r.end);
        let nested = self.doc.start_of_content(text, doc.line_at(r.start))
            != self.doc.lines[doc.line_at(r.start)].start;
        op.range.end = if !nested
            && r.end == doc.lines[line].end
            && doc.lines.get(line + 1).is_some_and(Range::is_empty)
            && let Some(next) = doc.lines.get(line + 2)
        {
            next.start
        } else {
            r.end
        };
        Some(op)
    }
}

pub(super) fn prose_edge(
    doc: &Document,
    text: &str,
    lines: &Range<usize>,
    before: bool,
) -> Option<usize> {
    let n = neighboring_line(doc, text, lines, before)?;
    Some(if before {
        doc.lines[n].end
    } else {
        doc.start_of_content(text, n)
    })
}

impl Page {
    pub(in crate::markdown) fn bridge(&self, anchor: usize, head: usize) -> Option<usize> {
        let sel = anchor.min(head)..anchor.max(head);
        let boundary = Boundary::new(&self.doc, &self.text, sel)?;
        if self.doc.table(head).is_some() {
            return Some(head);
        }
        if self.doc.table(anchor).is_some() {
            return Some(anchor);
        }
        let fields = self.doc.table(self.doc.lines[boundary.lines.start].start)?;
        if head < anchor {
            Some(fields.first()?.first()?.start)
        } else {
            Some(fields.last()?.last()?.end)
        }
    }

    // Horizontal movement crosses cell borders, never the alignment row
    // or a literal delimiter. Shift+Up/Down keeps the visible text column.
    pub(in crate::markdown) fn boundary_key(
        &mut self,
        editor: &Entity<EditorState>,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        let e = editor.read(cx);
        let at = e.cursor();
        let sel = e.selected_range();
        let anchor = if at == sel.start { sel.end } else { sel.start };
        let m = key.modifiers;
        let k = key.key.as_str();
        let vertical = matches!(k, "up" | "down") && m == Modifiers::shift();
        if !vertical && !matches!(k, "shift" | "control" | "ctrl") && !(m.control && k == "c") {
            self.grid_x.set(None);
            self.grid_entry.set(None);
        }
        if self.cell.is_none() && (!m.shift || !matches!(k, "up" | "down" | "left" | "right")) {
            return false;
        }
        let n = self.doc.line_at(at);

        let mixed = self
            .cell
            .and_then(|_| Boundary::new(&self.doc, &self.text, sel.clone()));
        if let Some(combined) = &mixed {
            let value = if m.control && !m.alt && !m.shift && matches!(k, "c" | "x") {
                if !write_plain(w, &combined.copy(&self.text)) || k == "c" {
                    return true;
                }
                Some(String::new())
            } else if (m.control && !m.alt && !m.shift && k == "v")
                || (m.shift && !m.alt && !m.control && k == "insert")
            {
                let Some(s) = clipboard::read_text(cx) else {
                    return true;
                };
                Some(s)
            } else if !m.modified() && matches!(k, "backspace" | "delete") {
                Some(String::new())
            } else {
                None
            };
            if let Some(value) = value {
                if let Some(op) = combined.replace(&self.text, &value) {
                    self.cell = op.cell.then_some(op.at);
                    edit(editor, op, w, cx);
                }
                return true;
            }
            if m.control && !m.alt && matches!(k, "b" | "i" | "u") {
                return true;
            }
            if !m.modified() && matches!(k, "escape" | "left" | "up" | "right" | "down") {
                let head = match k {
                    "escape" => at,
                    "left" | "up" => sel.start,
                    _ => sel.end,
                };
                self.cell = self.doc.table(head).map(|_| head);
                self.select(editor, head, head, w, cx);
                return true;
            }
            if m.control && !m.shift && k == "a" {
                let pos = self.cell.unwrap();
                if let Some(cell) = self.doc.table(pos).and_then(|rows| {
                    rows.iter()
                        .flatten()
                        .find(|r| r.start <= pos && pos <= r.end)
                }) {
                    self.select(editor, cell.start, cell.end, w, cx)
                }
                return true;
            }
            if matches!(k, "tab" | "enter") {
                return true;
            }
        }
        if !m.shift
            || m.alt
            || !matches!(k, "left" | "right" | "up" | "down")
            || !matches!(self.doc.block(n), Some(Block::Line(_)))
        {
            return false;
        }
        let back = matches!(k, "left" | "up");
        if m.control && matches!(k, "up" | "down") {
            return false;
        }
        if vertical && let Some(offset) = self.next_visual_line(at, back) {
            if mixed.is_none() {
                return false;
            }
            self.select(editor, anchor, offset, w, cx);
            return true;
        }
        let row = self.doc.lines[n].clone();
        let left = self.doc.start_of_content(&self.text, n);
        if !vertical && (if back { at > left } else { at < row.end }) {
            if mixed.is_none() {
                return false;
            }
            let next = left
                + step(
                    &self.text[left..row.end],
                    at.saturating_sub(left),
                    back,
                    m.control,
                );
            self.select(editor, anchor, next, w, cx);
            return true;
        }
        let mut next = n;
        while let Some(idx) = next.checked_add_signed(if back { -1 } else { 1 }) {
            next = idx;
            if idx >= self.doc.lines.len() {
                break;
            }
            if self.text[self.doc.lines[idx].clone()].trim().is_empty() {
                continue;
            }
            let pos = match self.doc.block(idx) {
                Some(Block::Table { cells, .. }) => {
                    let Some(cell) = (if back {
                        cells.last().and_then(|r| r.last())
                    } else {
                        cells.first().and_then(|r| r.first())
                    }) else {
                        return true;
                    };
                    if let Some(range) = &mixed
                        && !range.lines.contains(&idx)
                    {
                        return true;
                    }
                    if vertical {
                        if mixed.is_none() {
                            self.grid_entry.set(Some(at));
                        }
                        if (cell.start..=cell.end).contains(&anchor) {
                            anchor
                        } else {
                            self.vertical_entry(at, cell, back).unwrap_or(cell.start)
                        }
                    } else if back && mixed.is_some() {
                        cell.end
                    } else {
                        // Starting backwards from prose includes the whole last field.
                        cell.start
                    }
                }
                Some(Block::Line(_)) if mixed.is_some() => {
                    let line = self.doc.lines[idx].clone();
                    if vertical {
                        self.vertical_entry(at, &line, back)
                            .unwrap_or(line.start)
                            .max(self.doc.start_of_content(&self.text, idx))
                    } else if back {
                        line.end
                    } else {
                        self.doc.start_of_content(&self.text, idx)
                    }
                }
                _ => return mixed.is_some(),
            };
            self.select(editor, anchor, pos, w, cx);
            return true;
        }
        let handled = mixed.is_some();
        if handled && vertical {
            self.select(editor, anchor, if back { left } else { row.end }, w, cx)
        }
        handled
    }
    // Retain the original horizontal coordinate across wrapped lines, short
    // paragraphs and cells in different columns.
    pub(super) fn next_visual_line(&self, at: usize, back: bool) -> Option<usize> {
        let lines = self.geometry.runs.borrow();
        let current = lines
            .iter()
            .find(|l| l.range.start <= at && at <= l.range.end)?;
        let point_at = current.layout.position_for_index(current.index(at))?;
        let x = self.grid_x.get().unwrap_or(point_at.x);
        self.grid_x.set(Some(x));
        let y = point_at.y + current.layout.line_height() * if back { -0.5 } else { 1.5 };
        let bounds = current.layout.bounds();
        (y > bounds.top() && y < bounds.bottom()).then(|| current.offset(point(x, y)))
    }
    pub(super) fn vertical_entry(
        &self,
        at: usize,
        cell: &Range<usize>,
        back: bool,
    ) -> Option<usize> {
        let lines = self.geometry.runs.borrow();
        let x = self.grid_x.get().or_else(|| {
            let current = lines
                .iter()
                .find(|l| l.range.start <= at && at <= l.range.end)?;
            current
                .layout
                .position_for_index(current.index(at))
                .map(|p| p.x)
        })?;
        self.grid_x.set(Some(x));
        let line = lines
            .iter()
            .find(|l| l.range.start >= cell.start && l.range.end <= cell.end)?;
        let b = line.layout.bounds();
        let half = line.layout.line_height() * 0.5;
        Some(line.offset(point(
            x,
            if back {
                b.bottom() - half
            } else {
                b.top() + half
            },
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const SOURCE: &str = "Intro\n\n| Head1 | Head2 | Head3 |\n| --- | --- | --- |\n| Golf seven | Hotel eight | India nine |\n\nEnd";
    fn check(text: &str, r: Range<usize>, copy: &str, insert: &str, expected: &str) {
        let doc = Document::parse(text);
        let b = Boundary::new(&doc, text, r).unwrap();
        assert_eq!(b.copy(text), copy);
        let op = b.replace(text, insert).unwrap();
        let mut result = text.to_owned();
        result.replace_range(op.range, &op.text);
        assert_eq!(result, expected);
        assert!(result.is_char_boundary(op.at));
    }
    #[::core::prelude::v1::test]
    fn mixed_text_preserves_grid_and_adjacent_paragraph() {
        let s = SOURCE;
        check(
            s,
            4..s.find("Head2").unwrap() + 1,
            "o\r\nHead1\tH",
            "",
            "Intr\n\n|  | ead2 | Head3 |\n| --- | --- | --- |\n| Golf seven | Hotel eight | India nine |\n\nEnd",
        );
        check(
            s,
            4..10,
            "o\r\nH",
            "甲\r\n乙",
            &s.replace("Intro", "Intr甲\n乙").replace("Head1", "ead1"),
        );
        check(
            s,
            s.find(" nine").unwrap()..s.len() - 2,
            " nine\r\nE",
            "X",
            &s.replace("India nine", "IndiaX").replace("End", "nd"),
        );
        check(
            s,
            s.find("eight").unwrap()..s.len() - 2,
            "eight\tIndia nine\r\nE",
            "",
            &s.replace("Hotel eight | India nine", "Hotel  | ")
                .replace("End", "nd"),
        );
        check(
            s,
            4..s.len() - 2,
            "o\r\nHead1\tHead2\tHead3\r\nGolf seven\tHotel eight\tIndia nine\r\nE",
            "X",
            "IntrXnd",
        );
    }
    #[::core::prelude::v1::test]
    fn preserves_list_prefix_and_extra_separator() {
        let s = format!("- {SOURCE}");
        check(
            &s,
            0..12,
            "Intro\r\nH",
            "X",
            &s.replace("Intro", "X").replace("Head1", "ead1"),
        );
        let s = SOURCE.replace("Intro\n\n", "Intro\n\n\n");
        check(
            &s,
            0..11,
            "Intro\r\nH",
            "",
            &s.replace("Intro", "").replace("Head1", "ead1"),
        );
        let s = format!("First\n\n{SOURCE}\n\nNext\n\nLast");
        check(
            &s,
            s.find("nine").unwrap() + 3..s.find("Next").unwrap() + 4,
            "e\r\nEnd\r\n\r\nNext",
            "",
            &s.replace("nine |\n\nEnd\n\nNext", "nin |"),
        );
    }
}
