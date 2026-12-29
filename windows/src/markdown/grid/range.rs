//! A table selection is a pair of source offsets, but its replacement is
//! a sequence of field edits. Pipes, alignment and row breaks are not text.
use super::*;
use ::markdown::mdast::Node;

pub(super) struct Span<'a> {
    sel: Range<usize>,
    table: Range<usize>,
    rows: &'a [Vec<Range<usize>>],
    first: usize,
    last: usize,
    cols: usize,
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn retain(text: &str, mut cut: usize, prefix: bool) -> (usize, String) {
    let mut extra = String::new();
    if cut == 0 || cut == text.len() || !text.contains(['*', '_', '~']) {
        return (cut, extra);
    }
    let Some(tree) = links::parse(&format!("x {text}")) else {
        return (cut, extra);
    };
    let mut stack = vec![&tree];
    while let Some(n) = stack.pop() {
        if let Some(nodes) = n.children() {
            stack.extend(nodes)
        }
        let len = match n {
            Node::Emphasis(_) => 1,
            Node::Strong(_) => 2,
            Node::Delete(_) => 2,
            _ => continue,
        };
        let Some(p) = n.position() else { continue };
        let a = p.start.offset.saturating_sub(2);
        let b = p.end.offset.saturating_sub(2);
        if cut < a + len || cut + len > b {
            continue;
        }
        let Some(mark) = text.get(a..a + len) else {
            continue;
        };
        if prefix && cut == a + len {
            cut = a
        } else if !prefix && cut == b - len {
            cut = b
        } else if prefix {
            extra.insert_str(0, mark)
        } else {
            extra.push_str(mark)
        }
    }
    (cut, extra)
}

