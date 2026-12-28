//! Grid navigation and edits keep the document as the sole undo history.
//! A move preserves the original spelling of each cell and the alignment row.
use super::edit::{Edit, change, edit};
use super::*;

#[derive(Clone, Copy)]
enum Action {
    Below,
    Remove,
    Row(isize),
    Col(isize),
}

fn restructure(doc: &Document, text: &str, at: usize, action: Action) -> Option<Edit> {
    let Block::Table { lines, cells } = doc.block(doc.line_at(at))? else {
        return None;
    };
    let (mut row, mut col) = cells.iter().enumerate().find_map(|(i, r)| {
        r.iter()
            .position(|r| at >= r.start && at <= r.end)
            .map(|j| (i, j))
    })?;
    let count = cells[0].len();
    let range = doc.lines[lines.start].start..doc.lines[lines.end - 1].end;
    let mut rows: Vec<_> = doc.lines[lines.clone()]
        .iter()
        .map(|r| text[r.clone()].to_owned())
        .collect();
    match action {
        Action::Below => {
            if cells.len() >= 10000 / count {
                return None;
            }
            row += 1;
            col = 0;
            rows.insert(row + 1, format!("|{}", "  |".repeat(count)));
        }
        Action::Remove => {
            if row == 0 {
                return None;
            }
            rows.remove(row + 1);
            row = row.min(cells.len() - 2)
        }
        Action::Row(delta) => {
            let next = row.checked_add_signed(delta)?;
            if row == 0 || next == 0 || next >= cells.len() {
                return None;
            }
            rows.swap(row + 1, next + 1);
            row = next;
        }
        Action::Col(delta) => {
            let next = col.checked_add_signed(delta)?;
            if next >= count {
                return None;
            }
            let (a, b) = (col.min(next), col.max(next));
            for raw in &mut rows {
                let spans = block::cells(raw, 0);
                if spans.len() != count {
                    return None;
                }
                let x = &spans[a];
                let y = &spans[b];
                *raw = format!(
                    "{}{}{}{}{}",
                    &raw[..x.start],
                    &raw[y.clone()],
                    &raw[x.end..y.start],
                    &raw[x.clone()],
                    &raw[y.end..]
                );
            }
            col = next;
        }
    }
    let mut op = change(range, rows.join("\n"));
    let check = Document::parse(&op.text);
    let next = check.table(0)?;
    if next.len() + 1 != rows.len() || next[0].len() != count {
        return None;
    }
    op.at = op.range.start + next.get(row)?.get(col)?.start;
    op.cell = true;
    Some(op)
}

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
        if sel.start < cell.start || sel.end > cell.end {
            return false;
        }
        let m = key.modifiers;
        let k = key.key.as_str();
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
            if let Some(op) = restructure(&self.doc, &self.text, at, action) {
                self.cell = Some(op.at);
                edit(editor, op, w, cx);
            }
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
                "v" => {
                    if let Some(s) = cx.read_from_clipboard().and_then(|clip| clip.text()) {
                        let value = cell_input(&s, &self.text[cell.start..sel.start]);
                        if !value.is_empty() {
                            edit(editor, change(sel, value), w, cx)
                        }
                    }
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
            "| 值 | 名称 |\n| ---: | :-- |\n| a\\|b | 甲 |\n| 3 | 乙 |"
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
