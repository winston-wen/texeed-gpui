//! Paragraphs within quotes and lists. Prefixes are taken from source so a
//! continuation never acquires a checkbox, or a new bullet, by accident.
use super::*;
use block::{HEADER, LIST};
use edit::{Edit, change};
use paragraph::quoted;

pub(super) struct Item<'a> {
    pub indent: usize,
    pub marker: &'a str,
    pub task: Option<(usize, bool)>,
    pub width: usize,
    pub column: usize,
}
impl<'a> Item<'a> {
    pub fn parse(body: &'a str) -> Option<Self> {
        let c = LIST.captures(body)?;
        let mark = c.get(2)?;
        let rest = &body[mark.end()..];
        let padding = rest.len() - rest.trim_start_matches(' ').len();
        Some(Self {
            indent: c[1].len(),
            marker: mark.as_str(),
            task: c.get(3).map(|m| (m.start(), m.as_str() == " ")),
            width: c.get(0)?.end(),
            column: mark.end()
                + if (1..=4).contains(&padding) {
                    padding
                } else {
                    1
                },
        })
    }
    pub fn next(&self) -> String {
        let check = if self.task.is_some() && self.marker.len() == 1 {
            "[ ] "
        } else {
            ""
        };
        format!(
            "{}{} {check}",
            " ".repeat(self.indent),
            edit::next_number(self.marker)
        )
    }
}

fn prefix(raw: &str) -> String {
    let (_, body) = quoted(raw);
    let mut q = raw[..raw.len() - body.len()].to_owned();
    if q.ends_with('>') {
        q.push(' ')
    }
    q
}
pub(super) fn continued_quote(body: &str) -> Option<String> {
    let item = Item::parse(body)?;
    let after = &body[item.width..];
    if !after.starts_with('>') {
        return None;
    }
    Some(format!("{}{}", " ".repeat(item.column), prefix(after)))
}

impl Document {
    // A block on the marker line and a subsequent block in the same item
    // share a content column. The visible marker is never repeated on new rows.
    pub(super) fn block_column(&self, text: &str, n: usize) -> usize {
        let raw = &text[self.lines[n].clone()];
        Item::parse(raw)
            .or_else(|| self.parent(text, n))
            .map_or(0, |item| item.column)
    }

