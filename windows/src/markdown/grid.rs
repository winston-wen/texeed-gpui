//! Grid navigation and edits keep the document as the sole undo history.
//! A move preserves the original spelling of each cell and the alignment row.
use super::edit::{Edit, change, edit};
use super::*;

mod boundary;
mod drag;
mod html;
mod range;
mod structure;
pub(super) use drag::{Drag, Hit};
mod clipboard;
mod tools;
mod transfer;
pub(super) use clipboard::{has_table, read_item};
pub(super) fn html_fragment(w: &Window) -> Option<String> {
    clipboard::read_html(w)
}
pub(super) use structure::{Action, Alignment, address, restructure};
pub(crate) use tools::Target;
pub(super) use transfer::paste;

/// Keep literal separators in the active cell. An escaped separator stays escaped.
pub(crate) fn cell_input(s: &str, prefix: &str) -> String {
    let mut odd = prefix.bytes().rev().take_while(|&b| b == b'\\').count() % 2 != 0;
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if matches!(c, '\r' | '\n') {
            continue;
        }
        if c == '|' && !odd {
            out.push('\\')
        }
        out.push(c);
        odd = c == '\\' && !odd;
    }
    out
}

impl Page {
    pub(super) fn apply_structure(
        &mut self,
        editor: &Entity<EditorState>,
        at: usize,
        action: Action,
        first: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        let e = editor.read(cx);
        if !e.is_editable() {
            return false;
        }
        let Some(mut op) = restructure(&self.doc, &self.text, at, action) else {
            return false;
        };
        let mut dest = op.at..op.at;
        if op.cell && first {
            let rel = op.at - op.range.start;
            let line = op.text[..rel].rfind('\n').map_or(0, |i| i + 1);
            dest.start = op.range.start + line + 2;
            dest.end = dest.start;
        } else if matches!(action, Action::Row(_) | Action::Col(_))
            && let Some(cells) = self.doc.table(at)
            && let Some((r, c)) = address(cells, at)
        {
            let old = &cells[r][c];
            let sel = e.selected_range();
            if old.start <= sel.start && sel.end <= old.end {
                dest = op.at + (sel.start - old.start)..op.at + (sel.end - old.start);
            }
        }
        self.cell = op.cell.then_some(dest.start);
        self.focused = true;
        self.drag = None;
        let same = self.text[op.range.clone()] == op.text;
        op.at = dest.start;
        if !same {
            edit(editor, op, w, cx)
        }
        self.select(editor, dest.start, dest.end, w, cx);
        true
    }
    pub(super) fn grid_key(
        &mut self,
        editor: &Entity<EditorState>,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        let e = editor.read(cx);
        let at = e.cursor();
        let sel = e.selected_range();
        let Some(Block::Table { lines, cells }) = self.doc.block(self.doc.line_at(at)) else {
            return false;
        };
        let ranges = cells.iter().flatten().collect::<Vec<_>>();
        let Some(idx) = ranges.iter().position(|r| r.start <= at && at <= r.end) else {
            return false;
        };
        let cell = ranges[idx];
        let multiple = sel.start < cell.start || sel.end > cell.end;
        let m = key.modifiers;
        let k = key.key.as_str();
        let span = || range::Span::new(&self.doc, sel.clone());
        let anchor = if at == sel.start { sel.end } else { sel.start };
        if m.control && m.alt && !m.shift && matches!(k, "left" | "right") {
            let backwards = k == "left";
            let edge = if backwards { sel.start } else { sel.end };
            if let Some(index) = ranges.iter().position(|f| f.start <= edge && edge <= f.end)
                && (backwards || !multiple || edge != ranges[index].start)
                && let Some(next) = index
                    .checked_add_signed(if backwards { -1 } else { 1 })
                    .and_then(|i| ranges.get(i))
            {
                let head = if backwards { next.end } else { next.start };
                self.cell = Some(head);
                self.select(editor, head, head, w, cx);
            }
            return true;
        }
        if m.shift && !m.alt && matches!(k, "left" | "right" | "up" | "down") {
            let back = matches!(k, "left" | "up");
            let vertical = matches!(k, "up" | "down");
            let mut head = at;
            if vertical && let Some(next) = self.next_visual_line(at, back) {
                head = next;
            } else if !vertical && (if back { at > cell.start } else { at < cell.end }) {
                head = cell.start + step(&self.text[cell.clone()], at - cell.start, back, m.control)
            } else if let Some(next) = idx
                .checked_add_signed(if back { -1 } else { 1 })
                .and_then(|i| ranges.get(i))
            {
                head = if back { next.end } else { next.start };
                if vertical {
                    head = self.vertical_entry(at, next, back).unwrap_or(head)
                }
            } else if let Some(edge) = boundary::prose_edge(&self.doc, &self.text, lines, back) {
                let returning = if back {
                    anchor < self.doc.lines[lines.start].start
                } else {
                    anchor > self.doc.lines[lines.end - 1].end
                };
                head = if vertical && returning {
                    self.grid_entry.get().unwrap_or(edge)
                } else if vertical {
                    let i = self.doc.line_at(edge);
                    self.vertical_entry(at, &self.doc.lines[i], back)
                        .unwrap_or(edge)
                        .max(self.doc.start_of_content(&self.text, i))
                } else {
                    edge
                };
            }
            self.cell = Some(head);
            self.select(editor, anchor, head, w, cx);
            return true;
        }
        if multiple && !m.modified() && matches!(k, "left" | "up" | "down" | "right") {
            let head = if matches!(k, "left" | "up") {
                sel.start
            } else {
                sel.end
            };
            self.cell = Some(head);
            self.select(editor, head, head, w, cx);
            return true;
        }
        if m.control && !m.shift && !m.alt && matches!(k, "b" | "i" | "u") {
            if let Some((op, end)) = span().and_then(|s| s.style(&self.text, k)) {
                let start = op.at;
                edit(editor, op, w, cx);
                let (a, b) = if at < anchor {
                    (end, start)
                } else {
                    (start, end)
                };
                self.select(editor, a, b, w, cx);
                // The validated endpoint belongs to the replacement table.
                // The previous cell bounds may already end before it.
                self.cell = Some(b);
            }
            return true;
        }
        if multiple && m.control && !m.alt && !m.shift && matches!(k, "x" | "c") {
            if let Some(span) = span() {
                let (plain, h) = span.copy(&self.text);
                if clipboard::write(w, &plain, false, h.as_deref()).is_some()
                    && k == "x"
                    && let Some(op) = span.replace(&self.text, "", None)
                {
                    self.cell = Some(op.at);
                    edit(editor, op, w, cx)
                }
            }
            return true;
        }
        if multiple && !m.alt && !m.shift && matches!(k, "delete" | "backspace") {
            if let Some(op) = span().and_then(|s| s.replace(&self.text, "", None)) {
                self.cell = Some(op.at);
                edit(editor, op, w, cx)
            }
            return true;
        }
        if (m.control && !m.shift && !m.alt && k == "v")
            || (m.shift && !m.control && !m.alt && k == "insert")
        {
            let grid = clipboard::read_html(w).and_then(|s| html::parse(&s));
            let raw = clipboard::read_text(cx);
            if (raw.is_some() || grid.is_some())
                && let Some(span) = span()
            {
                let value = range::paste_text(raw.as_deref().unwrap_or_default());
                if let Some(op) = span.replace(&self.text, &value, grid.as_deref()) {
                    self.cell = Some(op.at);
                    edit(editor, op, w, cx)
                }
            }
            return true;
        }
        if multiple && m.shift && k == "enter" {
            if let Some(op) = span().and_then(|s| s.replace(&self.text, "<br />", None)) {
                self.cell = Some(op.at);
                edit(editor, op, w, cx)
            }
            return true;
        }
        let action = match (m.control, m.shift, m.alt, k) {
            (true, false, false, "enter") => Some(Action::Below),
            (true, true, false, "backspace") | (true, true, true, "l") => Some(Action::Remove),
            (false, false, true, "left") => Some(Action::Col(-1)),
            (false, false, true, "right") => Some(Action::Col(1)),
            (false, false, true, "up") => Some(Action::Row(-1)),
            (false, false, true, "down") => Some(Action::Row(1)),
            (false, _, false, "tab")
                if m.shift && idx == 0 || !m.shift && idx + 1 == ranges.len() =>
            {
                Some(Action::Below)
            }
            _ => None,
        };
        if let Some(action) = action {
            self.apply_structure(
                editor,
                sel.start,
                action,
                matches!(action, Action::Below),
                w,
                cx,
            );
            return true;
        }
        if m.alt {
            return false;
        }
        if m.control && !m.shift {
            match k {
                "a" => {
                    self.select(editor, cell.start, cell.end, w, cx);
                    return true;
                }
                "backspace" if sel.is_empty() && at == cell.start => return true,
                "delete" if sel.is_empty() && at == cell.end => return true,
                "home" | "end" => {
                    self.cell = None;
                    return false;
                }
                _ => {}
            }
        }
        if !m.control {
            match k {
                "tab" => {
                    let next = ranges[if m.shift { idx - 1 } else { idx + 1 }];
                    self.cell = Some(next.start);
                    self.select(editor, next.start, next.end, w, cx);
                    return true;
                }
                "enter" if m.shift => {
                    edit(editor, change(sel, "<br />"), w, cx);
                    return true;
                }
                "enter" | "escape" => {
                    self.cell = None;
                    self.select(editor, at, at, w, cx);
                    return true;
                }
                "backspace" | "delete" if sel.is_empty() => {
                    let back = k == "backspace";
                    if back && at == cell.start || !back && at == cell.end {
                        return true;
                    }
                    let mut markup = block::BREAK
                        .find_iter(&self.text[cell.clone()])
                        .map(|m| cell.start + m.start()..cell.start + m.end());
                    if let Some(r) = markup.find(|r| if back { at == r.end } else { at == r.start })
                    {
                        edit(editor, change(r, ""), w, cx);
                        return true;
                    }
                }
                "home" | "end" => {
                    let dest = if k == "home" { cell.start } else { cell.end };
                    let anchor = if at == sel.start { sel.end } else { sel.start };
                    self.select(editor, if m.shift { anchor } else { dest }, dest, w, cx);
                    return true;
                }
                _ => {}
            }
        }
        if sel.is_empty() {
            let step = match k {
                "left" if at == cell.start => -1,
                "right" if at == cell.end => 1,
                "up" if m.control => -1,
                "down" if m.control => 1,
                "up" => -(cells[0].len() as isize),
                "down" => cells[0].len() as isize,
                _ => return false,
            };
            if m.shift {
                return true;
            }
            let dest = if let Some(next) = idx.checked_add_signed(step).and_then(|i| ranges.get(i))
            {
                let dest = if step < 0 { next.end } else { next.start };
                self.cell = Some(dest);
                dest
            } else {
                self.cell = None;
                if step < 0 {
                    self.doc
                        .blocks
                        .iter()
                        .rev()
                        .find(|b| b.end() <= lines.start)
                        .map_or(at, |b| self.doc.lines[b.end() - 1].end)
                } else {
                    self.doc
                        .blocks
                        .iter()
                        .find(|b| b.start() >= lines.end)
                        .map_or(at, |b| self.doc.lines[b.start()].start)
                }
            };
            self.select(editor, dest, dest, w, cx);
            return true;
        }
        false
    }
}
impl Geometry {
    // The input service delivers character commits separately from key events.
    // Protect delimiters for IME commits and ordinary replacement alike.
    pub(crate) fn replace_grid_selection(
        &self,
        editor: &Entity<EditorState>,
        s: &str,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        if !self.in_cell {
            return false;
        }
        let e = editor.read(cx);
        let sel = e.selected_range();
        if sel.is_empty() || e.is_composing() || !e.is_editable() {
            return false;
        }
        let Some((doc, source)) = &self.table_source else {
            return false;
        };
        if let Some(combined) = boundary::Boundary::new(doc, source, sel.clone()) {
            if e.value() == *source
                && let Some(op) = combined.replace(source, s)
            {
                edit(editor, op, w, cx)
            }
            return true;
        }
        if doc.table(sel.start).is_none_or(|rows| {
            rows.iter()
                .flatten()
                .any(|r| sel.start >= r.start && sel.end <= r.end)
        }) {
            return false;
        }
        // A second key can arrive before GPUI rebuilt the input layer.
        if e.value() != *source {
            return true;
        }
        if let Some(op) = range::Span::new(doc, sel).and_then(|span| span.replace(source, s, None))
        {
            edit(editor, op, w, cx)
        }
        true
    }
}

