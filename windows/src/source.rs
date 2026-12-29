//! Source commands share the editor's undo stack and the normal change event.
//! Ranges here are UTF-8 byte offsets into the original document.
use super::*;
use std::ops::Range;

type Edit = (Range<usize>, &'static str);

fn lines(text: &str, range: Range<usize>, op: &Cmd) -> Vec<Edit> {
    let first = text[..range.start].rfind('\n').map_or(0, |i| i + 1);
    let last = if !range.is_empty() && text[..range.end].ends_with('\n') {
        range.end - 1
    } else {
        text[range.end..]
            .find('\n')
            .map_or(text.len(), |n| range.end + n)
    };
    let selected = &text[first..last];
    let mut nonempty = selected
        .split('\n')
        .map(str::trim_start)
        .filter(|s| !s.is_empty())
        .peekable();
    let remove =
        op == &Cmd::Mode && nonempty.peek().is_some() && nonempty.all(|s| s.starts_with('%'));
    let mut offset = first;
    let mut edits = Vec::new();
    for line in selected.split('\n') {
        let tail = line.trim_start_matches([' ', '\t']);
        let pos = offset + line.len() - tail.len();
        match op {
            Cmd::Mode if !remove => edits.push((pos..pos, "% ")),
            Cmd::Mode if tail.starts_with('%') => {
                let count = if tail.starts_with("% ") { 2 } else { 1 };
                edits.push((pos..pos + count, ""))
            }
            Cmd::Indent => edits.push((offset..offset, "  ")),
            Cmd::Outdent if pos != offset => {
                let count = if line.starts_with("  ") { 2 } else { 1 };
                edits.push((offset..offset + count, ""))
            }
            _ => {}
        }
        offset += line.len() + 1;
    }
    edits
}

fn mapped(pos: usize, changes: &[Edit]) -> usize {
    let mut next = pos;
    for (range, replacement) in changes {
        if range.start > pos {
            break;
        }
        next += replacement.len();
        next -= pos.min(range.end) - range.start;
    }
    next
}

pub fn apply(editor: &mut EditorState, cmd: &Cmd, w: &mut Window, cx: &mut Context<EditorState>) {
    if !editor.is_editable() || editor.is_composing() {
        return;
    }
    let text = editor.value();
    if cmd == &Cmd::Format {
        let formatted = latex::format::document(&text);
        if formatted != text.as_ref() {
            let caret = editor.cursor_position();
            editor.replace_ranges([(0..text.len(), formatted)], w, cx);
            editor.set_cursor_position(caret, w, cx);
        }
        return;
    }
    let selection = editor.selected_range();
    let reversed = editor.is_selection_reversed();
    let changes = lines(&text, selection.clone(), cmd);
    if changes.is_empty() {
        return;
    }
    let after = mapped(selection.start, &changes)..mapped(selection.end, &changes);
    editor.replace_ranges(changes, w, cx);
    editor.set_selected_range_with_direction(after, reversed, cx);
}

pub(crate) fn tab_width(prefix: &str) -> usize {
    use unicode_segmentation::UnicodeSegmentation;
    use unicode_width::UnicodeWidthChar;
    let mut col = 0;
    for cluster in prefix.graphemes(true) {
        col += if cluster == "\t" {
            2 - col % 2
        } else if cluster.chars().any(|c| {
            matches!(c, '\u{fe0f}' | '\u{20e3}' | '\u{1f1e6}'..='\u{1f1ff}') || c.width() == Some(2)
        }) {
            2
        } else {
            1
        };
    }
    2 - col % 2
}

pub fn tab(
    editor: &mut EditorState,
    shift: bool,
    w: &mut Window,
    cx: &mut Context<EditorState>,
) -> bool {
    use input::RopeExt;
    if !editor.is_editable() || editor.is_composing() || editor.selections().len() != 1 {
        return false;
    }
    let sel = editor.selected_range();
    if shift || !sel.is_empty() {
        apply(
            editor,
            if shift { &Cmd::Outdent } else { &Cmd::Indent },
            w,
            cx,
        );
    } else {
        let text = editor.text();
        let start = sel.start - text.offset_to_point(sel.start).column;
        let width = tab_width(&text.slice(start..sel.start).to_string());
        editor.replace_ranges([(sel, &"  "[..width])], w, cx);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    fn change(input: &str, sel: Range<usize>, op: Cmd) -> (String, Range<usize>) {
        let edits = lines(input, sel.clone(), &op);
        let mut text = input.to_owned();
        for (range, rep) in edits.iter().rev() {
            text.replace_range(range.clone(), rep);
        }
        (text, mapped(sel.start, &edits)..mapped(sel.end, &edits))
    }
    #[::core::prelude::v1::test]
    fn tabs_count_wide_text_and_whole_graphemes() {
        for (s, n) in [
            ("", 2),
            ("x", 1),
            ("汉", 2),
            ("文x", 1),
            ("👩‍🔬x", 1),
            ("❤️", 2),
            ("x\t", 2),
            ("a\u{301}", 1),
        ] {
            assert_eq!(tab_width(s), n, "{s}");
        }
    }
    #[::core::prelude::v1::test]
    fn mixed_comments_toggle_blank_lines_and_exclude_next_line() {
        let input = "  甲\n\n\t% 乙\n丙";
        let sel = 2..input.find('丙').unwrap();
        let (a, next) = change(input, sel.clone(), Cmd::Mode);
        assert_eq!(a, "  % 甲\n% \n\t% % 乙\n丙");
        assert_eq!(change(&a, next, Cmd::Mode), (input.into(), sel));
        assert_eq!(change(" %甲\n \n% 乙", 0..13, Cmd::Mode).0, " 甲\n \n乙");
    }
    #[::core::prelude::v1::test]
    fn indent_caret_and_remove_tab_or_up_to_two_spaces() {
        let input = "\t甲\n  b\n c\nd";
        assert_eq!(change(input, 0..input.len(), Cmd::Outdent).0, "甲\nb\nc\nd");
        assert_eq!(change("x\n", 2..2, Cmd::Indent), ("x\n  ".into(), 4..4));
        assert_eq!(change("x\n", 2..2, Cmd::Mode), ("x\n% ".into(), 4..4));
    }
}