    // Find the actual parent marker instead of estimating it from the number
    // of spaces. Task brackets do not count towards the content column.
    pub(super) fn parent<'a>(&self, s: &'a str, n: usize) -> Option<Item<'a>> {
        let (depth, body) = quoted(&s[self.lines[n].clone()]);
        let spaces = body.len() - body.trim_start_matches(' ').len();
        if spaces == 0 {
            return None;
        }
        for row in self.lines[..n].iter().rev() {
            let (level, line) = quoted(&s[row.clone()]);
            if level != depth {
                return None;
            }
            if line.trim().is_empty() {
                continue;
            }
            if let Some(item) = Item::parse(line) {
                if item.column == spaces {
                    return Some(item);
                }
                if item.indent < spaces {
                    return None;
                }
            } else if !line.starts_with(' ') {
                return None;
            }
        }
        None
    }
    pub(super) fn separator(&self, text: &str, n: usize, soft: bool, end: bool) -> String {
        let raw = &text[self.lines[n].clone()];
        let (depth, body) = quoted(raw);
        let mut q = prefix(raw);
        if soft && let Some(header) = HEADER.captures(body) {
            let hashes = if end {
                String::new()
            } else {
                format!("{} ", &header[1])
            };
            return format!("\n{}\n{q}{hashes}", q.trim_end());
        }
        if let Some(listed) = self.listed(n) {
            q = listed.continuation(self, text);
        } else if let Some(item) = Item::parse(body) {
            if soft {
                return format!("\n{q}{}", " ".repeat(item.column));
            }
            return format!("\n{q}{}", item.next());
        } else if let Some(parent) = self.parent(text, n) {
            if soft {
                return format!("\n{q}{}", " ".repeat(parent.column));
            }
            return format!("\n{q}{}", parent.next());
        }
        if soft {
            format!("\n{q}")
        } else if depth > 0 || !q.is_empty() {
            format!("\n{}\n{q}", q.trim_end())
        } else {
            "\n\n".into()
        }
    }
    fn nonempty(&self, text: &str, i: usize) -> bool {
        self.lines
            .get(i)
            .is_some_and(|r| !text[r.clone()].trim().is_empty())
    }
    fn exit_item(&self, text: &str, n: usize, quote: &str, indent: usize) -> Edit {
        let prefix = format!("{quote}{}", " ".repeat(indent));
        let blank = if quote.is_empty() {
            &prefix
        } else {
            quote.trim_end()
        };
        let gap = n > 0 && self.nonempty(text, n - 1);
        let row = self.lines[n].clone();
        if gap && n + 1 == self.lines.len() && quote.is_empty() {
            return change(row, "");
        }
        let before = if gap {
            format!("{blank}\n")
        } else {
            String::new()
        };
        let after = if self.nonempty(text, n + 1) {
            format!("\n{blank}")
        } else {
            String::new()
        };
        let caret = row.start + before.len() + prefix.len();
        let mut op = change(row, format!("{before}{prefix}{after}"));
        op.at = caret;
        op
    }
    fn exit_quote(&self, text: &str, n: usize, quote: &str) -> Edit {
        let row = self.lines[n].clone();
        let outer = &quote[..quote.rfind('>').unwrap()];
        if n > 0 && &text[self.lines[n - 1].clone()] == quote.trim_end() {
            let spacer = if self.listed(n).is_some()
                && n >= 2
                && text[self.lines[n - 2].clone()].starts_with(outer)
            {
                outer
            } else {
                outer.trim_end()
            };
            return change(
                self.lines[n - 1].start..row.end,
                format!("{spacer}\n{outer}"),
            );
        }
        change(row, outer)
    }
    pub(super) fn continuation(
        &self,
        text: &str,
        n: usize,
        sel: &Range<usize>,
        soft: bool,
    ) -> Option<Edit> {
        let row = &self.lines[n];
        let raw = &text[row.clone()];
        let (depth, body) = quoted(raw);
        let quote = &raw[..raw.len() - body.len()];
        if sel.end > row.end || sel.start < row.start + quote.len() {
            return None;
        }
        if let Some(q) = self.listed(n)
            && sel.start >= q.content
        {
            if !soft && sel.is_empty() && q.content == row.end && raw.contains('>') {
                return Some(self.exit_quote(text, n, raw));
            }
            return Some(change(
                sel.clone(),
                self.separator(text, n, soft, sel.end == row.end),
            ));
        }
        if !soft && sel.is_empty() {
            if let Some(item) = Item::parse(body) {
                if item.width == body.len() {
                    return Some(self.exit_item(text, n, quote, item.indent));
                }
                if sel.start < row.start + quote.len() + item.width {
                    return None;
                }
            } else if depth > 0 && body.trim().is_empty() {
                return Some(self.exit_quote(text, n, quote));
            } else if depth == 0 && self.parent(text, n).is_none() {
                return None;
            }
        } else if !soft {
            return None;
        }
        Some(change(
            sel.clone(),
            self.separator(text, n, soft, sel.end == row.end),
        ))
    }
    pub(super) fn start_of_content(&self, text: &str, n: usize) -> usize {
        if let Some(q) = self.listed(n) {
            return q.content;
        }
        let row = &self.lines[n];
        let (_, body) = quoted(&text[row.clone()]);
        let offset = if let Some(i) = Item::parse(body) {
            i.width
        } else {
            self.parent(text, n).map_or(0, |i| i.column)
        };
        row.end - body.len() + offset
    }
    pub(super) fn erase_prefix(&self, text: &str, n: usize, at: usize) -> Option<Edit> {
        if !matches!(self.block(n), Some(Block::Line(_))) || self.pending(n).is_some() {
            return None;
        }
        let r = &self.lines[n];
        let raw = &text[r.clone()];
        let (depth, body) = quoted(raw);
        let quote = &raw[..raw.len() - body.len()];
        if let Some(q) = self.listed(n)
            && at == q.content
        {
            if !q.first
                && n > 0
                && let Some(prev) = self.listed(n - 1)
                && prev.inner == q.inner
                && prev.outer == q.outer
                && prev.level == q.level
                && prev.content < self.lines[n - 1].end
            {
                return Some(change(self.lines[n - 1].end..at, ""));
            }
            let keep = text[r.start..at].rfind('>')?;
            return Some(change(r.start + keep..at, ""));
        }
        if depth > 0 {
            if let Some(item) = Item::parse(body)
                && at == r.start + quote.len() + item.width
            {
                return Some(change(r.start + quote.len() + item.indent..at, ""));
            }
            if at != r.start + quote.len() {
                return None;
            }
            if body.is_empty() {
                return Some(self.exit_quote(text, n, quote));
            }
            if Item::parse(body).is_some() || HEADER.is_match(body) {
                return None;
            }
            if n > 0 {
                let prev = &self.lines[n - 1];
                let (level, prior) = quoted(&text[prev.clone()]);
                if level == depth
                    && !prior.trim().is_empty()
                    && !HEADER.is_match(prior)
                    && !LIST.is_match(prior)
                {
                    return Some(change(prev.end..at, ""));
                }
            }
            let mut end = r.end;
            let outer = &quote[..quote.rfind('>')?];
            let mut next = format!("{outer}{body}");
            for line in &self.lines[n + 1..] {
                let raw = &text[line.clone()];
                let (d, tail) = quoted(raw);
                if d != depth
                    || tail.trim().is_empty()
                    || LIST.is_match(tail)
                    || HEADER.is_match(tail)
                {
                    break;
                }
                let q = &raw[..raw.len() - tail.len()];
                next.push('\n');
                next.push_str(&q[..q.rfind('>')?]);
                next.push_str(tail);
                end = line.end;
            }
            let mut op = change(r.start..end, next);
            op.at = r.start + outer.len();
            return Some(op);
        }
        if at != self.start_of_content(text, n) || at == r.start {
            return None;
        }
        if let Some(item) = Item::parse(body) {
            let mut indent = item.indent;
            for row in self.lines[..n].iter().rev() {
                let prior = &text[row.clone()];
                if prior.trim().is_empty() {
                    continue;
                }
                if let Some(p) = Item::parse(prior) {
                    if p.indent > item.indent {
                        continue;
                    }
                    if p.indent == item.indent {
                        indent = p.column
                    }
                }
                break;
            }
            let before = if n > 0 && self.nonempty(text, n - 1) {
                "\n"
            } else {
                ""
            };
            let after = if indent == item.indent && self.nonempty(text, n + 1) {
                "\n"
            } else {
                ""
            };
            let mut op = change(
                r.clone(),
                format!("{before}{}{}{after}", " ".repeat(indent), &text[at..r.end]),
            );
            op.at = r.start + before.len() + indent;
            return Some(op);
        }
        let prev = (0..n).rev().find(|&j| self.nonempty(text, j))?;
        matches!(self.block(prev), Some(Block::Line(_)))
            .then(|| change(self.lines[prev].end..at, ""))
    }

    pub(super) fn paste_quote(&self, s: &str, sel: Range<usize>, insert: &str) -> Option<Edit> {
        if !insert.contains(['\n', '\r']) {
            return None;
        }
        let n = self.line_at(sel.start);
        let r = &self.lines[n];
        if !matches!(self.block(n), Some(Block::Line(_)))
            || sel.end > r.end
            || sel.start < self.start_of_content(s, n)
        {
            return None;
        }
        let raw = &s[r.clone()];
        let (depth, body) = quoted(raw);
        let mut prefix = prefix(raw);
        let mut suffix = String::new();
        if let Some(q) = self.listed(n) {
            prefix = q.continuation(self, s)
        } else if depth > 0 {
            let item = Item::parse(body)?;
            if sel.end < r.end {
                suffix = format!("\n{prefix}{}", item.next())
            }
            prefix.push_str(&" ".repeat(item.indent + item.marker.len() + 1));
        } else {
            return None;
        }
        let mut insert = multiline(insert, &prefix)?;
        let caret = sel.start + insert.len();
        insert.push_str(&suffix);
        let mut op = change(sel, insert);
        op.at = caret;
        Some(op)
    }
}
fn multiline(insert: &str, prefix: &str) -> Option<String> {
    let text = insert.replace("\r\n", "\n").replace('\r', "\n");
    if prefix.len().saturating_mul(text.matches('\n').count()) > 4_000_000 {
        return None;
    }
    Some(text.replace('\n', &format!("\n{prefix}")))
}

