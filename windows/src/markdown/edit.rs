use super::*;
use block::{LIST, cells};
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
pub(super) fn next_number(marker: &str) -> String {
    if marker.len() == 1 {
        return marker.into();
    }
    let (n, sign) = marker.split_at(marker.len() - 1);
    format!(
        "{}{sign}",
        n.parse::<usize>().unwrap_or(0) % 999_999_999 + 1
    )
}
pub(super) fn indent(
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
    for (idx, prev) in doc.lines[..n].iter().enumerate().rev() {
        let s = &text[prev.clone()];
        let Some(prior) = LIST.captures(s) else {
            if s.trim().is_empty() || s.starts_with(' ') {
                continue;
            }
            break;
        };
        let depth = prior[1].len();
        if depth > old {
            continue;
        }
        if outdent {
            if depth == old {
                continue;
            }
            target = depth;
            sibling = Some((depth, prior[2].to_owned()))
        } else if depth == old {
            target = depth + prior[2].len() + 1;
            if marker.len() > 1 {
                sibling = doc.lines[idx + 1..n].iter().rev().find_map(|r| {
                    let other = LIST.captures(&text[r.clone()])?;
                    (other[1].len() == target).then(|| (target, other[2].to_owned()))
                })
            }
        }
        break;
    }
    if target == old {
        return None;
    }
    let mut new = marker.to_string();
    if marker.len() > 1 {
        new = sibling
            .filter(|(depth, m)| {
                *depth == target && m.len() > 1 && m.as_bytes().last() == marker.as_bytes().last()
            })
            .map_or_else(
                || format!("1{}", &marker[marker.len() - 1..]),
                |(_, m)| next_number(&m),
            )
    }
    let old_end = r.start + old + marker.len();
    let shift = (target + new.len()) as isize - (old + marker.len()) as isize;
    let mut end = old_end;
    for row in &doc.lines[n + 1..] {
        let s = &text[row.clone()];
        if s.trim().is_empty() {
            continue;
        }
        if s.len() - s.trim_start_matches(' ').len() <= old {
            break;
        }
        end = row.end;
    }
    let mut value = format!("{}{new}", " ".repeat(target));
    if end > old_end {
        value.push_str(&text[old_end..r.end]);
        for child in text[r.end + 1..end].split('\n') {
            value.push('\n');
            if shift > 0 && !child.is_empty() {
                value.push_str(&" ".repeat(shift as usize))
            }
            let drop =
                (child.len() - child.trim_start_matches(' ').len()).min((-shift).max(0) as usize);
            value.push_str(&child[drop..]);
        }
    }
    let mut edit = change(r.start..end, value);
    edit.at = selection
        .start
        .saturating_add_signed(shift)
        .clamp(r.start, r.end.saturating_add_signed(shift));
    Some(edit)
}
fn display_break(
    doc: &Document,
    text: &str,
    n: usize,
    selection: Range<usize>,
    close: &str,
) -> Edit {
    let pad = " ".repeat(doc.block_column(text, n));
    let mut e = change(selection, format!("\n{pad}\n{pad}{close}"));
    e.at = e.range.start + 1 + pad.len();
    e
}
pub(super) fn enter(doc: &Document, text: &str, selection: Range<usize>, soft: bool) -> Edit {
    let n = doc.line_at(selection.start);
    let r = doc.lines[n].clone();
    let s = &text[r.clone()];
    let at_end = selection.end == r.end;
    let in_code = matches!(doc.block(n), Some(Block::Code(_)));
    if in_code {
        if !soft && let Some(op) = indent::newline(doc, text, selection.clone()) {
            return op;
        }
        let indent = &s[..s.len() - s.trim_start().len()];
        return change(selection, format!("\n{indent}"));
    }
    if matches!(doc.block(n), Some(Block::Line(_)))
        && let Some(op) = split::formatted(doc, text, &r, &selection, soft)
    {
        return op;
    }
    if soft
        && matches!(doc.block(n), Some(Block::Line(_)))
        && let Some(op) = doc.continuation(text, n, &selection, true)
    {
        return op;
    }
    let item = flow::Item::parse(s);
    let prefix = item.as_ref().map_or(0, |m| m.width);
    let body = &s[prefix..];
    let before = &text[r.start..selection.start];
    let paired = selection.is_empty()
        && matches!(
            (
                before.get(prefix..).unwrap_or("").trim_start(),
                text[selection.start..r.end].trim_end()
            ),
            ("\\[", "\\]") | ("$$", "$$")
        );
    if !soft && paired {
        return display_break(doc, text, n, selection, "");
    }
    if let Some(Block::Equation { lines, .. }) = doc.block(n) {
        if selection.is_empty() && (n + 1 < lines.end || !at_end) {
            let pad = doc.block_column(text, lines.start);
            return change(selection, format!("\n{}", " ".repeat(pad)));
        }
        return change(selection, "\n");
    }
    if soft {
        return change(selection, "\n");
    }
    if selection.is_empty()
        && (at_end || doc.drafts.iter().any(|d| d.row == n))
        && let Some((suffix, inside)) = fences::suffix(&text[r.start..selection.start], !at_end)
    {
        let mut e = change(selection, suffix);
        e.at = e.range.start + inside;
        return e;
    }
    if at_end {
        if matches!(body.trim(), "$$" | "\\[") {
            let close = if body.trim() == "$$" { "$$" } else { "\\]" };
            return display_break(doc, text, n, selection, close);
        }
        let header = body.trim_start_matches(' ');
        if header.starts_with('|') && header.ends_with('|') && header.len() > 2 {
            let count = cells(header, 0).len();
            if count > 0 {
                let pad = " ".repeat(doc.block_column(text, n));
                let divider = format!("\n{pad}|{}", " --- |".repeat(count));
                let mut e = change(
                    selection,
                    format!("{divider}\n{pad}|{}", "  |".repeat(count)),
                );
                e.at = e.range.start + divider.len() + pad.len() + 3;
                e.cell = true;
                return e;
            }
        }
    }
    if let Some(op) = doc.continuation(text, n, &selection, false) {
        return op;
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
        // Capture the intended caret, including when a new block follows the sentence.
        e.begin_undo_group();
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
        if self.boundary_key(editor, key, w, cx) {
            return true;
        }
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
        if !key.modifiers.modified() && self.leave_code(k, editor, w, cx) {
            return true;
        }
        if k == "enter"
            && !key.modifiers.modified()
            && selected.is_empty()
            && let Some(edge) = self.geometry.outside.get().filter(|edge| edge.at == at)
        {
            let (value, caret) = edge.insert("");
            let mut op = change(selected, value);
            op.at = caret;
            edit(editor, op, w, cx);
            return true;
        }
        let row = &self.doc.lines[n];
        if key.modifiers.control {
            if k == "k"
                && !key.modifiers.shift
                && self.cell.is_none()
                && !matches!(self.doc.block(n), Some(Block::Code(_)))
            {
                if let Some(op) = self.link_edit(selected) {
                    edit(editor, op, w, cx)
                }
                return true;
            }
            if k == "a"
                && self.geometry.outside.get().is_none()
                && !key.modifiers.shift
                && let Some(body) = self.doc.body(&self.text, at)
            {
                self.select(editor, body.bytes.start, body.bytes.end, w, cx);
                return true;
            }
            if selected.is_empty()
                && !key.modifiers.shift
                && matches!(k, "left" | "right")
                && let Some(dest) = self.doc.formula_word(&self.text, at, k == "left")
            {
                self.select(editor, dest, dest, w, cx);
                return true;
            }
            if matches!(k, "b" | "i" | "u") && !key.modifiers.shift {
                self.toggle_emphasis(editor, k, w, cx);
                return true;
            }
            return false;
        }
        match k {
            "tab" if !key.modifiers.shift && self.doc.math_selection(&selected) => {
                edit(editor, change(selected, "\t"), w, cx);
                true
            }
            "tab"
                if !matches!(self.doc.block(n), Some(Block::Code(_)))
                    && LIST.is_match(&self.text[row.clone()]) =>
            {
                if let Some(change) =
                    indent(&self.doc, &self.text, n, selected, key.modifiers.shift)
                {
                    edit(editor, change, w, cx)
                }
                true
            }
            "enter" => {
                let op = enter(&self.doc, &self.text, selected, key.modifiers.shift);
                let pending = flow::Pending::new(
                    &self.doc,
                    &self.text,
                    self.doc.line_at(op.range.start),
                    key.modifiers.shift,
                    &op,
                );
                self.cell = op.cell.then_some(op.at);
                edit(editor, op, w, cx);
                if let Some(pending) = pending {
                    editor.update(cx, |e, _| e.set_undo_context(pending));
                }
                true
            }
            "backspace" | "delete" if selected.is_empty() => {
                let back = k == "backspace";
                if back
                    && !key.modifiers.shift
                    && let Some(op) = self
                        .remove_break(at)
                        .or_else(|| self.empty_pair(at))
                        .or_else(|| self.remove_pair(at))
                        .or_else(|| self.doc.erase_prefix(&self.text, n, at))
                {
                    edit(editor, op, w, cx);
                    return true;
                }
                if matches!(self.doc.block(n), Some(Block::Code(_))) {
                    return false;
                }
                if let Some(op) = self.doc.join(&self.text, at, back) {
                    edit(editor, op, w, cx);
                    true
                } else {
                    false
                }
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
                let target = if k == "home"
                    && matches!(self.doc.block(n), Some(Block::Line(_)))
                    && target <= self.doc.start_of_content(&self.text, n)
                {
                    self.doc.start_of_content(&self.text, n)
                } else {
                    target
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
        {
            let mut data = grid::read_item(cx);
            if self.paste_rich(&mut data, w, cx) {
                return true;
            }
            let Some(item) = data else { return false };
            let tab = &mut self.tabs[i];
            let page = tab.markdown.as_mut().unwrap();
            let editor = tab.editor.read(cx);
            if editor.is_editable()
                && let Some(text) = item.text()
                && let Some(op) = page
                    .doc
                    .paste_inline(&page.text, editor.selected_range(), &text)
                    .or_else(|| {
                        page.doc
                            .paste_quote(&page.text, editor.selected_range(), &text)
                    })
            {
                tab.sequence.stop(&tab.editor, cx);
                if !op.range.is_empty() || !op.text.is_empty() {
                    edit(&tab.editor, op, w, cx)
                }
                cx.notify();
                return true;
            }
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
            let tab = &mut self.tabs[i];
            let state = tab.editor.read(cx);
            if state.is_editable()
                && let Some(text) = item.text()
                && let Some((insert, dest)) = tab
                    .markdown
                    .as_ref()
                    .unwrap()
                    .geometry
                    .insert_paragraph(state.selected_range(), &text)
                    .or_else(|| {
                        // Ordinary paragraphs have no pending prefix. Keep their pasted
                        // line endings in the same coordinate system as the parsed file.
                        if !text.contains('\r') || state.selections().len() != 1 {
                            return None;
                        }
                        let insert = text.replace("\r\n", "\n").replace('\r', "\n");
                        let end = state.selected_range().start + insert.len();
                        Some((insert, end))
                    })
            {
                let mut op = change(state.selected_range(), insert);
                op.at = dest;
                tab.sequence.stop(&tab.editor, cx);
                edit(&tab.editor, op, w, cx);
                cx.notify();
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
    fn literal_dash_heading_stays_inside_the_table() {
        let src = "- | B\n---|---\n1|2";
        let doc = Document::parse(src);
        assert_eq!(doc.list_level(0), 0);
        let header = &doc.table(0).unwrap()[0];
        assert_eq!(&src[header[0].clone()], "-");
    }
    #[::core::prelude::v1::test]
    fn listed_blocks_keep_their_column() {
        for (lead, pad) in [
            ("- 列表\n\n  ", "  "),
            ("1. 列表\n\n   ", "   "),
            ("- 父项\n  1. 子项\n\n     ", "     "),
            (
                "- 一级\n  1. 二级\n     - 三级\n       1. 四级\n\n          ",
                "          ",
            ),
            ("- ", "  "),
            ("10. ", "    "),
            ("- [ ] ", "  "),
        ] {
            for (open, close) in [("$$", "$$"), (r"\[", r"\]")] {
                let src = format!("Intro\n\n{lead}{open}");
                let op = append(&src);
                assert_eq!(op.text, format!("\n{pad}\n{pad}{close}"));
                assert_eq!(op.at, src.len() + 1 + pad.len());
                let pair = format!("{src}{close}");
                let caret = src.len();
                let split = enter(&Document::parse(&pair), &pair, caret..caret, false);
                assert_eq!(split.text, format!("\n{pad}\n{pad}"));
                let mut complete = format!("{src}{}", op.text);
                complete.insert_str(op.at, r"x\label{item}");
                let d = Document::parse(&complete);
                assert!(
                    matches!(d.block(d.line_at(op.at)), Some(Block::Equation { .. })),
                    "{complete}"
                );
                assert_eq!(d.formulas[0].tag.as_deref(), Some("item"));
                assert_eq!(
                    enter(&d, &complete, op.at..op.at, false).text,
                    format!("\n{pad}")
                );
            }
            let header = format!("Intro\n\n{lead}| A | B |");
            let op = append(&header);
            assert!(op.cell);
            let src = format!("{header}{}", op.text);
            let d = Document::parse(&src);
            let cells = d.table(op.at).unwrap();
            assert_eq!(cells[1][0].start, op.at);
            assert_eq!(&src[cells[0][0].clone()], "A");
            for action in [
                grid::Action::Below,
                grid::Action::Size(3, 3),
                grid::Action::Format,
            ] {
                let change = grid::restructure(&d, &src, op.at, action).unwrap();
                assert!(
                    change
                        .text
                        .lines()
                        .skip(1)
                        .all(|row| row.starts_with(&format!("{pad}|")))
                );
                assert!(change.text.starts_with(lead.lines().last().unwrap()));
            }
        }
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

#[cfg(test)]
mod draft_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn draft_preserves_later_code_even_when_undoing_completion() {
        for marker in ["\x60\x60\x60", "~~~~"] {
            for tail in ["", "已有正文", "已有 \x60code\x60 和 $x$"] {
                let start = "上文\n\n";
                let rest = format!("\n\n正文 $y$\n\n{marker}\nexisting\n{marker}");
                let mut page = Page::new(&format!("{start}{tail}{rest}"));
                let mut raw = format!("{start}{tail}{rest}");
                let mut at = start.len();
                for c in format!("{marker}js").chars() {
                    page.geometry.remember_marker(
                        &raw[start.len()..at],
                        start.len(),
                        &c.to_string(),
                    );
                    raw.insert(at, c);
                    at += 1;
                    page.refresh(raw.clone().into());
                    assert_eq!(
                        page.doc
                            .blocks
                            .iter()
                            .filter(|b| matches!(b, Block::Code(_)))
                            .count(),
                        1
                    );
                    assert!(matches!(page.doc.blocks.last(),Some(Block::Code(r)) if r.start==6));
                }
                let op = enter(&page.doc, &raw, at..at, false);
                assert_eq!(op.at, at + 1);
                let mut inserted = raw.clone();
                inserted.replace_range(op.range, &op.text);
                assert_eq!(
                    inserted,
                    format!(
                        "{start}{marker}js\n\n{marker}{}{tail}{rest}",
                        if tail.is_empty() { "" } else { "\n" }
                    )
                );
                for (s, count) in [(&inserted, 2), (&raw, 1), (&inserted, 2)] {
                    page.refresh(s.clone().into());
                    assert_eq!(
                        page.doc
                            .blocks
                            .iter()
                            .filter(|b| matches!(b, Block::Code(_)))
                            .count(),
                        count
                    );
                    assert_eq!(
                        page.doc.formulas.last().map(|f| &s[f.body.clone()]),
                        Some("y")
                    );
                }
            }
        }
    }
    #[::core::prelude::v1::test]
    fn manual_closer_and_quoted_list_continuation() {
        let mut page = Page::new("~~js\nmanual\n\n\n下文\n\n~~~\nexisting\n~~~");
        page.geometry.remember_marker("~~", 0, "~");
        page.refresh("~~~js\nmanual\n\n\n下文\n\n~~~\nexisting\n~~~".into());
        assert!(matches!(page.doc.block(0), Some(Block::Line(_))));
        page.geometry.remember_marker("", 13, "~~~");
        page.refresh("~~~js\nmanual\n~~~\n\n下文\n\n~~~\nexisting\n~~~".into());
        assert_eq!(page.doc.block(0), Some(&Block::Code(0..3)));
        assert_eq!(page.doc.block(6), Some(&Block::Code(6..9)));
        assert_eq!(
            fences::suffix("  ~~~py", true),
            Some(("\n\n  ~~~\n".to_owned(), 1))
        );
        assert_eq!(
            fences::suffix("> 1. ~~~py", false),
            Some(("\n>    \n>    ~~~".to_owned(), 6))
        );
    }
}
