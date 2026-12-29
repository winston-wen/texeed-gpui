//! Convert all carets to one non-overlapping editor transaction. Positions in a
//! virtual tail use space columns, never invented offsets into the UTF-8 buffer.
use crate::source::tab_width;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Span {
    pub lo: usize,
    pub hi: usize,
    pub pad: usize,
    pub tail: usize,
}
impl Span {
    pub fn at(p: usize, padding: usize) -> Self {
        Self {
            lo: p,
            hi: p,
            pad: padding,
            tail: padding,
        }
    }
    pub fn range(self) -> Range<usize> {
        self.lo..self.hi
    }
    pub fn selected(self) -> bool {
        self.lo != self.hi || self.pad != self.tail
    }
    pub fn extend(self, b: Self) -> Self {
        Self {
            hi: b.hi,
            tail: b.tail,
            ..self
        }
    }
}
pub(super) fn add(spans: &mut Vec<Span>, mut span: Span) {
    spans.retain(|old| {
        if *old == span {
            return false;
        }
        if (span.lo < old.hi && old.lo < span.hi) || (span.lo == old.lo && span.pad == old.pad) {
            span = Span {
                lo: span.lo.min(old.lo),
                hi: span.hi.max(old.hi),
                ..Default::default()
            };
            return false;
        }
        true
    });
    spans.push(span);
}
pub(super) fn start(text: &str, pos: usize) -> usize {
    text[..pos].rfind('\n').map_or(0, |p| p + 1)
}
pub(super) fn end(text: &str, pos: usize) -> usize {
    text[pos..]
        .find(['\n', '\r'])
        .map_or(text.len(), |p| p + pos)
}
pub(super) fn snap(text: &str, pos: usize) -> usize {
    let pos = text.floor_char_boundary(pos.min(text.len()));
    if pos == text.len() || pos == 0 {
        return pos;
    }
    let a = start(text, pos);
    text[a..]
        .grapheme_indices(true)
        .map(|(i, _)| i + a)
        .take_while(|&p| p <= pos)
        .last()
        .unwrap_or(pos)
}
pub(super) fn prev(text: &str, pos: usize) -> usize {
    text[..pos]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}
