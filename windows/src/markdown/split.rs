//! Enter inside a formatted run has to preserve every enclosing delimiter.
//! Work inside-out on source slices, so titles, emphasis and reference spelling
//! survive without serializing the rest of the document.
use super::*;
use ::markdown::mdast::Node;
use edit::{Edit, change};

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Code,
    Link,
    Style,
}
struct Span {
    range: Range<usize>,
    body: Range<usize>,
    kind: Kind,
}
fn spans(n: &Node, s: &str, sel: &Range<usize>, out: &mut Vec<Span>) {
    let Some(p) = n.position() else { return };
    let r = p.start.offset..p.end.offset;
    if sel.start <= r.start || sel.end >= r.end {
        return;
    }
    let raw = &s[r.clone()];
    let marker = match n {
        Node::InlineCode(_) => Some((Kind::Code, raw.len() - raw.trim_start_matches('\x60').len())),
        Node::Strong(_) => Some((Kind::Style, 2)),
        Node::Emphasis(_) => Some((Kind::Style, 1)),
        Node::Delete(_) => Some((Kind::Style, raw.len() - raw.trim_start_matches('~').len())),
        _ => None,
    };
    if let Some((kind, width)) = marker
        && width > 0
        && r.len() >= 2 * width
    {
        let body = r.start + width..r.end - width;
        if body.start <= sel.start && sel.end <= body.end {
            out.push(Span {
                range: r,
                body,
                kind,
            });
        }
    } else if matches!(n, Node::Link(_) | Node::LinkReference(_)) && raw.starts_with('[') {
        let end = n
            .children()
            .and_then(|v| v.last())
            .and_then(|v| v.position())
            .map_or(r.start + 1, |v| v.end.offset);
        let body = r.start + 1..end;
        if s.get(end..).is_some_and(|t| t.starts_with(']')) {
            out.push(Span {
                range: r,
                body,
                kind: Kind::Link,
            })
        }
    }
    if let Some(children) = n.children() {
        for child in children {
            spans(child, s, sel, out);
        }
    }
}

pub(super) fn in_code(s: &str, row: &Range<usize>, sel: &Range<usize>) -> bool {
    let part = &s[row.clone()];
    if sel.end > row.end || !part.contains('\x60') {
        return false;
    }
    let Some(root) = links::parse(part) else {
        return false;
    };
    let mut layers = Vec::new();
    spans(
        &root,
        part,
        &(sel.start - row.start..sel.end - row.start),
        &mut layers,
    );
    layers.iter().any(|it| it.kind == Kind::Code)
}

fn separator(row: &str, soft: bool) -> String {
    let (count, rest) = paragraph::quoted(row);
    let mut prefix = row[..row.len() - rest.len()].to_owned();
    if prefix.ends_with('>') {
        prefix.push(' ');
    }
    if let Some(c) = block::LIST.captures(rest) {
        if soft {
            return format!("\n{prefix}{}", " ".repeat(c[1].len() + c[2].len() + 1));
        }
        let task = if c.get(3).is_some() { "[ ] " } else { "" };
        return format!("\n{prefix}{}{} {task}", &c[1], edit::next_number(&c[2]));
    }
    if soft {
        return format!("\n{prefix}");
    }
    if count > 0 {
        format!("\n{}\n{prefix}", prefix.trim_end())
    } else {
        "\n\n".into()
    }
}

