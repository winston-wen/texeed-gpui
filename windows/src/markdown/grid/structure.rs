//! Table structure edits are expressed as permutations of the source fields.
//! Reparse before applying a change. Unfinished markup must not eat a separator.
use super::*;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(in crate::markdown) enum Alignment {
    #[default]
    Default,
    Left,
    Center,
    Right,
}

impl Alignment {
    pub(in crate::markdown) fn row(raw: &str) -> Vec<Self> {
        block::cells(raw, 0)
            .into_iter()
            .map(|r| {
                let field = &raw[r];
                match (field.starts_with(':'), field.ends_with(':')) {
                    (true, true) => Self::Center,
                    (true, false) => Self::Left,
                    (false, true) => Self::Right,
                    _ => Self::Default,
                }
            })
            .collect()
    }
    fn rule(self, width: Option<usize>) -> String {
        let left = matches!(self, Self::Left | Self::Center);
        let right = matches!(self, Self::Right | Self::Center);
        let n = width.map_or(3, |w| w - usize::from(left) - usize::from(right));
        format!(
            "{}{}{}",
            if left { ":" } else { "" },
            "-".repeat(n),
            if right { ":" } else { "" }
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(in crate::markdown) enum Action {
    Above,
    Below,
    Remove,
    Row(isize),
    Col(isize),
    Left,
    Right,
    RemoveCol,
    Align(Alignment),
    Size(usize, usize),
    Format,
    Delete,
}
impl Action {
    pub(in crate::markdown) fn enabled(self, r: usize, c: usize, rows: usize, cols: usize) -> bool {
        match self {
            Self::Above => r > 0,
            Self::Row(d) => r > 0 && r.checked_add_signed(d).is_some_and(|v| v > 0 && v < rows),
            Self::Col(d) => c.checked_add_signed(d).is_some_and(|v| v < cols),
            Self::Remove => rows > 1,
            Self::RemoveCol => cols > 1,
            Self::Size(h, w) => (2..=10000).contains(&h) && w > 0 && w <= 10000 / h,
            _ => true,
        }
    }
}

pub(in crate::markdown) fn address(
    cells: &[Vec<Range<usize>>],
    at: usize,
) -> Option<(usize, usize)> {
    cells.iter().enumerate().find_map(|(i, row)| {
        row.iter()
            .position(|r| at >= r.start && at <= r.end)
            .map(|j| (i, j))
    })
}
fn width(s: &str) -> usize {
    s.graphemes(true)
        .fold(0, |n, g| n + if g == "\t" { 4 - n % 4 } else { g.width() })
}
pub(in crate::markdown) fn restructure(
    doc: &Document,
    text: &str,
    at: usize,
    action: Action,
) -> Option<Edit> {
    let Block::Table { lines, cells } = doc.block(doc.line_at(at))? else {
        return None;
    };
    let (mut row, mut col) = address(cells, at)?;
    let range = doc.lines[lines.start].start..doc.lines[lines.end - 1].end;
    if matches!(action, Action::Delete) {
        return Some(change(range, ""));
    }
    let raw = |i: usize| &text[doc.lines[lines.start + i].clone()];
    let mut align = Alignment::row(raw(1));
    let count = align.len();
    if cells.iter().any(|r| r.len() > count) || !action.enabled(row, col, cells.len(), count) {
        return None;
    }
    let mut rows = (0..cells.len()).collect::<Vec<_>>();
    let mut cols = (0..count).collect::<Vec<_>>();
    const EMPTY: usize = usize::MAX;
    match action {
        Action::Above => rows.insert(row, EMPTY),
        Action::Below => {
            row += 1;
            rows.insert(row, EMPTY)
        }
        Action::Remove => {
            rows.remove(row);
            row = row.min(rows.len() - 1)
        }
        Action::Left => cols.insert(col, EMPTY),
        Action::Right => {
            col += 1;
            cols.insert(col, EMPTY)
        }
        Action::RemoveCol => {
            cols.remove(col);
            col = col.min(cols.len() - 1)
        }
        Action::Row(d) => {
            let old = rows.remove(row);
            row = row.checked_add_signed(d)?;
            rows.insert(row, old)
        }
        Action::Col(d) => {
            let old = cols.remove(col);
            col = col.checked_add_signed(d)?;
            cols.insert(col, old)
        }
        Action::Align(a) => align[col] = a,
        Action::Size(h, w) => {
            rows.resize(h, EMPTY);
            cols.resize(w, EMPTY);
            row = row.min(h - 1);
            col = col.min(w - 1)
        }
        Action::Format => (),
        Action::Delete => unreachable!(),
    }
    if rows.len() > 10000 / cols.len() {
        return None;
    }
    let field = |i: usize, j: usize| {
        cells
            .get(rows[i])
            .and_then(|r| r.get(cols[j]))
            .map_or("", |r| &text[r.clone()])
    };
    let align = cols
        .iter()
        .map(|&j| align.get(j).copied().unwrap_or_default())
        .collect::<Vec<_>>();
    let preserve = matches!(
        action,
        Action::Above | Action::Below | Action::Remove | Action::Row(_)
    );
    let widths = if matches!(action, Action::Format) {
        let widths = (0..cols.len())
            .map(|j| (0..rows.len()).fold(4, |n, i| n.max(width(field(i, j)))))
            .collect::<Vec<_>>();
        // One unusually wide field must not multiply memory use by every row.
        if widths.iter().sum::<usize>() > 32 * 1024 * 1024 / rows.len() {
            return None;
        }
        Some(widths)
    } else {
        None
    };
    let header = raw(0);
    let prefix = flow::Item::parse(header)
        .filter(|m| {
            header[m.width..].starts_with('|') && cells[0][0].start >= range.start + m.width
        })
        .map_or(&header[..header.len() - header.trim_start().len()], |m| {
            &header[..m.width]
        });
    let pad = &raw(1)[..raw(1).len() - raw(1).trim_start().len()];
    let mut out = String::with_capacity(range.len());
    for (i, &r) in rows.iter().enumerate() {
        if i > 0 {
            out.push('\n')
        }
        if preserve && r != EMPTY && (i != 0 || r == 0) {
            out.push_str(raw(if r == 0 { 0 } else { r + 1 }))
        } else {
            out.push_str(if i == 0 { prefix } else { pad });
            out.push('|');
            for (j, alignment) in align.iter().enumerate() {
                let s = field(i, j);
                let pad = widths.as_ref().map_or(0, |w| w[j] - width(s));
                let left = match alignment {
                    Alignment::Right => pad,
                    Alignment::Center => pad / 2,
                    _ => 0,
                };
                out.extend(std::iter::repeat_n(' ', left + 1));
                out.push_str(s);
                out.extend(std::iter::repeat_n(' ', pad - left + 1));
                out.push('|');
            }
        }
        if i == 0 {
            out.push('\n');
            if preserve {
                out.push_str(raw(1))
            } else {
                out.push_str(pad);
                out.push('|');
                for (j, a) in align.iter().enumerate() {
                    out.push(' ');
                    out.push_str(&a.rule(widths.as_ref().map(|w| w[j])));
                    out.push_str(" |");
                }
            }
        }
    }
    let check = Document::parse(&out);
    let parsed = check.table(0)?;
    if parsed.len() != rows.len() || Alignment::row(&out[check.lines[1].clone()]) != align {
        return None;
    }
    for (i, line) in parsed.iter().enumerate() {
        if line.len() > cols.len()
            || (0..cols.len()).any(|j| line.get(j).map_or("", |r| &out[r.clone()]) != field(i, j))
        {
            return None;
        }
    }
    let target = parsed[row].get(col).or_else(|| parsed[row].last())?;
    let at = range.start + target.start;
    Some(Edit {
        range,
        text: out,
        at,
        cell: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn insert_delete_resize_promote_short_row_and_keep_order() {
        let s = "a|b|c\n:-|:-:|-:\nx|y\nq|r|s";
        let doc = Document::parse(s);
        let run = |op| restructure(&doc, s, 0, op).unwrap().text;
        assert_eq!(run(Action::Remove), "| x | y |  |\n:-|:-:|-:\nq|r|s");
        assert!(run(Action::Left).starts_with("|  | a | b | c |\n| --- | :--- | :---: | ---: |"));
        assert!(run(Action::Right).starts_with("| a |  | b | c |"));
        assert!(run(Action::RemoveCol).starts_with("| b | c |"));
        assert!(run(Action::Col(2)).ends_with("| r | s | q |"));
        assert_eq!(run(Action::Size(2, 1)), "| a |\n| :--- |\n| x |");
        assert!(restructure(&doc, s, 0, Action::Above).is_none());
        let s = "a|b\n-|-\nx|y|z";
        assert!(restructure(&Document::parse(s), s, 0, Action::RemoveCol).is_none());
    }
    #[::core::prelude::v1::test]
    fn format_by_grid_width_and_retain_escapes() {
        let s = "| 中文 | 32 |\n| :-: | -: |\n| x | a\\|b |";
        let doc = Document::parse(s);
        let formatted = restructure(&doc, s, 2, Action::Format).unwrap().text;
        assert_eq!(
            formatted,
            "| 中文 |   32 |\n| :--: | ---: |\n|  x   | a\\|b |"
        );
        assert_eq!(
            restructure(&Document::parse(&formatted), &formatted, 2, Action::Format)
                .unwrap()
                .text,
            formatted
        );
        assert!(
            restructure(&doc, s, 2, Action::Align(Alignment::Default))
                .unwrap()
                .text
                .contains("| --- | ---: |")
        );
    }
}