pub(super) fn next(text: &str, pos: usize) -> usize {
    text[pos..]
        .graphemes(true)
        .next()
        .map_or(pos, |g| pos + g.len())
}
pub(super) fn clipboard(text: &str, spans: &[Span]) -> (String, Vec<Span>) {
    let lines = spans.iter().all(|r| !r.selected());
    let mut ranges = spans.to_vec();
    if lines {
        for r in &mut ranges {
            let last = end(text, r.lo);
            *r = Span {
                lo: start(text, r.lo),
                hi: next(text, last),
                ..Default::default()
            };
        }
    }
    ranges.sort_by_key(|s| s.lo);
    if lines {
        ranges.dedup();
    }
    let value = ranges
        .iter()
        .map(|s| &text[s.range()])
        .collect::<Vec<_>>()
        .join(if lines { "" } else { "\r\n" });
    (value, ranges)
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub(super) enum Op<'a> {
    Type(&'a str),
    Paste(&'a str),
    Back,
    Delete,
    Enter,
    Tab,
    Outdent,
}
struct Edit {
    src: Range<usize>,
    replacement: Option<String>,
    inner: Span,
    index: usize,
    pad: usize,
}
impl Edit {
    fn deletion(&self) -> bool {
        self.replacement.as_deref() == Some("") && !self.src.is_empty()
    }
}
fn plan(text: &str, s: Span, index: usize, op: Op) -> Edit {
    use Op::*;
    let a = s.lo;
    let mut change = Edit {
        src: s.range(),
        replacement: None,
        inner: Span::at(0, s.pad),
        index,
        pad: 0,
    };
    let prefix = &text[start(text, a)..a];
    if matches!(op, Back | Delete | Outdent) {
        if !s.selected() {
            if s.pad > 0 {
                change.inner = Span::at(0, s.pad - usize::from(op != Delete));
                return change;
            }
            match op {
                Back if a > 0 => {
                    change.src.start = prev(text, a);
                    if matches!(text.as_bytes().get(a - 1..=a), Some(b"{}" | b"[]")) {
                        change.src.end = a + 1;
                    }
                }
                Delete => change.src.end = next(text, a),
                Outdent => {
                    let count = if prefix.ends_with('\t') {
                        1
                    } else {
                        prefix
                            .bytes()
                            .rev()
                            .take(2)
                            .take_while(|&b| b == b' ')
                            .count()
                    };
                    change.src.start -= count;
                }
                _ => {}
            }
        }
        if !change.src.is_empty() {
            change.replacement = Some(String::new());
        }
        return change;
    }
    let mut caret = None;
    let insert = match op {
        Enter => {
            let line_end = end(text, a);
            let newline = if text[line_end..].starts_with("\r\n")
                || (line_end == text.len() && text.contains("\r\n"))
            {
                "\r\n"
            } else {
                "\n"
            };
            format!(
                "{newline}{}",
                &prefix[..prefix.len() - prefix.trim_start_matches([' ', '\t']).len()]
            )
        }
        Tab => " ".repeat(1 + (tab_width(prefix) - 1 + s.pad) % 2),
        Paste(v) => v.into(),
        Type(value) => {
            let mut escaped = false;
            let mut comment = false;
            for b in prefix.bytes() {
                if b == b'%' && !escaped {
                    comment = true;
                    break;
                }
                escaped = b == b'\\' && !escaped;
            }
            match value {
                "(" | "[" if escaped && !comment && !s.selected() && s.pad == 0 => {
                    let close = if value == "(" { r"\)" } else { r"\]" };
                    caret = Some(Span::at(1, 0));
                    if text[a..].starts_with(close) {
                        value.into()
                    } else {
                        format!("{value}{close}")
                    }
                }
                "}" | "]"
                    if !escaped
                        && !comment
                        && !s.selected()
                        && s.pad == 0
                        && text[a..].starts_with(value) =>
                {
                    change.inner = Span::at(1, 0);
                    return change;
                }
                "{" | "[" if !comment && !escaped => {
                    let close = if value == "{" { '}' } else { ']' };
                    caret = Some(Span {
                        lo: 1,
                        hi: 1 + s.hi - s.lo,
                        ..Default::default()
                    });
                    format!("{value}{}{close}", &text[s.range()])
                }
                _ => value.into(),
            }
        }
        _ => unreachable!(),
    };
    change.inner = caret.unwrap_or(Span::at(insert.len(), 0));
    if !insert.is_empty() {
        change.pad = s.pad;
    }
    change.replacement = Some(insert);
    change
}
pub(super) type Changes = Vec<(Range<usize>, String)>;
pub(super) fn transaction(text: &str, spans: &[Span], op: Op) -> (Changes, Vec<Span>) {
    let mut edits: Vec<_> = spans
        .iter()
        .enumerate()
        .map(|(i, &s)| plan(text, s, i, op))
        .collect();
    edits.sort_by_key(|e| (e.src.start, e.pad, e.src.end));
    let mut compact = Vec::<Edit>::with_capacity(edits.len());
    for e in edits {
        if e.deletion()
            && let Some(last) = compact.last_mut()
            && last.deletion()
            && e.src.start < last.src.end
        {
            last.src.end = last.src.end.max(e.src.end);
            last.index = last.index.max(e.index);
        } else {
            compact.push(e);
        }
    }
    let mut changes = vec![];
    let mut result = vec![];
    let mut shift = 0isize;
    let mut padding = (0, 0);
    for mut e in compact {
        let a = e.src.start;
        if padding.0 != a {
            padding = (a, 0);
        }
        let mut pos = a.saturating_add_signed(shift);
        if let Some(mut inserted) = e.replacement.take() {
            let spaces = e.pad.saturating_sub(padding.1);
            padding.1 = padding.1.max(e.pad);
            pos += spaces;
            if spaces > 0 {
                inserted.insert_str(0, &" ".repeat(spaces));
            }
            shift += inserted.len() as isize - e.src.len() as isize;
            if !inserted.is_empty() || !e.src.is_empty() {
                changes.push((e.src, inserted));
            }
        }
        e.inner.lo += pos;
        e.inner.hi += pos;
        result.push((e.index, e.inner));
    }
    result.sort_by_key(|(i, _)| *i);
    let mut next = vec![];
    for (_, r) in result {
        add(&mut next, r);
    }
    (changes, next)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn result(source: &str, spans: &[Span], op: Op) -> (String, Vec<Span>) {
        let (edits, after) = transaction(source, spans, op);
        let mut value = source.to_owned();
        for (r, s) in edits.into_iter().rev() {
            value.replace_range(r, &s);
        }
        for span in &after {
            assert!(value.get(span.range()).is_some());
        }
        (value, after)
    }
    #[test]
    fn multi_virtual_space_is_only_materialized_once() {
        let input = [Span::at(1, 5), Span::at(1, 2), Span::at(3, 0)];
        let (value, after) = result("x\ny", &input, Op::Type("甲"));
        assert_eq!(value, "x  甲   甲\ny甲");
        assert_eq!(after, [Span::at(12, 0), Span::at(6, 0), Span::at(17, 0)]);
        let (value, after) = result("x\ny", &input[..2], Op::Back);
        assert_eq!(value, "x\ny");
        assert_eq!(after, [Span::at(1, 4), Span::at(1, 1)]);
    }
    #[test]
    fn multi_handles_graphemes_pairs_and_reversed_primary() {
        let text = "甲👩‍💻\r\n乙";
        assert_eq!(snap(text, 7), 3);
        assert_eq!(prev(text, 14), 3);
        assert_eq!(next(text, 14), 16);
        let (cut, _) = result(text, &[Span::at(14, 0), Span::at(16, 0)], Op::Back);
        assert_eq!(cut, "甲乙");
        assert_eq!(
            result("a{}b", &[Span::at(2, 0), Span::at(3, 0)], Op::Back),
            ("ab".into(), vec![Span::at(1, 0)])
        );
        let (body, spans) = result("\\\n\\", &[Span::at(3, 0), Span::at(1, 0)], Op::Type("("));
        assert_eq!(body, "\\(\\)\n\\(\\)");
        assert_eq!(spans, [Span::at(7, 0), Span::at(2, 0)]);
    }
    #[test]
    fn multi_whole_line_cut_and_block_copy() {
        let (copied, ranges) = clipboard("one\r\ntwo", &[Span::at(2, 0), Span::at(1, 0)]);
        assert_eq!(copied, "one\r\n");
        assert_eq!(result("one\r\ntwo", &ranges, Op::Paste("")).0, "two");
        let selections = [
            Span::at(4, 0).extend(Span::at(5, 0)),
            Span::at(0, 0).extend(Span::at(1, 0)),
        ];
        assert_eq!(clipboard("abc\ndef", &selections).0, "a\r\nd");
        assert_eq!(
            result("abc\ndef", &selections, Op::Type("[")).0,
            "[a]bc\n[d]ef"
        );
    }
}