pub(super) fn formatted(
    s: &str,
    row: &Range<usize>,
    sel: &Range<usize>,
    soft: bool,
) -> Option<Edit> {
    if sel.end > row.end {
        return None;
    }
    let line = &s[row.clone()];
    if !line.contains(['\x60', '[', '*', '_', '~', '<']) {
        return None;
    }
    let mut layers = vec![];
    let base = if line.contains("][") { 0 } else { row.start };
    let part = if line.contains("][") { s } else { line };
    spans(
        &links::parse(part)?,
        part,
        &(sel.start - base..sel.end - base),
        &mut layers,
    );
    let split = separator(line, soft);
    let mut from = sel.start - base;
    let mut to = sel.end - base;
    if from == to
        && let Some(label) = layers
            .iter()
            .rev()
            .find(|l| l.kind == Kind::Link && l.body.contains(&from))
        && !layers.iter().any(|l| l.kind == Kind::Code)
    {
        let prefix = &part[label.body.start..from];
        if (prefix.len() - prefix.trim_end_matches('\\').len()) % 2 == 1 {
            from -= 1;
        } else {
            let body = &part[label.body.clone()];
            if let Some(token) = crate::math::notation::scan([body].into_iter())
                .into_iter()
                .find(|t| t.range.start < prefix.len() && prefix.len() < t.range.end)
            {
                from = label.body.start + token.range.end;
            }
        }
        to = from;
    }
    let mut left = String::new();
    let mut right = String::new();
    let mut caret = 0;
    let mut before = false;
    let mut any = false;
    for Span { range, body, kind } in layers.into_iter().rev() {
        if range.start + base < row.start || range.end + base > row.end {
            continue;
        }
        let open = &part[range.start..body.start];
        let suffix = &part[body.end..range.end];
        if kind == Kind::Link && from > body.end {
            if any || to >= range.end {
                return None;
            }
            left = format!("{}{}", &part[range.start..from], &part[to..range.end]);
        } else {
            if from < body.start || to > body.end {
                continue;
            }
            let a = &part[body.start..from];
            let b = &part[to..body.end];
            left.insert_str(0, a);
            right.push_str(b);
            let link = kind == Kind::Link;
            let code = kind == Kind::Code;
            let explicit;
            let close = if link && suffix == "][]" {
                explicit = format!("][{}]", &part[body.clone()]);
                &explicit
            } else {
                suffix
            };
            if code && a.is_empty() && sel.is_empty() {
                before = true
            }
            if !left.is_empty() {
                let pad = if code && left.ends_with('\x60') {
                    " "
                } else {
                    ""
                };
                left = format!("{open}{pad}{left}{pad}{close}");
            }
            if !right.is_empty() || link && !any {
                let pad = if code && right.starts_with('\x60') {
                    " "
                } else {
                    ""
                };
                right = format!("{open}{pad}{right}{pad}{close}");
                caret += open.len() + pad.len();
            }
        }
        from = range.start;
        to = range.end;
        any = true;
    }
    if !any {
        return None;
    }
    let at = base + from + left.len() + split.len() + if before || soft { 0 } else { caret };
    let mut op = change(base + from..base + to, format!("{left}{split}{right}"));
    op.at = at;
    Some(op)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn split_nested_markers() {
        for (marked, expected) in [
            ("A \x60be|ta\x60 B", "A \x60be\x60\n\n\x60|ta\x60 B"),
            ("A \x60|beta\x60 B", "A \n\n|\x60beta\x60 B"),
            ("A \x60beta|\x60 B", "A \x60beta\x60\n\n| B"),
            ("A \x60|beta|\x60 B", "A \n\n| B"),
            ("A \x60|be|ta\x60 B", "A \n\n\x60|ta\x60 B"),
            ("A [|link|](demo.md) B", "A \n\n[|](demo.md) B"),
            ("A [l|in|k](demo.md) B", "A [l](demo.md)\n\n[|k](demo.md) B"),
            ("A [link](de|mo|.md) B", "A [link](de.md)\n\n| B"),
            ("[a\\|]b](#local)", "[a](#local)\n\n[|\\]b](#local)"),
            ("[a$x|y$b](#local)", "[a$xy$](#local)\n\n[|b](#local)"),
            ("[**li|nk**](x.md)", "[**li**](x.md)\n\n[**|nk**](x.md)"),
            (
                "[re|f][]\n\n[ref]: demo.md",
                "[re][ref]\n\n[|f][ref]\n\n[ref]: demo.md",
            ),
            (
                "A [li|nk](<a b.md> \"T\")",
                "A [li](<a b.md> \"T\")\n\n[|nk](<a b.md> \"T\")",
            ),
            ("9. A \x60be|ta\x60", "9. A \x60be\x60\n10. \x60|ta\x60"),
            (
                "> > 甲 \x60be|ta\x60",
                "> > 甲 \x60be\x60\n> >\n> > \x60|ta\x60",
            ),
            (
                "> - [x] A **[liK|nk](demo.md)** B",
                "> - [x] A **[liK](demo.md)**\n> - [ ] **[|nk](demo.md)** B",
            ),
            (
                "甲 \x60\x60ab|\x60cd\x60\x60 乙",
                "甲 \x60\x60ab\x60\x60\n\n\x60\x60 |\x60cd \x60\x60 乙",
            ),
            (
                "甲 \x60\x60ab\x60|cd\x60\x60 乙",
                "甲 \x60\x60 ab\x60 \x60\x60\n\n\x60\x60|cd\x60\x60 乙",
            ),
        ] {
            let a = marked.find('|').unwrap();
            let b = marked.rfind('|').unwrap();
            let mut s = marked.replace('|', "");
            let row = 0..s.lines().next().unwrap().len();
            let op = formatted(&s, &row, &(a..b.saturating_sub(1).max(a)), false)
                .unwrap_or_else(|| panic!("{marked}"));
            s.replace_range(op.range, &op.text);
            s.insert(op.at, '|');
            assert_eq!(s, expected, "{marked}")
        }
    }
}