pub(super) fn paste_text(text: &str) -> String {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut s = String::new();
    for (n, line) in text.split('\n').enumerate() {
        if n > 0
            && !(s.ends_with('>')
                && block::BREAK
                    .find_iter(&s)
                    .last()
                    .is_some_and(|m| m.end() == s.len()))
        {
            s.push_str("<br />")
        }
        s.push_str(line)
    }
    s
}
impl<'a> Span<'a> {
    pub(super) fn new(doc: &'a Document, sel: Range<usize>) -> Option<Self> {
        let Block::Table { lines, cells } = doc.block(doc.line_at(sel.start))? else {
            return None;
        };
        let cols = cells.first()?.len();
        // The document already owns the row-major grid. Keep a borrowed view
        // instead of allocating another list during every pointer move.
        let find = |pos| {
            let row = cells.partition_point(|r| r.last().is_some_and(|f| f.end < pos));
            let col = cells
                .get(row)?
                .iter()
                .position(|r| r.start <= pos && pos <= r.end)?;
            Some(row * cols + col)
        };
        let first = find(sel.start)?;
        let last = find(sel.end)?;
        if last < first || cells.iter().any(|r| r.len() != cols) {
            return None;
        }
        Some(Self {
            first,
            last,
            sel,
            cols,
            rows: cells,
            table: doc.lines[lines.start].start..doc.lines[lines.end - 1].end,
        })
    }
    fn field(&self, i: usize) -> &Range<usize> {
        &self.rows[i / self.cols][i % self.cols]
    }
    pub(super) fn multiple(&self) -> bool {
        self.first != self.last
    }
    fn part(&self, i: usize) -> Range<usize> {
        self.field(i).start.max(self.sel.start)..self.field(i).end.min(self.sel.end)
    }
    pub(super) fn copy(&self, text: &str) -> (String, Option<String>) {
        let mut plain = String::new();
        let mut table = (self.first / self.cols == self.last / self.cols
            || (self.first.is_multiple_of(self.cols) && (self.last + 1).is_multiple_of(self.cols)))
        .then(|| String::from("<table><tr>"));
        for i in self.first..=self.last {
            if i != self.first {
                if i.is_multiple_of(self.cols) {
                    plain.push_str("\r\n");
                    if let Some(h) = &mut table {
                        h.push_str("</tr><tr>")
                    }
                } else {
                    plain.push('\t')
                }
            }
            let v = text[self.part(i)].replace("\\|", "|");
            plain.push_str(&v);
            if let Some(h) = &mut table {
                h.push_str("<td>");
                h.push_str(&escape_html(&v));
                h.push_str("</td>")
            }
        }
        (
            plain,
            table.map(|mut s| {
                s.push_str("</tr></table>");
                html::fragment(&s)
            }),
        )
    }
    fn checked(
        &self,
        text: &str,
        patches: &std::collections::BTreeMap<usize, String>,
        focus: usize,
        offset: usize,
    ) -> Option<Edit> {
        let mut out = String::new();
        let mut pos = self.table.start;
        for (&i, v) in patches {
            let f = self.field(i);
            out.push_str(text.get(pos..f.start)?);
            out.push_str(v);
            pos = f.end
        }
        out.push_str(&text[pos..self.table.end]);
        let doc = Document::parse(&out);
        let rows = doc.table(0)?;
        if rows.len() != self.rows.len() || rows.iter().any(|r| r.len() != self.cols) {
            return None;
        }
        for (i, r) in rows.iter().flatten().enumerate() {
            let expected = patches
                .get(&i)
                .map_or(&text[self.field(i).clone()], |s| s.trim());
            if out[r.clone()] != *expected {
                return None;
            }
        }
        let field = &rows[focus / self.cols][focus % self.cols];
        let dest = field.start + offset.min(field.len());
        if !out.is_char_boundary(dest) {
            return None;
        }
        Some(Edit {
            at: self.table.start + dest,
            range: self.table.clone(),
            text: out,
            cell: true,
        })
    }
    pub(super) fn replace(
        &self,
        text: &str,
        insert: &str,
        grid: Option<&[Vec<String>]>,
    ) -> Option<Edit> {
        let mut changes = std::collections::BTreeMap::new();
        let left = self.field(self.first);
        let right = self.field(self.last);
        let (mut a, mut b) = (self.sel.start - left.start, self.sel.end - right.start);
        let (mut close, mut open) = (String::new(), String::new());
        if self.multiple() {
            (a, close) = retain(&text[left.clone()], a, true);
            (b, open) = retain(&text[right.clone()], b, false);
        }
        let v = grid
            .and_then(|g| g.first()?.first())
            .map_or(insert, |s| s.as_str());
        let mut first = text[left.start..left.start + a].to_owned();
        first.push_str(&cell_input(v, &first));
        let mut caret = first.trim_start().len();
        first.push_str(&close);
        let suffix = format!("{open}{}", &text[right.start + b..right.end]);
        if self.multiple() {
            for i in self.first + 1..self.last {
                changes.insert(i, String::new());
            }
            changes.insert(self.last, suffix);
        } else {
            first.push_str(&suffix)
        }
        changes.insert(self.first, first);
        let mut focus = self.first;
        if let Some(rows) = grid {
            let c = self.first % self.cols;
            for (i, row) in rows
                .iter()
                .take((self.rows.len() * self.cols - self.first).div_ceil(self.cols))
                .enumerate()
            {
                for (j, entry) in row.iter().take(self.cols - c).enumerate() {
                    let k = self.first + i * self.cols + j;
                    if k == self.first {
                        continue;
                    }
                    let old = changes
                        .get(&k)
                        .map_or(&text[self.field(k).clone()], |s| s.as_str());
                    let insert = cell_input(entry, "");
                    caret = insert.trim_start().len();
                    focus = k;
                    changes.insert(k, format!("{insert}{old}"));
                }
            }
        }
        self.checked(text, &changes, focus, caret)
    }
    pub(super) fn style(&self, text: &str, k: &str) -> Option<(Edit, usize)> {
        let (left, right) = match k {
            "b" => ("**", "**"),
            "i" => ("*", "*"),
            _ => ("<u>", "</u>"),
        };
        let mut changes = std::collections::BTreeMap::new();
        let mut start = 0;
        let mut end = 0;
        for i in self.first..=self.last {
            let field = self.field(i);
            let r = self.part(i);
            let s = &text[field.clone()];
            let mut a = r.start - field.start;
            let mut b = r.end - field.start;
            if block::BREAK
                .find_iter(s)
                .any(|m| [a, b].iter().any(|&v| v > m.start() && v < m.end()))
            {
                return None;
            }
            if !r.is_empty() || !self.multiple() {
                if self.multiple() {
                    if i == self.first && s[..a].ends_with(left) && s[a..b].ends_with(right) {
                        b -= right.len()
                    }
                    if i == self.last && s[b..].starts_with(right) && s[a..b].starts_with(left) {
                        a += left.len()
                    }
                }
                let inner = &s[a..b];
                let value = if s[..a].ends_with(left) && s[b..].starts_with(right) {
                    let v = format!("{}{}{}", &s[..a - left.len()], inner, &s[b + right.len()..]);
                    a -= left.len();
                    b -= left.len();
                    v
                } else if inner.len() >= left.len() + right.len()
                    && inner.starts_with(left)
                    && inner.ends_with(right)
                {
                    let v = format!(
                        "{}{}{}",
                        &s[..a],
                        &inner[left.len()..inner.len() - right.len()],
                        &s[b..]
                    );
                    b -= left.len() + right.len();
                    v
                } else {
                    let v = format!("{}{left}{inner}{right}{}", &s[..a], &s[b..]);
                    a += left.len();
                    b += left.len();
                    v
                };
                changes.insert(i, value);
            }
            if i == self.first {
                start = a
            }
            if i == self.last {
                end = b
            }
        }
        let op = self.checked(text, &changes, self.first, start)?;
        let doc = Document::parse(&op.text);
        let at = op.range.start
            + doc.table(0)?[self.last / self.cols][self.last % self.cols].start
            + end;
        Some((op, at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn copy_cut_and_grid_paste_preserve_dividers() {
        let s = "| A | B |\n| :- | -: |\n| **上海** | 北京 |\n| 西安 | 3 |";
        let doc = Document::parse(s);
        let span = Span::new(&doc, s.find('海').unwrap()..s.find('京').unwrap()).unwrap();
        let (plain, h) = span.copy(s);
        assert_eq!(plain, "海**\t北");
        assert_eq!(html::parse(&h.unwrap()).unwrap(), [["海**", "北"]]);
        let op = span.replace(s, "|", None).unwrap();
        assert_eq!(
            op.text,
            "| A | B |\n| :- | -: |\n| **上\\|** | 京 |\n| 西安 | 3 |"
        );
        let op = span
            .replace(
                s,
                "",
                Some(&[vec!["a".into(), "b".into()], vec!["c".into(), "d".into()]]),
            )
            .unwrap();
        assert!(op.text.ends_with("| **上a** | b京 |\n| c西安 | d3 |"));
        assert!(op.text[op.at..].starts_with('3'));
        assert_eq!(paste_text("中\r\n南<br/>\n下"), "中<br />南<br/>下")
    }
    #[::core::prelude::v1::test]
    fn style_multiple_and_restore() {
        let s = "a|b\n-|-\n甲|乙";
        let doc = Document::parse(s);
        let span = Span::new(&doc, s.find('甲').unwrap()..s.len()).unwrap();
        let (op, end) = span.style(s, "b").unwrap();
        assert!(op.text.ends_with("**甲**|**乙**"));
        let doc = Document::parse(&op.text);
        let again = Span::new(&doc, op.at..end).unwrap();
        assert_eq!(again.style(&op.text, "b").unwrap().0.text, s)
    }
}
