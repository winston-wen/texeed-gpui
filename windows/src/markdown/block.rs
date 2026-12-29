//! Ranges always refer to the canonical editor buffer, including the bytes
//! which disappear when a heading, table or inline style is typeset.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
pub(super) static LIST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^( *)([-+*]|[0-9]{1,9}[.)])(?:[ \t]+|$)(?:\[([ xX])\](?:[ \t]+|$))?").unwrap()
});
pub(super) static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").unwrap());
pub(super) static HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^ {0,3}(#{1,6})(?:[ \t]+|$)").unwrap());
#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) enum Block {
    Line(usize),
    Code(Range<usize>),
    Equation {
        lines: Range<usize>,
        token: usize,
    },
    Table {
        lines: Range<usize>,
        cells: Vec<Vec<Range<usize>>>,
    },
}
impl Block {
    pub fn start(&self) -> usize {
        match self {
            Self::Line(l) => *l,
            Self::Code(lines) | Self::Equation { lines, .. } | Self::Table { lines, .. } => {
                lines.start
            }
        }
    }
    pub fn end(&self) -> usize {
        match self {
            Self::Line(l) => *l + 1,
            Self::Code(lines) | Self::Equation { lines, .. } | Self::Table { lines, .. } => {
                lines.end
            }
        }
    }
}
pub(super) fn fence(raw: &str) -> Option<&str> {
    fences::opening(raw).map(|(_, m)| m)
}
// Count unmatched openings with the same delimiter rules used in Document.
// An opening with a language name starts a new block, never closes an earlier one.
pub(crate) fn open_fences(source: &str) -> usize {
    let mut count = 0;
    let mut last: Option<(&str, &str)> = None;
    for line in source.lines() {
        let Some((prefix, mark)) = fences::opening(line) else {
            continue;
        };
        if let Some((left, prev)) = last {
            if !mark.starts_with(prev) {
                continue;
            }
            if fences::closing(line, left, prev) {
                last = None;
                count -= 1;
                continue;
            }
        }
        last = Some((prefix, mark));
        count += 1;
    }
    count
}
pub(super) fn cells(raw: &str, start: usize) -> Vec<Range<usize>> {
    let mut cuts = vec![];
    let mut escape = false;
    let mut ticks = 0usize;
    for (i, b) in raw.bytes().enumerate() {
        if !escape && b == b'\x60' && (i == 0 || raw.as_bytes()[i - 1] != b'\x60') {
            let n = raw.as_bytes()[i..]
                .iter()
                .take_while(|c| **c == b'\x60')
                .count();
            if ticks == n {
                ticks = 0
            } else if ticks == 0 && raw[i + n..].contains(&raw[i..i + n]) {
                ticks = n
            }
        }
        if !escape && b == b'|' && ticks == 0 {
            cuts.push(i)
        }
        escape = b == b'\\' && !escape;
    }
    if cuts.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    let mut a = 0;
    for b in cuts.into_iter().chain([raw.len()]) {
        let s = &raw[a..b];
        if !(s.trim().is_empty() && (a == 0 || b == raw.len())) {
            let l = if s.trim().is_empty() {
                a + s.chars().next().map_or(0, char::len_utf8)
            } else {
                a + s.len() - s.trim_start().len()
            };
            let r = l + s.trim().len();
            out.push(start + l..start + r)
        }
        a = b + 1;
    }
    out
}
fn rule(s: &str) -> bool {
    let mid = s.trim_matches(':');
    !mid.is_empty() && mid.bytes().all(|c| c == b'-')
}
#[derive(Default, Debug)]
pub(super) struct Document {
    pub lines: Vec<Range<usize>>,
    pub blocks: Vec<Block>,
    pub formulas: Vec<formula::Entry>,
    pub drafts: Vec<fences::Draft>,
    pub pending: Vec<Range<usize>>,
    pub pictures: Vec<picture::Picture>,
    pub colors: ink::Cache,
    pub live: Option<usize>,
    pub listed: Vec<list_quote::Quote>,
    levels: Vec<(usize, usize)>,
}
impl Document {
    pub fn parse(text: &str) -> Self {
        Self::updated(text, None)
    }
    pub fn updated(text: &str, page: Option<&Page>) -> Self {
        let mut lines = vec![];
        let mut pos = 0;
        for s in text.split('\n') {
            lines.push(pos..pos + s.trim_end_matches('\r').len());
            pos += s.len() + 1
        }
        let line = |i: usize| &text[lines[i].clone()];
        let drafts = page
            .map(|p| fences::update(p, &lines, text))
            .unwrap_or_default();
        let masked = fences::mask(text, &lines, &drafts);
        let pending = fences::reserved(&lines, text, &masked, &drafts);
        let pictures = picture::scan(&masked);
        let mut formulas = formula::scan(&masked);
        formulas.retain(|f| {
            let pos = pictures.partition_point(|p| p.range.end <= f.range.start);
            pictures
                .get(pos)
                .is_none_or(|p| p.range.start >= f.range.end)
        });
        let live = page.and_then(|p| p.geometry.continuation.borrow().as_ref().map(|v| v.row()));
        let mut blocks = vec![];
        let mut i = 0;
        let len = lines.len();
        while i < len {
            if let Some(rows) = pending
                .get(pending.partition_point(|r| r.end <= i))
                .filter(|r| r.start == i)
            {
                blocks.extend(rows.clone().map(Block::Line));
                i = rows.end;
                continue;
            }
            if line(i).trim().is_empty() {
                let first = i;
                while i < len && line(i).trim().is_empty() {
                    i += 1
                }
                let before = matches!(blocks.last(), Some(Block::Code(_)))
                    || pending.iter().any(|r| r.end == first);
                let after = i < len && fence(line(i)).is_some();
                for j in first..i {
                    // The nearest separator on either side is spacing. The last line at
                    // EOF remains a caret target so Enter can start another paragraph.
                    if live == Some(j)
                        || (j == first && before)
                        || (j + 1 == i && after)
                        || ((j > first || first == 0) && (j + 1 < i || i == len))
                    {
                        blocks.push(Block::Line(j))
                    }
                }
                if i == len && blocks.last().is_none_or(|b| b.end() != len) {
                    blocks.push(Block::Line(len - 1))
                }
                continue;
            }
            if let Some((prefix, open)) = fences::opening(&masked[lines[i].clone()]) {
                let end = (i + 1..len)
                    .find(|&j| fences::closing(&masked[lines[j].clone()], prefix, open));
                if let Some(end) = end {
                    blocks.push(Block::Code(i..end + 1));
                    i = end + 1;
                    continue;
                }
            }
            let token = formulas.partition_point(|f| f.range.start < lines[i].start);
            if let Some(f) = formulas.get(token)
                && f.value.display
                && f.range.start < lines[i].end
                && {
                    let head = &text[lines[i].start..f.range.start];
                    head.trim().is_empty()
                        || flow::Item::parse(line(i)).is_some_and(|m| m.width == head.len())
                }
            {
                let end = lines.partition_point(|l| l.start < f.range.end);
                if text[f.range.end..lines[end - 1].end].trim().is_empty() {
                    blocks.push(Block::Equation {
                        lines: i..end,
                        token,
                    });
                    i = end;
                    continue;
                }
            }
            if i + 1 < len && line(i).contains('|') && line(i + 1).contains('|') {
                let divider = cells(line(i + 1), lines[i + 1].start);
                let mut header = cells(line(i), lines[i].start);
                // A leading list marker before the opening pipe isn't a field.
                // Keep a literal "-" header when the divider counts it as a cell.
                if header.len() == divider.len() + 1
                    && let Some(item) = flow::Item::parse(line(i))
                    && line(i)[item.width..].starts_with('|')
                {
                    header.remove(0);
                }
                if !header.is_empty()
                    && header.len() == divider.len()
                    && divider.iter().all(|r| rule(&text[r.clone()]))
                {
                    let start = i;
                    let mut rows = vec![header];
                    i += 2;
                    while i < len && line(i).contains('|') {
                        let row = cells(line(i), lines[i].start);
                        if row.is_empty() {
                            break;
                        }
                        rows.push(row);
                        i += 1
                    }
                    blocks.push(Block::Table {
                        lines: start..i,
                        cells: rows,
                    });
                    continue;
                }
            }
            blocks.push(Block::Line(i));
            i += 1
        }
        let mut levels = Vec::new();
        Self {
            listed: list_quote::scan(text, &lines, &blocks, &mut levels),
            levels,
            lines,
            drafts,
            pending,
            blocks,
            formulas,
            pictures,
            colors: ink::Cache::default(),
            live,
        }
    }
    pub fn beside_fence(&self, n: usize) -> bool {
        self.lines.get(n).is_some_and(Range::is_empty)
            && matches!(self.block(n), Some(Block::Line(_)))
            && (self.pending.iter().any(|r| r.end == n || r.start == n + 1)
                || n.checked_sub(1)
                    .is_some_and(|p| matches!(self.block(p), Some(Block::Code(_))))
                || matches!(self.block(n + 1), Some(Block::Code(_))))
    }
    pub fn line_at(&self, offset: usize) -> usize {
        self.lines
            .partition_point(|r| r.start <= offset)
            .saturating_sub(1)
    }
    pub fn block(&self, line: usize) -> Option<&Block> {
        self.blocks
            .get(self.blocks.partition_point(|b| b.end() <= line))
            .filter(|b| b.start() <= line)
    }
    pub fn list_level(&self, n: usize) -> usize {
        self.levels
            .binary_search_by_key(&n, |entry| entry.0)
            .map_or(0, |i| self.levels[i].1)
    }
    pub fn table(&self, offset: usize) -> Option<&[Vec<Range<usize>>]> {
        let Block::Table { cells, .. } = self.block(self.line_at(offset))? else {
            return None;
        };
        Some(cells)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn editable_blanks() {
        for empty in 1usize..8 {
            let doc = Document::parse(&format!("甲{}乙", "\n".repeat(empty + 1)));
            assert_eq!(doc.blocks.len(), 2 + empty.saturating_sub(2));
            for (j, b) in doc
                .blocks
                .iter()
                .enumerate()
                .take(doc.blocks.len() - 1)
                .skip(1)
            {
                assert_eq!(*b, Block::Line(j + 1))
            }
        }
    }
    #[::core::prelude::v1::test]
    fn table_source_spans() {
        let text = "| 甲 | 名称 |\n| :--- | ---: |\n| a\\|b | \x60a|b\x60<br />c |";
        let doc = Document::parse(text);
        let rows = doc.table(4).unwrap();
        assert_eq!(&text[rows[1][1].clone()], "\x60a|b\x60<br />c");
        assert_eq!(&text[rows[1][0].clone()], "a\\|b");
    }
}
