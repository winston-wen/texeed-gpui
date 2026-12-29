//! The list owns the bullet. Its quoted paragraphs keep the content column even
//! on continuation lines without a bullet or without an explicit quote marker.
use super::*;
use flow::Item;
use paragraph::quoted;

#[derive(Clone, Copy, Debug)]
pub(super) struct Quote {
    pub row: usize,
    pub content: usize,
    pub outer: usize,
    pub inner: usize,
    pub level: usize,
    pub first: bool,
    marker_row: usize,
}
impl Quote {
    pub fn continuation(&self, doc: &Document, text: &str) -> String {
        let raw = &text[doc.lines[self.marker_row].clone()];
        let (_, body) = quoted(raw);
        if let Some(rest) = flow::continued_quote(body) {
            let outer = &raw[..raw.len() - body.len()];
            return format!("{outer}{rest}");
        }
        let mut prefix = raw[..raw.len() - body.len()].to_owned();
        if prefix.ends_with('>') {
            prefix.push(' ')
        }
        prefix
    }
}

pub(super) fn scan(
    text: &str,
    lines: &[Range<usize>],
    blocks: &[Block],
    levels: &mut Vec<(usize, usize)>,
) -> Vec<Quote> {
    let mut result = Vec::<Quote>::new();
    let mut columns = Vec::<usize>::new();
    for b in blocks {
        if matches!(b, Block::Code(_)) {
            columns.clear();
            continue;
        };
        let n = b.start();
        let raw = &text[lines[n].clone()];
        let (depth, body) = quoted(raw);
        let prior = result.last().filter(|p| p.row + 1 == n);
        let trimmed = body.trim_start_matches(' ');
        let spaces = body.len() - trimmed.len();
        if matches!(
            trimmed.as_bytes().first(),
            Some(b'-' | b'+' | b'*' | b'0'..=b'9')
        ) && let Some(item) = Item::parse(body)
            && !matches!(b,Block::Table{cells,..} if cells[0][0].start < lines[n].start + item.width)
        {
            while columns.last().is_some_and(|col| *col > item.indent) {
                columns.pop();
            }
            columns.push(item.column);
            levels.push((n, columns.len()));
            let (inner, tail) = quoted(&body[item.width..]);
            if inner > 0 {
                result.push(Quote {
                    row: n,
                    content: lines[n].end - tail.len(),
                    outer: depth,
                    inner,
                    level: columns.len(),
                    first: true,
                    marker_row: n,
                });
            }
            continue;
        }
        if spaces != 0
            && let Ok(index) = columns.binary_search(&spaces)
        {
            levels.push((n, index + 1));
            columns.truncate(index + 1);
        }
        let consumed = raw.len() - body.len();
        if depth > 0 {
            let prefix = &raw[..consumed];
            let mut offset = 0;
            for (outer, (i, _)) in prefix.match_indices('>').enumerate() {
                let spaces = i - offset;
                if let Ok(index) = columns.binary_search(&spaces) {
                    result.push(Quote {
                        row: n,
                        content: lines[n].start + consumed,
                        outer,
                        inner: depth - outer,
                        level: index + 1,
                        first: false,
                        marker_row: n,
                    });
                    break;
                }
                offset = i + 1 + usize::from(prefix[i + 1..].starts_with(' '));
            }
        } else if let Some(prev) = prior
            && !raw.trim().is_empty()
            && prev.content < lines[prev.row].end
            && !block::HEADER.is_match(raw)
        {
            result.push(Quote {
                row: n,
                content: lines[n].start,
                first: false,
                ..*prev
            });
        } else if !raw.is_empty() && !raw.starts_with(' ') {
            columns.clear();
        }
    }
    result
}
impl Document {
    pub(super) fn listed(&self, n: usize) -> Option<Quote> {
        let i = self.listed.binary_search_by_key(&n, |q| q.row).ok()?;
        Some(self.listed[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn lazy_quote_uses_the_parent_marker_and_stops_at_a_separator() {
        let source = "10. > 首行\n续行\n省略标记\n\n末段\n\n> 一般引用\n\n~~~\n- > 代码\n~~~";
        let doc = Document::parse(source);
        for n in 0..=2 {
            let q = doc.listed(n).unwrap();
            assert_eq!(q.continuation(&doc, source), "    > ");
            assert_eq!(q.first, n == 0);
        }
        for n in 3..doc.lines.len() {
            assert!(doc.listed(n).is_none())
        }
        let at = source.find("标记").unwrap();
        let op = doc.paste_quote(source, at..at, "甲\r\n乙").unwrap();
        assert_eq!(op.text, "甲\n    > 乙");
        assert_eq!(op.at, at + op.text.len());
    }

    #[::core::prelude::v1::test]
    fn guide_depth_and_body_columns_cover_mixed_containers() {
        let source = "- 父\n  - > 子项\n    > ![图](quote.png)\n\n> - > 内外\n>   > 续行";
        let doc = Document::parse(source);
        for (n, level, outer, body) in [
            (1, 2, 0, "子项"),
            (2, 2, 0, "![图](quote.png)"),
            (4, 1, 1, "内外"),
            (5, 1, 1, "续行"),
        ] {
            let q = doc.listed(n).unwrap();
            assert_eq!((q.level, q.outer, q.inner), (level, outer, 1));
            assert_eq!(&source[q.content..doc.lines[n].end], body);
            assert_eq!(doc.start_of_content(source, n), q.content);
        }
    }
}
