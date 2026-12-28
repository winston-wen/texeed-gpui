//! A separator belongs to the adjacent paragraphs. Cursor motion, switching
//! views and deletion must all use the same visible rows.
use super::*;
use edit::{Edit, change};

pub(super) fn quoted(s: &str) -> (usize, &str) {
    let mut depth = 0;
    let mut rest = s;
    while let Some(tail) = rest.trim_start_matches(' ').strip_prefix('>') {
        depth += 1;
        rest = tail.strip_prefix(' ').unwrap_or(tail);
    }
    (depth, rest)
}

impl Document {
    pub(super) fn snap(&self, text: &str, at: usize) -> usize {
        let n = self.line_at(at);
        if self.block(n).is_some() || n == 0 || n + 1 >= self.lines.len() {
            return at;
        }
        let prev = &self.lines[n - 1];
        let next = &self.lines[n + 1];
        if text[prev.clone()].trim().is_empty()
            || (!matches!(self.block(n - 1), Some(Block::Line(_)))
                && !text[next.clone()].trim().is_empty())
        {
            next.start
        } else {
            prev.end
        }
    }

    fn forward_peer(&self, text: &str, n: usize) -> Option<usize> {
        let line = |i: usize| &text[self.lines[i].clone()];
        let (depth, body) = quoted(line(n));
        if block::HEADER.is_match(body) {
            return None;
        }
        if depth > 0 && !block::LIST.is_match(body) {
            let peer = |i: usize| {
                if !matches!(self.block(i), Some(Block::Line(_))) {
                    return None;
                }
                let (d, tail) = quoted(line(i));
                (d == depth && !block::LIST.is_match(tail) && !block::HEADER.is_match(tail))
                    .then(|| self.lines[i].end - tail.len())
            };
            let end = peer(n + 1)?;
            if end == self.lines[n + 1].end
                && let Some(next) = peer(n + 2)
            {
                return Some(next);
            }
            return Some(end);
        }
        let a = block::LIST.captures(line(n))?;
        let b = block::LIST.captures(line(n + 1))?;
        (a[1].len() == b[1].len()
            && a[2].as_bytes().last() == b[2].as_bytes().last()
            && a.get(3).is_some() == b.get(3).is_some())
        .then(|| self.lines[n + 1].start + b.get(0).unwrap().end())
    }

    pub(super) fn join(&self, text: &str, at: usize, back: bool) -> Option<Edit> {
        let n = self.line_at(at);
        let row = &self.lines[n];
        if !matches!(self.block(n), Some(Block::Line(_)))
            || self.pending(n).is_some()
            || at != if back { row.start } else { row.end }
        {
            return None;
        }
        let direct = if back { n.checked_sub(1)? } else { n + 1 };
        let adjacent = self.lines.get(direct)?;
        if let Some(b) = self.block(direct) {
            if !back
                && matches!(b, Block::Line(_))
                && self.pending(direct).is_none()
                && let Some(end) = self.forward_peer(text, n)
            {
                return Some(change(at..end, ""));
            }
            return None;
        }
        let pos = self.blocks.partition_point(|b| b.end() <= direct);
        let other = if back {
            self.blocks[pos.checked_sub(1)?].end() - 1
        } else {
            self.blocks.get(pos)?.start()
        };
        if !matches!(self.block(other), Some(Block::Line(_))) || self.pending(other).is_some() {
            return None;
        }
        let (left, right) = (n.min(other), n.max(other));
        let mut from = self.lines[left].end;
        let mut to = self.lines[right].start;
        let visible_blank = |i| {
            matches!(self.block(i), Some(Block::Line(_)))
                && text[self.lines[i].clone()].trim().is_empty()
        };
        if visible_blank(right) && visible_blank(right + 1) {
            to = adjacent.start;
        } else if visible_blank(left) && left > 0 && visible_blank(left - 1) {
            from = adjacent.end;
        }
        Some(change(from..to, ""))
    }

    pub(super) fn math_selection(&self, sel: &Range<usize>) -> bool {
        let i = self.formulas.partition_point(|f| f.range.end <= sel.start);
        self.formulas.get(i).is_some_and(|f| {
            !f.value.display
                && f.body.start > f.range.start
                && f.body.start <= sel.start
                && sel.end <= f.body.end
        })
    }

    pub(super) fn paste_inline(&self, source: &str, sel: Range<usize>, text: &str) -> Option<Edit> {
        if !text.starts_with(['\n', '\r']) && !text.ends_with(['\n', '\r']) {
            return None;
        }
        if !self.math_selection(&sel)
            && !split::in_code(source, &self.lines[self.line_at(sel.start)], &sel)
        {
            return None;
        }
        let insert = text
            .trim_matches(['\r', '\n'])
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        Some(change(sel, insert))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn boundaries() {
        for n in 1..=6 {
            let s = format!("甲{}乙", "\n".repeat(n + 1));
            let d = Document::parse(&s);
            for j in 1..=n {
                let at = d.lines[j].start;
                assert_eq!(
                    d.snap(&s, at),
                    if j == 1 {
                        3
                    } else if j == n {
                        d.lines[n + 1].start
                    } else {
                        at
                    }
                );
            }
            for back in [true, false] {
                let op = d
                    .join(&s, if back { d.lines[n + 1].start } else { 3 }, back)
                    .unwrap();
                let mut edited = s.clone();
                edited.replace_range(op.range, &op.text);
                let remaining = match n {
                    1 | 2 => 0,
                    3 => 2,
                    _ => n,
                };
                assert_eq!(edited, format!("甲{}乙", "\n".repeat(remaining)));
            }
        }
    }
    #[::core::prelude::v1::test]
    fn peer_prefix() {
        for (s, expected) in [
            ("> 甲\n>\n> 乙", "> 甲乙"),
            ("> > 一\n> > 二", "> > 一二"),
            ("9. A\n10. B", "9. AB"),
            ("- [x] 甲\n- [ ] 乙", "- [x] 甲乙"),
            ("甲\n \t\n乙", "甲乙"),
        ] {
            let op = Document::parse(s)
                .join(s, s.find('\n').unwrap(), false)
                .unwrap();
            let mut result = s.to_string();
            result.replace_range(op.range, &op.text);
            assert_eq!(result, expected)
        }
        for s in ["> 甲\n> > 乙", "- A\n- [x] B", "- A\n  - B", "- A\n1. B"] {
            assert!(
                Document::parse(s)
                    .join(s, s.find('\n').unwrap(), false)
                    .is_none()
            )
        }
    }
    #[::core::prelude::v1::test]
    fn paste() {
        for s in ["- $abc$", "- \\(abc\\)", "A \x60abc\x60 B"] {
            let d = Document::parse(s);
            let a = s.find('b').unwrap();
            assert_eq!(d.math_selection(&(a..a + 1)), !s.contains('\x60'));
            assert_eq!(
                d.paste_inline(s, a..a + 1, "\r\n丙\r\n丁\r\n")
                    .unwrap()
                    .text,
                "丙\n丁"
            );
            assert_eq!(d.paste_inline(s, 0..1, "丙\r\n"), None);
        }
    }
}