// Two edits can yield identical source but different paragraph boundaries.
// The editor restores this state with the transaction that made the line.
pub(super) struct Pending {
    row: usize,
    at: usize,
    exit: Option<(String, bool)>,
}
impl Pending {
    pub(super) fn new(doc: &Document, text: &str, n: usize, soft: bool, op: &Edit) -> Option<Self> {
        let line = &doc.lines[n];
        let end = doc.line_at(op.range.end);
        if !soft
            && let Some(q) = doc.listed(end)
            && q.content == op.range.end
            && line.start == op.range.start
        {
            let prefix = op.text.rsplit('\n').next()?;
            return (!prefix.is_empty()).then(|| Self {
                row: n + op.text.matches('\n').count(),
                at: op.at,
                exit: Some((prefix.to_owned(), false)),
            });
        }
        if !matches!(doc.block(n), Some(Block::Line(_)))
            || op.range.end != line.end
            || op.range.start < line.start
        {
            return None;
        }
        let mut row = n;
        let mut exit = None;
        if soft {
            if op.at != op.range.start + op.text.len() || !op.text.starts_with('\n') {
                return None;
            }
            row += op.text.matches('\n').count();
        } else {
            let raw = &text[line.clone()];
            let (_, body) = quoted(raw);
            let item = Item::parse(body)?;
            if item.width != body.len() {
                return None;
            }
            let quote = &raw[..raw.len() - body.len()];
            let prefix = format!("{quote}{}", " ".repeat(item.indent));
            let deferred = op.text.is_empty()
                && n > 0
                && n + 1 == doc.lines.len()
                && doc.nonempty(text, n - 1);
            if !deferred && prefix.is_empty() {
                return None;
            }
            exit = Some((prefix, deferred));
            row += op.text[..op.at - op.range.start].matches('\n').count();
        }
        Some(Self {
            row,
            at: op.at,
            exit,
        })
    }
    pub(super) fn row(&self) -> usize {
        self.row
    }
    pub(super) fn write(&self, sel: &Range<usize>, text: &str) -> Option<(String, usize)> {
        if !sel.is_empty() || sel.start != self.at || text.is_empty() {
            return None;
        }
        let (prefix, defer) = self.exit.as_ref()?;
        if !defer && !text.contains(['\n', '\r']) {
            return None;
        }
        let mut value = multiline(text, prefix)?;
        if *defer {
            value.insert_str(0, &format!("{prefix}\n{prefix}"))
        }
        let at = self.at + value.len();
        Some((value, at))
    }
}
impl Page {
    pub(super) fn remove_break(&self, at: usize) -> Option<Edit> {
        let pending = self.geometry.continuation.borrow();
        let p = pending.as_ref()?;
        if p.exit.is_some() || p.at != at || self.doc.live != Some(p.row) {
            return None;
        }
        Some(change(self.doc.lines[p.row.checked_sub(1)?].end..at, ""))
    }
    pub(super) fn leave_break(&mut self, at: usize) {
        if let Some(row) = self.doc.live
            && self.doc.line_at(at) != row
            && self
                .geometry
                .continuation
                .borrow()
                .as_ref()
                .is_some_and(|p| p.exit.is_none())
        {
            self.geometry.continuation.take();
            if self.text[self.doc.lines[row].clone()].trim().is_empty() {
                self.rebuild(self.text.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(before: &str, soft: bool, want: &str) {
        let at = before.find('|').unwrap();
        let mut s = before.replace('|', "");
        let doc = Document::parse(&s);
        let op = edit::enter(&doc, &s, at..at, soft);
        s.replace_range(op.range, &op.text);
        s.insert(op.at, '|');
        assert_eq!(s, want, "{before}");
    }
    #[::core::prelude::v1::test]
    fn continuations() {
        for (head, tail) in [
            ("", ""),
            ("> ", "> "),
            ("> > ", "> > "),
            ("- ", "  "),
            ("- [x] ", "  "),
            ("10. ", "    "),
            ("> - ", ">   "),
            ("- 父\n  1. ", "     "),
            ("- 父\n  - 子\n    1. 第三层\n       - ", "         "),
            ("- 现有\n  ", "  "),
        ] {
            check(
                &format!("{head}正文|\n\n尾段"),
                true,
                &format!("{head}正文\n{tail}|\n\n尾段"),
            );
            check(
                &format!("{head}|正文\n\n尾段"),
                true,
                &format!("{head}\n{tail}|正文\n\n尾段"),
            );
        }
        for (a, b) in [
            ("## 标|题", "## 标\n\n## |题"),
            ("## 标题|", "## 标题\n\n|"),
            ("- [x] 甲|乙", "- [x] 甲\n  |乙"),
            ("- > 甲|乙", "- > 甲\n  > |乙"),
            ("10. **甲|乙**", "10. **甲**\n    |**乙**"),
        ] {
            check(a, true, b);
        }
    }
    #[::core::prelude::v1::test]
    fn new_item_or_exit() {
        for (a, b) in [
            ("- [x] 甲\n  Z\n  Q|乙", "- [x] 甲\n  Z\n  Q\n- [ ] |乙"),
            ("999999999. 末项|", "999999999. 末项\n1. |"),
            ("10. 正文\n    续行|", "10. 正文\n    续行\n11. |"),
            ("> - [x] 甲|乙", "> - [x] 甲\n> - [ ] |乙"),
            ("- 第一项\n- |", "- 第一项\n|"),
            ("- 第一项\n- |\n下段", "- 第一项\n\n|\n\n下段"),
            ("> 甲|乙", "> 甲\n>\n> |乙"),
            ("> > 甲\n> >\n> > |", "> > 甲\n>\n> |"),
            ("> - 项\n> - |", "> - 项\n>\n> |"),
        ] {
            check(a, false, b)
        }
    }
    #[::core::prelude::v1::test]
    fn move_descendants() {
        for (s, n, want) in [
            (
                "10. 父\n11. 子\n    续\n    - 孙\n12. 另",
                1,
                "10. 父\n    1. 子\n       续\n       - 孙\n12. 另",
            ),
            ("- 父\n  2) 子\n3. 新", 2, "- 父\n  2) 子\n  1. 新"),
            ("- 父\n  2. 子\n3. 新", 2, "- 父\n  2. 子\n  3. 新"),
        ] {
            let doc = Document::parse(s);
            let at = doc.lines[n].end;
            let op = edit::indent(&doc, s, n, at..at, false).unwrap();
            let mut next = s.to_owned();
            next.replace_range(op.range, &op.text);
            assert_eq!(next, want);
            assert_eq!(op.at, Document::parse(&next).lines[n].end);
        }
    }
    #[::core::prelude::v1::test]
    fn quote_paste() {
        let s = "> - [x] 甲乙";
        let at = s.find('乙').unwrap();
        let op = Document::parse(s).paste_quote(s, at..at, "B\r\nC").unwrap();
        assert_eq!(op.text, "B\n>   C\n> - [ ] ");
        assert_eq!(op.at, at + 7);
    }
}
