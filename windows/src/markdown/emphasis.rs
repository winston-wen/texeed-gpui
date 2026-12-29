//! Ctrl+B/I/U operate on visible text. Work on a physical line or cell at a
//! time so moving delimiters cannot consume a list prefix or a table boundary.
use super::*;
use ::markdown::mdast::Node;
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

static PREFIX: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r"^[ \t]*(?:>[ \t]*)*(?:(?:[-+*]|\d{1,9}[.)])[ \t]+(?:\[[ xX]\][ \t]+)?)?(?:#{1,6}[ \t]+)?",
    )
    .unwrap()
});

fn word(s: &str, at: usize) -> Range<usize> {
    fn kind(g: &str) -> u8 {
        let c = g.chars().next().unwrap();
        match c {
            '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{323af}'
                if c.is_alphanumeric() =>
            {
                2
            }
            '_' => 1,
            c if c.is_alphanumeric() => 1,
            _ => 0,
        }
    }
    let mut it = s.grapheme_indices(true).peekable();
    let mut left = 0;
    let mut previous = 0;
    while let Some(&(i, g)) = it.peek()
        && i < at
    {
        if kind(g) != previous {
            left = i;
            previous = kind(g);
        }
        it.next();
    }
    let right = it.peek().map_or(0, |t| kind(t.1));
    if right == 0 {
        return if previous != 0 { left..at } else { at..at };
    }
    if previous != right {
        left = at
    }
    let end = it.find(|(_, g)| kind(g) != right).map_or(s.len(), |t| t.0);
    left..end
}