fn step(s: &str, at: usize, back: bool, word: bool) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    if back {
        let prefix = &s[..at];
        if word {
            prefix
                .split_word_bound_indices()
                .rev()
                .find(|(_, s)| !s.trim().is_empty())
                .map_or(0, |(i, _)| i)
        } else {
            prefix
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(i, _)| i)
        }
    } else {
        let suffix = &s[at..];
        if word {
            suffix
                .split_word_bound_indices()
                .find(|(_, s)| !s.trim().is_empty())
                .map_or(s.len(), |(i, v)| at + i + v.len())
        } else {
            at + suffix.graphemes(true).next().map_or(0, str::len)
        }
    }
}
pub(crate) fn write_plain(w: &Window, text: &str) -> bool {
    clipboard::write(w, text, false, None).is_some()
}
pub(crate) fn read_plain(cx: &App) -> Option<String> {
    clipboard::read_text(cx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn structure_retains_source_and_alignment() {
        let s = "前文\n\n| 名称 | 值 |\n| :-- | ---: |\n| 甲 | a\\|b |\n| 乙 | 3 |\n\n末尾";
        let d = Document::parse(s);
        let a = s.find('甲').unwrap();
        let op = restructure(&d, s, a, Action::Col(1)).unwrap();
        assert_eq!(
            op.text,
            "| 值 | 名称 |\n| ---: | :--- |\n| a\\|b | 甲 |\n| 3 | 乙 |"
        );
        assert!(op.text[op.at - op.range.start..].starts_with('甲'));
        assert!(restructure(&d, s, a, Action::Row(-1)).is_none());
        assert!(
            restructure(&d, s, a, Action::Row(1))
                .unwrap()
                .text
                .ends_with("| 甲 | a\\|b |")
        );
        assert!(
            restructure(&d, s, a, Action::Below)
                .unwrap()
                .text
                .contains("|  |  |\n| 乙")
        );
        assert!(
            !restructure(&d, s, a, Action::Remove)
                .unwrap()
                .text
                .contains("甲")
        );
        assert_eq!(cell_input("a|b\\|c\r\n", ""), "a\\|b\\|c");
    }
}
