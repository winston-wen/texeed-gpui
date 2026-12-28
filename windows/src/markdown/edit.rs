use super::*;
use block::{LIST, cells, fence};
use unicode_segmentation::UnicodeSegmentation;
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Edit {
    pub range: Range<usize>,
    pub text: String,
    pub at: usize,
    pub cell: bool,
}
pub(super) fn change(range: Range<usize>, text: impl Into<String>) -> Edit {
    let text = text.into();
    let at = range.start + text.len();
    Edit {
        range,
        text,
        at,
        cell: false,
    }
}
fn next_number(marker: &str) -> String {
    if marker.len() == 1 {
        return marker.into();
    }
    let (n, sign) = marker.split_at(marker.len() - 1);
    format!("{}{sign}", n.parse::<usize>().unwrap_or(0) + 1)
}
fn indent(
    doc: &Document,
    text: &str,
    n: usize,
    selection: Range<usize>,
    outdent: bool,
) -> Option<Edit> {
    let r = doc.lines[n].clone();
    let item = LIST.captures(&text[r.clone()])?;
    let old = item[1].len();
    let marker = &item[2];
    let mut target = old;
    let mut sibling = None;
    for prev in doc.lines[..n].iter().rev() {
        let s = &text[prev.clone()];
        let Some(prior) = LIST.captures(s) else {
            if s.trim().is_empty() || s.starts_with(' ') {
                continue;
            }
            break;
        };
        let depth = prior[1].len();
        if depth > old {
            if sibling.is_none() {
                sibling = Some((depth, prior[2].to_owned()))
            }
            continue;
        }
        if outdent {
            if depth == old {
                continue;
            }
            target = depth;
            sibling = Some((depth, prior[2].to_owned()))
        } else if depth == old {
            target = depth + prior[2].len() + 1
        }
        break;
    }
    if target == old {
        return None;
    }
    let mut new = marker.to_string();
    if marker.len() > 1 {
        new = sibling
            .filter(|(depth, m)| *depth == target && m.len() > 1)
            .map_or_else(
                || format!("1{}", &marker[marker.len() - 1..]),
                |(_, m)| next_number(&m),
            )
    }
    let range = r.start..r.start + old + marker.len();
    let tail = selection.start.saturating_sub(range.end);
    let mut edit = change(range, format!("{}{new}", " ".repeat(target)));
    edit.at += tail;
    Some(edit)
}
fn enter(doc: &Document, text: &str, selection: Range<usize>, soft: bool) -> Edit {
    let n = doc.line_at(selection.start);
    let r = doc.lines[n].clone();
    let s = &text[r.clone()];
    let at_end = selection.end == r.end;
    let in_code = matches!(doc.block(n), Some(Block::Code(_)));
    if in_code {
        let indent = &s[..s.len() - s.trim_start().len()];
        return change(selection, format!("\n{indent}"));
    }
    if soft
        || (matches!(doc.block(n), Some(Block::Equation { .. }))
            && !(selection.is_empty()
                && matches!(
                    (
                        text[r.start..selection.start].trim(),
                        text[selection.start..r.end].trim()
                    ),
                    ("\\[", "\\]") | ("$$", "$$")
                )))
    {
        return change(selection, "\n");
    }
    // An auto-paired display delimiter already owns its closer. Split
    // the pair in one transaction instead of inserting another closer.
    if selection.is_empty()
        && matches!(
            (
                text[r.start..selection.start].trim_start(),
                text[selection.start..r.end].trim_end()
            ),
            ("\\[", "\\]") | ("$$", "$$")
        )
    {
        let mut op = change(selection, "\n\n");
        op.at -= 1;
        return op;
    }
    if at_end {
        if let Some(f) = fence(s) {
            let mut e = change(selection, format!("\n\n{f}"));
            e.at = e.range.start + 1;
            return e;
        }
        if matches!(s.trim(), "$$" | "\\[") {
            let close = if s.trim() == "$$" { "$$" } else { "\\]" };
            let mut e = change(selection, format!("\n\n{close}"));
            e.at = e.range.start + 1;
            return e;
        }
        if s.starts_with('|') && s.ends_with('|') && s.len() > 2 {
            let count = cells(s, 0).len();
            if count > 0 {
                let divider = format!("\n|{}", " --- |".repeat(count));
                let mut e = change(selection, format!("{divider}\n|{}", "  |".repeat(count)));
                e.at = e.range.start + divider.len() + 3;
                e.cell = true;
                return e;
            }
        }
    }
    if let Some(c) = LIST.captures(s) {
        if s[c.get(0).unwrap().end()..].trim().is_empty() {
            return change(r, "");
        }
        let task = if c.get(3).is_some() { "[ ] " } else { "" };
        return change(
            selection,
            format!("\n{}{} {task}", &c[1], next_number(&c[2])),
        );
    }
    if let Some(tail) = s.strip_prefix("> ") {
        if tail.trim().is_empty() {
            return change(r, "");
        }
        return change(selection, "\n> ");
    }
    let bounded = at_end && text[r.end..].starts_with("\n\n\n")
        || selection.start == r.start && text[..r.start].ends_with("\n\n\n");
    let mut e = change(
        selection,
        if s.trim().is_empty() || bounded {
            "\n"
        } else {
            "\n\n"
        },
    );
    if bounded && at_end {
        e.at += 1
    }
    e
}
pub(super) fn edit(editor: &Entity<EditorState>, change: Edit, w: &mut Window, cx: &mut App) {
    editor.update(cx, |e, cx| {
        e.end_undo_group();
        e.replace_ranges([(change.range, change.text)], w, cx);
        e.set_selected_range(change.at..change.at, cx);
        e.end_undo_group()
    })
}
impl Page {
    fn navigate(&self, at: usize, key: &str) -> Option<usize> {
        let lines = self.geometry.runs.borrow();
        let l = lines
            .iter()
            .find(|l| at >= l.range.start && at <= l.range.end)?;
        let height = l.layout.line_height();
        let mut pos = l.layout.position_for_index(l.index(at))?;
        drop(lines);
        match key {
            "up" => pos.y -= height * 0.55,
            "down" => pos.y += height * 1.55,
            "home" => {
                pos.y += height * 0.5;
                pos.x = px(0.)
            }
            "end" => {
                pos.y += height * 0.5;
                pos.x = px(100000.)
            }
            _ => return None,
        }
        let dest = self.geometry.nearest(pos)?.0;
        if dest == at && matches!(key, "up" | "down") {
            let n = self.doc.line_at(at);
            let next = if key == "up" {
                self.doc.blocks.iter().rev().find(|b| b.end() <= n)?.end() - 1
            } else {
                self.doc.blocks.iter().find(|b| b.start() > n)?.start()
            };
            return Some(self.doc.lines[next].start);
        }
        Some(dest)
    }
    fn key(
        &mut self,
        editor: &Entity<EditorState>,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        let e = editor.read(cx);
        if e.is_composing() || !e.is_editable() || key.modifiers.platform {
            return false;
        }
        let at = e.cursor();
        if self.cell.is_some() && self.grid_key(editor, key, w, cx) {
            return true;
        }
        if key.modifiers.alt {
            return false;
        }
        let selected = editor.read(cx).selected_range();
        let anchor = if key.modifiers.shift {
            if at == selected.start {
                selected.end
            } else {
                selected.start
            }
        } else {
            at
        };
        let k = key.key.as_str();
        let n = self.doc.line_at(at);
        let row = &self.doc.lines[n];
        if key.modifiers.control {
            if selected.is_empty()
                && !key.modifiers.shift
                && matches!(k, "left" | "right")
                && let Some(dest) = self.doc.formula_word(&self.text, at, k == "left")
            {
                self.select(editor, dest, dest, w, cx);
                return true;
            }
            if k == "v"
                && selected.is_empty()
                && self.doc.beside_fence(n)
                && let Some(text) = cx.read_from_clipboard().and_then(|clip| clip.text())
                && let Some((insert, dest)) =
                    self.geometry.insert_paragraph(selected.clone(), &text)
            {
                let mut op = change(selected, insert);
                op.at = dest;
                edit(editor, op, w, cx);
                return true;
            }
            if matches!(k, "b" | "i" | "u") && !key.modifiers.shift {
                let (left, right) = match k {
                    "b" => ("**", "**"),
                    "i" => ("*", "*"),
                    _ => ("<u>", "</u>"),
                };
                let start = selected.start;
                let end = selected.end;
                let remove =
                    self.text[..start].ends_with(left) && self.text[end..].starts_with(right);
                let old = &self.text[selected.clone()];
                let (r, replacement, base) = if remove {
                    (
                        start - left.len()..end + right.len(),
                        old.to_owned(),
                        start - left.len(),
                    )
                } else {
                    (selected, format!("{left}{old}{right}"), start + left.len())
                };
                edit(editor, change(r, replacement), w, cx);
                self.select(editor, base, base + old.len(), w, cx);
                return true;
            }
            return false;
        }
        match k {
            "tab" if LIST.is_match(&self.text[row.clone()]) => {
                if let Some(change) =
                    indent(&self.doc, &self.text, n, selected, key.modifiers.shift)
                {
                    edit(editor, change, w, cx)
                }
                true
            }
            "enter" => {
                let op = enter(&self.doc, &self.text, selected, key.modifiers.shift);
                self.cell = op.cell.then_some(op.at);
                edit(editor, op, w, cx);
                true
            }
            "backspace" | "delete" if selected.is_empty() => {
                let back = k == "backspace";
                let edge = if back { row.start } else { row.end };
                if at != edge {
                    return false;
                }
                let r = if back && self.text[..at].ends_with("\n\n") {
                    at - 2..at
                } else if !back && self.text[at..].starts_with("\n\n") {
                    at..at + 2
                } else {
                    return false;
                };
                edit(editor, change(r, ""), w, cx);
                true
            }
            "up" | "down" | "home" | "end" | "left" | "right" => {
                let target = if matches!(k, "left" | "right") {
                    if !selected.is_empty() && !key.modifiers.shift {
                        if k == "left" {
                            selected.start
                        } else {
                            selected.end
                        }
                    } else if k == "left" {
                        self.text[..at]
                            .grapheme_indices(true)
                            .next_back()
                            .map_or(0, |(idx, _)| idx)
                    } else {
                        at + self.text[at..].graphemes(true).next().map_or(0, str::len)
                    }
                } else {
                    let Some(pos) = self.navigate(at, k) else {
                        return false;
                    };
                    pos
                };
                let l = self.doc.line_at(target);
                let head = if self.doc.block(l).is_none() {
                    if target < at {
                        self.doc
                            .blocks
                            .iter()
                            .rev()
                            .find(|b| b.end() <= l)
                            .map_or(at, |b| self.doc.lines[b.end() - 1].end)
                    } else {
                        self.doc
                            .blocks
                            .iter()
                            .find(|b| b.start() > l)
                            .map_or(at, |b| self.doc.lines[b.start()].start)
                    }
                } else {
                    target
                };
                self.cell = self.doc.table(head).map(|_| head);
                self.select(
                    editor,
                    if key.modifiers.shift { anchor } else { head },
                    head,
                    w,
                    cx,
                );
                true
            }
            _ => false,
        }
    }
}
impl Workspace {
    pub fn markdown_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let i = self.active;
        let Some(_) = self
            .tabs
            .get(i)
            .filter(|t| t.instant() && t.editor.read(cx).focus_handle(cx).is_focused(w))
        else {
            return false;
        };
        if ((key.key == "v" && key.modifiers == Modifiers::control())
            || (key.key == "insert" && key.modifiers == Modifiers::shift()))
            && !self.tabs[i].editing_cell()
            && let Some(item) = cx.read_from_clipboard()
        {
            let tab = &mut self.tabs[i];
            let page = tab.markdown.as_mut().unwrap();
            let editor = tab.editor.read(cx);
            if editor.is_editable()
                && grid::has_table()
                && let Some(text) = item.text()
                && let Some(op) = grid::paste(&page.doc, &page.text, editor.selected_range(), &text)
            {
                tab.sequence.stop(&tab.editor, cx);
                page.cell = Some(op.at);
                edit(&tab.editor, op, w, cx);
                cx.notify();
                return true;
            }
            if self.paste_markdown_picture(&item, w, cx) {
                return true;
            }
        }
        let t = &mut self.tabs[i];
        t.sequence.stop(&t.editor, cx);
        let page = t.markdown.as_mut().unwrap();
        let taken = page.key(&t.editor, key, w, cx);
        if taken {
            cx.notify()
        }
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn append(s: &str) -> Edit {
        enter(&Document::parse(s), s, s.len()..s.len(), false)
    }
    #[::core::prelude::v1::test]
    fn paragraph_fence_formula_and_table_enter() {
        assert_eq!(append("中文").text, "\n\n");
        for (open, close) in [
            ("$$", "$$"),
            ("\\[", "\\]"),
            ("\x60\x60\x60rs", "\x60\x60\x60"),
            ("~~~js", "~~~"),
        ] {
            let e = append(open);
            assert_eq!(e.text, format!("\n\n{close}"));
            assert_eq!(e.at, open.len() + 1)
        }
        for s in ["\\[\\]", "$$$$"] {
            let op = enter(&Document::parse(s), s, 2..2, false);
            assert_eq!(op.at, 3);
            assert_eq!(op.text, "\n\n");
        }
        let s = "| A | B |";
        let e = append(s);
        assert!(e.cell);
        let doc = Document::parse(&format!("{s}{}", e.text));
        assert_eq!(doc.table(e.at).unwrap()[1][0].start, e.at);
    }
    #[::core::prelude::v1::test]
    fn four_levels_use_parent_marker_width() {
        let s = "10. 顶层\n    - a\n      1) b\n      - 四";
        let d = Document::parse(s);
        let edit = indent(&d, s, 3, s.len()..s.len(), false).unwrap();
        assert_eq!(edit.text, "         -");
        let mut nested = s.to_owned();
        nested.replace_range(edit.range, &edit.text);
        let undo = indent(
            &Document::parse(&nested),
            &nested,
            3,
            edit.at..edit.at,
            true,
        )
        .unwrap();
        nested.replace_range(undo.range, &undo.text);
        assert_eq!(nested, s);
        assert_eq!(append(s).text, "\n      - ");
        assert_eq!(append("9. 正文").text, "\n10. ");
        assert_eq!(append("- [X] 已完成").text, "\n- [ ] ");
        assert_eq!(append("- [ ] ").text, "");
    }
}