pub(super) const BOLD: u8 = 1;
pub(super) const ITALIC: u8 = 2;
pub(super) const UNDERLINE: u8 = 4;
#[derive(Default)]
struct Syntax {
    protected: Vec<Range<usize>>,
    pairs: Vec<Range<usize>>,
    under: Option<usize>,
    delimiters: Vec<Range<usize>>,
    marks: Vec<(Range<usize>, u8)>,
}
impl Syntax {
    fn walk(&mut self, node: &Node, s: &str, key: &str) {
        if let Some(p) = node.position()
            && p.start.offset >= 2
        {
            let a = p.start.offset - 2;
            let b = p.end.offset - 2;
            let raw = &s[a..b];
            match node {
                Node::InlineMath(_)
                | Node::InlineCode(_)
                | Node::Image(_)
                | Node::ImageReference(_) => {
                    self.protected.push(a..b);
                    return;
                }
                Node::Link(_) | Node::LinkReference(_) => {
                    if !raw.starts_with('[') {
                        self.protected.push(a..b);
                        self.delimiters.push(a..b);
                        return;
                    }
                    let end = node
                        .children()
                        .and_then(|v| v.last())
                        .and_then(|v| v.position())
                        .map_or(a + 1, |v| v.end.offset - 2);
                    self.protected.push(end..b)
                }
                Node::Strong(_) | Node::Emphasis(_) => {
                    let bold = matches!(node, Node::Strong(_));
                    let width = if bold { 2 } else { 1 };
                    self.protected.extend([a..a + width, b - width..b]);
                    if key.is_empty() {
                        let flag = if bold { BOLD } else { ITALIC };
                        self.marks
                            .extend([(a..a + width, flag), (b - width..b, flag)]);
                    }
                    if key == if bold { "b" } else { "i" } {
                        self.pairs.push(a..b)
                    }
                }
                Node::Html(_) if raw == "<u>" => self.under = Some(a),
                Node::Html(_) if raw == "</u>" => {
                    if let Some(start) = self.under.take() {
                        self.protected.extend([start..start + 3, a..b]);
                        if key.is_empty() {
                            self.marks
                                .extend([(start..start + 3, UNDERLINE), (a..b, UNDERLINE)]);
                        }
                        if key == "u" {
                            self.pairs.push(start..b)
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(children) = node.children() {
            for child in children {
                self.walk(child, s, key)
            }
        }
    }
}

// Ordinary lines keep the existing fast path. Mixed emphasis needs the
// same parsed pairs as the editing command, including its literal exclusions.
pub(super) fn markers(s: &str, cursor: Option<usize>) -> Vec<(Range<usize>, u8)> {
    let nested = s.contains("<u>")
        || s.match_indices('_').nth(1).is_some()
        || s.match_indices('*').nth(4).is_some();
    if !nested {
        return vec![];
    }
    let Some(root) = links::parse(&format!("x {s}")) else {
        return vec![];
    };
    let mut syntax = Syntax::default();
    syntax.walk(&root, s, "");
    let mut marks = syntax.marks;
    // Before sorting, the opening and closing markers of each run are adjacent.
    if let Some(at) = cursor {
        let mut kept = 0;
        for i in (0..marks.len()).step_by(2) {
            if !(marks[i].0.start..=marks[i + 1].0.end).contains(&at) {
                marks.swap(i, kept);
                marks.swap(i + 1, kept + 1);
                kept += 2;
            }
        }
        marks.truncate(kept);
    }
    marks.sort_by_key(|m| m.0.start);
    marks
}

pub(super) fn toggle(
    s: &str,
    selection: Range<usize>,
    key: &str,
    part: bool,
) -> Option<(String, Range<usize>)> {
    s.get(selection.clone())?;
    let caret = selection.is_empty();
    if caret && part {
        return None;
    }
    let (open, close) = match key {
        "b" => ("**", "**"),
        "i" => ("*", "*"),
        "u" => ("<u>", "</u>"),
        _ => return None,
    };
    let (a, b) = (selection.start, selection.end);
    let count = open.len();
    let mut syntax = Syntax::default();
    // The neutral prefix prevents Markdown from interpreting a leading
    // delimiter as a list, a rule or a standalone HTML block.
    if s.contains(['*', '_', '[', '\x60', '$', '\\', ':', '@', '<', '.']) {
        syntax.walk(&links::parse(&format!("x {s}"))?, s, key);
        if s.contains("\\(") {
            syntax
                .protected
                .extend(formula::scan(s).into_iter().map(|f| f.range))
        }
    }
    if syntax
        .protected
        .iter()
        .any(|r| [a, b].iter().any(|&v| r.start < v && v < r.end))
        || caret && syntax.delimiters.iter().any(|r| a == r.start || a == r.end)
    {
        return None;
    }
    if caret
        && let Some(prefix) = s[..a].strip_suffix(open)
        && let Some(suffix) = s[b..].strip_prefix(close)
        && (key == "u" || !prefix.ends_with('*') && !suffix.starts_with('*'))
    {
        let pos = prefix.len();
        return Some((format!("{prefix}{suffix}"), pos..pos));
    }
    for pair in &syntax.pairs {
        let (left, right) = (pair.start + count, pair.end - close.len());
        if a < pair.start || b > pair.end || caret && (a < left || b > right) {
            continue;
        }
        let mut out = s.to_owned();
        out.replace_range(right..pair.end, "");
        out.replace_range(pair.start..left, "");
        return Some((
            out,
            a.clamp(left, right) - count..b.clamp(left, right) - count,
        ));
    }
    let mut wrap = if caret {
        word(s, a)
    } else {
        let t = s[selection.clone()].trim();
        if t.is_empty() {
            return None;
        }
        let end = a + s[selection.clone()].trim_end().len();
        end - t.len()..end
    };
    let mut selected = if caret { selection } else { wrap.clone() };
    let mut out = s.to_owned();
    // Merge intersected underline pairs without changing which original
    // characters are selected, even for several disjoint underlined runs.
    if key == "u" && !caret {
        for pair in syntax.pairs.iter().rev() {
            if wrap.start >= pair.end || wrap.end <= pair.start {
                continue;
            }
            wrap.start = wrap.start.min(pair.start);
            wrap.end = wrap.end.max(pair.end) - open.len() - close.len();
            for tag in [
                pair.end - close.len()..pair.end,
                pair.start..pair.start + open.len(),
            ] {
                selected.start -= selected.start.saturating_sub(tag.start).min(tag.len());
                selected.end -= selected.end.saturating_sub(tag.start).min(tag.len());
                out.replace_range(tag, "");
            }
        }
    }
    out.insert_str(wrap.end, close);
    out.insert_str(wrap.start, open);
    Some((out, selected.start + count..selected.end + count))
}

#[derive(Debug)]
struct Changes {
    edits: Vec<(Range<usize>, String)>,
    selected: Range<usize>,
}
fn lines(doc: &Document, s: &str, sel: Range<usize>, key: &str) -> Changes {
    let first = doc.line_at(sel.start);
    let last = doc.line_at(sel.end);
    let mut delta = 0isize;
    let mut changes = Changes {
        edits: Vec::new(),
        selected: sel.clone(),
    };
    for n in first..=last {
        if n == last {
            changes.selected.end = sel.end.saturating_add_signed(delta);
        }
        let line = &doc.lines[n];
        if !matches!(doc.block(n), Some(Block::Line(_))) || first != last && line.is_empty() {
            continue;
        }
        let offset = line.start + PREFIX.find(&s[line.clone()]).unwrap().end();
        if sel.end < offset {
            continue;
        }
        let body = &s[offset..line.end];
        let range = sel.start.saturating_sub(offset)..sel.end.min(line.end) - offset;
        let Some((new, after)) = toggle(body, range, key, first != last) else {
            continue;
        };
        if n == first {
            changes.selected.start = offset + after.start
        }
        if n == last {
            changes.selected.end = (offset + after.end).saturating_add_signed(delta)
        }
        delta += new.len() as isize - body.len() as isize;
        // Keep unchanged source spans in the editor's existing buffer.
        let prefix = body
            .chars()
            .zip(new.chars())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        let suffix = body[prefix..]
            .chars()
            .rev()
            .zip(new[prefix..].chars().rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len_utf8())
            .sum::<usize>();
        changes.edits.push((
            offset + prefix..line.end - suffix,
            new[prefix..new.len() - suffix].to_owned(),
        ));
    }
    changes
}
impl Page {
    pub(super) fn toggle_emphasis(
        &mut self,
        editor: &Entity<EditorState>,
        key: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        let sel = editor.read(cx).selected_range();
        let Changes { edits, selected } = lines(&self.doc, &self.text, sel, key);
        if edits.is_empty() {
            return;
        }
        editor.update(cx, |e, cx| {
            e.end_undo_group();
            e.begin_undo_group();
            e.replace_ranges(edits, w, cx);
            e.set_selected_range(selected, cx);
            e.end_undo_group()
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, lines, toggle};
    #[test]
    fn words_carets_and_empty_delimiters() {
        for (s, n, k, expected, pos) in [
            ("abcdef ghi", 2, "b", "**abcdef** ghi", 4),
            ("abcdef ghi", 2, "i", "*abcdef* ghi", 3),
            ("abcdef ghi", 2, "u", "<u>abcdef</u> ghi", 5),
            ("", 0, "b", "****", 2),
            ("", 0, "u", "<u></u>", 3),
            ("a  bb", 2, "b", "a **** bb", 4),
            ("例子：测一下", 6, "b", "**例子**：测一下", 8),
            ("abc-def", 2, "b", "**abc**-def", 4),
            ("中x_1文", 5, "b", "中**x_1**文", 7),
            ("a\u{301}bc 5", 3, "i", "*a\u{301}bc* 5", 4),
        ] {
            let (result, r) = toggle(s, n..n, k, false).unwrap();
            assert_eq!(result, expected);
            assert_eq!(r, pos..pos);
            assert_eq!(toggle(&result, r, k, false), Some((s.to_owned(), n..n)));
        }
    }
    #[test]
    fn parsed_styles_and_selection() {
        for (s, range, k, out, selected) in [
            ("ab<u>cd</u>ef", 5..12, "u", "ab<u>cde</u>f", "cde"),
            ("<u>ab</u>cd<u>ef</u>", 4..15, "u", "<u>abcdef</u>", "bcde"),
            ("ab<u>*cd*</u>ef", 6..8, "u", "ab*cd*ef", "cd"),
            ("***word***", 3..7, "b", "*word*", "word"),
            ("**word**", 2..6, "i", "***word***", "word"),
            ("  ab  ", 0..6, "b", "  **ab**  ", "ab"),
            ("__abcdef__ ghi", 4..6, "b", "abcdef ghi", "cd"),
        ] {
            let (text, r) = toggle(s, range, k, false).unwrap();
            assert_eq!(text, out);
            assert_eq!(&text[r], selected);
        }
    }
    #[test]
    fn protected_syntax() {
        for s in [
            "a \x60token\x60 b",
            "a $token$ b",
            r"a \(token\) b",
            "a [x](token) b",
            "a <https://token.test> b",
            "a https://token.test b",
            "a ![token](figure.png)",
        ] {
            let at = s.find("token").unwrap() + 2;
            for key in ["b", "u", "i"] {
                assert!(toggle(s, at..at, key, false).is_none(), "{s}")
            }
        }
        assert!(toggle("**word**", 1..1, "i", false).is_none());
    }
    #[test]
    fn block_prefixes_and_endings() {
        let s = "## 标题一\r\n\r\n> 引文\r\n\r\n- [ ] 练习内容";
        let doc = Document::parse(s);
        let edits = lines(&doc, s, 0..s.len() - 6, "b");
        let mut out = s.to_string();
        for (r, v) in edits.edits.into_iter().rev() {
            out.replace_range(r, &v)
        }
        assert_eq!(
            out,
            "## **标题一**\r\n\r\n> **引文**\r\n\r\n- [ ] **练习**内容"
        );
        assert_eq!(
            &out[edits.selected],
            "标题一**\r\n\r\n> **引文**\r\n\r\n- [ ] **练习"
        );
    }
}
