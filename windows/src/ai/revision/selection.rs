//! A selection belongs to a single turn. Deleting it is a single revision
//! edit and must preserve both document tokens and conversation links.
use super::*;
use std::ops::Range;

pub(super) fn keep_ranges(text: &str) -> Vec<Range<usize>> {
    if !text.contains(['$', '\\', '{', '!', '|', '~', '\x60']) {
        return vec![];
    }
    use ::markdown::mdast::Node;
    fn walk(node: &Node, ranges: &mut Vec<Range<usize>>) {
        if matches!(
            node,
            Node::Image(_) | Node::ImageReference(_) | Node::InlineCode(_) | Node::Code(_)
        ) {
            if let Some(p) = node.position() {
                ranges.push(p.start.offset..p.end.offset)
            }
        } else if let Some(children) = node.children() {
            for child in children {
                walk(child, ranges)
            }
        }
    }
    let mut ranges: Vec<_> = form::TOKEN.find_iter(text).map(|m| m.range()).collect();
    ranges.extend(
        math::notation::scan(std::iter::once(text))
            .into_iter()
            .filter(|m| m.reference.is_some() || m.formula.as_ref().is_some_and(|f| f.display))
            .map(|m| m.range),
    );
    if let Ok(tree) = ::markdown::to_mdast(text, &::markdown::ParseOptions::gfm()) {
        walk(&tree, &mut ranges)
    }
    ranges.sort_unstable_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut last = 0;
    ranges.retain(|r| {
        if r.start < last || r.is_empty() {
            return false;
        }
        last = r.end;
        true
    });
    ranges
}
fn reduce(row: &mut Block) {
    let mut keep = String::new();
    let mut last = 0;
    let mut links = row.links.iter_mut().peekable();
    let mut before = 0;
    let mut after = 0;
    for range in keep_ranges(&row.text) {
        if range.end <= last {
            continue;
        }
        let start = last.max(range.start);
        before += row.text[last..start].encode_utf16().count();
        let s = &row.text[start..range.end];
        let units = s.encode_utf16().count();
        while links.peek().is_some_and(|l| l.offset <= before + units) {
            let link = links.next().unwrap();
            link.offset = after + link.offset.saturating_sub(before);
        }
        keep.push_str(s);
        after += units;
        before += units;
        last = range.end;
    }
    for l in links {
        l.offset = after
    }
    row.text = keep;
}

impl Draft {
    pub(super) fn delete_selection(&mut self, selected: &HashSet<usize>) {
        // Work backwards so indices remain valid. The single-row remover
        // carries segment margins and places orphan links after earlier ones.
        for index in (0..self.rows.len()).rev() {
            let row = &mut self.rows[index];
            if row.locked || !selected.contains(&index) {
                continue;
            }
            reduce(row);
            if row.text.is_empty() {
                self.remove(index, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draft(text: &str) -> Draft {
        Draft {
            turn_id: "turn".into(),
            version: "original".into(),
            rows: parse("seg", text),
            extra: Default::default(),
        }
    }
    #[::core::prelude::v1::test]
    fn keeps_references_in_order_and_counts_utf16() {
        let mut d = draft("开🙂\n\n## 二\n\n三\n\n四\n\n五");
        for (n, r) in d.rows.iter_mut().enumerate() {
            r.links.push(Link::new(n.to_string(), 1, n.to_string()));
        }
        d.delete_selection(&HashSet::from([1, 2, 4]));
        assert_eq!(d.rows.len(), 2);
        let retained = d
            .rows
            .iter()
            .flat_map(|r| {
                r.links
                    .iter()
                    .map(move |l| (r.text.as_str(), l.id.as_str(), l.offset))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            retained,
            [
                ("开🙂", "0", 1),
                ("开🙂", "1", 3),
                ("开🙂", "2", 3),
                ("四", "3", 1),
                ("四", "4", 1)
            ]
        );
        d.delete_selection(&HashSet::from([0, 1]));
        assert_eq!(d.rows.len(), 1);
        assert!(d.rows[0].text.is_empty());
        assert_eq!(d.rows[0].links.len(), 5);
        assert!(d.rows[0].links.iter().all(|l| l.offset == 0));
    }
    #[::core::prelude::v1::test]
    fn preserves_locked_content_and_inline_tokens() {
        let mut d = draft(
            "开头\n\n正文见 \\eqref{a} 和 {{text:answer}} 以及 \x60x\x60。\n\n| A |\n| --- |\n| B |\n\n尾声",
        );
        assert!(d.rows[2].locked);
        let table = d.rows[2].clone();
        d.rows[1]
            .links
            .push(Link::new("i".into(), 13, "旁注".into()));
        d.delete_selection(&HashSet::from([1, 2, 3]));
        assert_eq!(d.rows[1].text, "\\eqref{a}{{text:answer}}\x60x\x60");
        assert_eq!(d.rows[1].links[0].offset, 9);
        assert_eq!(d.rows[2].text, table.text);
        assert_eq!(d.rows[2].id, table.id);
    }
}
