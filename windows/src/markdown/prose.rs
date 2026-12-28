//! Paired punctuation belongs only to editable prose. TeX escape sequences,
//! literal spans, link destinations and table cells keep their own actions.
use super::*;
use crate::typing::Action;
use ::markdown::mdast::Node;

fn forbidden(node: &Node, r: &Range<usize>) -> bool {
    if let Some(p) = node.position() {
        if p.start.offset >= r.end || p.end.offset <= r.start {
            return false;
        }
        match node {
            Node::InlineCode(_)
            | Node::Code(_)
            | Node::InlineMath(_)
            | Node::Math(_)
            | Node::Html(_)
            | Node::Link(_)
            | Node::LinkReference(_)
            | Node::Image(_)
            | Node::ImageReference(_)
            | Node::FootnoteReference(_)
            | Node::Definition(_) => return true,
            Node::Strong(_) | Node::Emphasis(_) | Node::Delete(_) => {
                if let Some(children) = node.children()
                    && let Some(left) = children.first().and_then(Node::position)
                    && let Some(right) = children.last().and_then(Node::position)
                    && (r.start < left.start.offset || r.end > right.end.offset)
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    node.children()
        .is_some_and(|v| v.iter().any(|c| forbidden(c, r)))
}
fn prose(doc: &Document, text: &str, sel: &Range<usize>) -> bool {
    let n = doc.line_at(sel.start);
    let line = &doc.lines[n];
    if sel.end > line.end
        || !matches!(doc.block(n), Some(Block::Line(_)))
        || doc.pending(n).is_some()
    {
        return false;
    }
    let formula = doc.formulas.partition_point(|f| f.range.end <= sel.start);
    if doc
        .formulas
        .get(formula)
        .is_some_and(|f| f.range.start < sel.end)
    {
        return false;
    }
    let s = &text[line.clone()];
    let local = sel.start - line.start..sel.end - line.start;
    let indent = s.len() - s.trim_start_matches([' ', '\t', '>']).len();
    let start = block::HEADER
        .find(s)
        .or_else(|| block::LIST.find(s))
        .map_or(indent, |m| m.end());
    if local.start < start || s.starts_with("    ") && !block::LIST.is_match(s) {
        return false;
    }
    if !s.contains(['[', '<', '*', '_', '~', '\x60', '$']) {
        return true;
    }
    links::parse(s).is_some_and(|root| !forbidden(&root, &local))
}
fn closer(key: char) -> Option<char> {
    match key {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        _ => None,
    }
}
fn action(doc: &Document, text: &str, sel: Range<usize>, key: char) -> Option<Action> {
    if !text.is_char_boundary(sel.start) || !text.is_char_boundary(sel.end) {
        return None;
    }
    if !sel.is_empty() {
        let end = if matches!(key, '\'' | '"') {
            key
        } else {
            closer(key)?
        };
        return prose(doc, text, &sel).then_some(Action::Wrap(end));
    }
    let left = &text[..sel.start];
    if left.ends_with('\\') {
        return None;
    }
    let next = text[sel.end..].chars().next().unwrap_or('\n');
    if let Some(end) = closer(key) {
        return ((next.is_whitespace() || matches!(next, '(' | ')' | '[' | ']' | '{' | '}' | '>'))
            && prose(doc, text, &sel))
        .then_some(Action::Wrap(end));
    }
    if !matches!(key, ')' | ']' | '}') || key != next {
        return None;
    }
    if prose(doc, text, &sel) {
        return Some(Action::Skip);
    }
    let n = doc.line_at(sel.start);
    let row = &doc.lines[n];
    if !matches!(doc.block(n), Some(Block::Line(_))) {
        return None;
    }
    let raw = &text[row.clone()];
    let rel = sel.start - row.start;
    let task = key == ']'
        && block::LIST
            .captures(raw)
            .and_then(|m| m.get(3))
            .is_some_and(|v| v.end() == rel);
    let link = key == ')' && links::parse(raw).is_some_and(|tree| ends_link(&tree, rel + 1));
    (task || link).then_some(Action::Skip)
}
fn ends_link(node: &Node, end: usize) -> bool {
    matches!(node, Node::Link(_) | Node::Image(_))
        && node.position().is_some_and(|p| p.end.offset == end)
        || node
            .children()
            .is_some_and(|v| v.iter().any(|item| ends_link(item, end)))
}
impl Geometry {
    pub fn prose_action(&self, sel: Range<usize>, key: char) -> Option<Action> {
        if self.in_cell || self.outside.get().is_some() {
            return None;
        }
        let source = self.code.borrow();
        let (doc, text) = source.as_ref()?;
        action(doc, text, sel, key)
    }
}
impl Page {
    pub(super) fn remove_pair(&self, at: usize) -> Option<edit::Edit> {
        let left = &self.text[..at];
        let close = closer(left.chars().next_back()?)?;
        if !self.text[at..].starts_with(close) || left[..at - 1].ends_with('\\') {
            return None;
        }
        let range = at - 1..at + 1;
        prose(&self.doc, &self.text, &range).then(|| edit::change(range, ""))
    }
    pub(super) fn link_edit(&self, sel: Range<usize>) -> Option<edit::Edit> {
        let label = &self.text[sel.clone()];
        if label.contains(['\n', '\r']) {
            return None;
        }
        let url = url::Url::parse(label).is_ok_and(|v| matches!(v.scheme(), "http" | "https"));
        let text = if url {
            format!("[]({label})")
        } else {
            format!("[{label}]()")
        };
        let inside = if url || label.is_empty() {
            1
        } else {
            text.len() - 1
        };
        let (value, at) =
            if let Some((insert, end)) = self.geometry.insert_paragraph(sel.clone(), &text) {
                (insert, end - text.len() + inside)
            } else {
                (text, sel.start + inside)
            };
        let mut op = edit::change(sel, value);
        op.at = at;
        Some(op)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn pair_selection_and_boundaries() {
        for (marked, allowed) in [
            ("A|b", false),
            ("甲|，乙", false),
            ("甲| 乙", true),
            ("甲 \x60a| b\x60 乙", false),
            ("甲 $a| + b$ 乙", false),
            ("甲 [a| b](x) 乙", false),
            ("甲 [x](a|) 乙", false),
            ("- |", true),
            ("# heading|", true),
            ("> 正文|", true),
            ("甲\\|", false),
            ("首段\n\n|", true),
            ("A(|)", true),
        ] {
            let at = marked.find('|').unwrap();
            let s = marked.replace('|', "");
            assert_eq!(
                action(&Document::parse(&s), &s, at..at, '(').is_some(),
                allowed,
                "{marked}"
            )
        }
        for s in [
            "甲 \x60abc\x60 乙",
            "甲 $abc$ 乙",
            "甲 [abc](intro.md) 乙",
            "甲 [示例](abc) 乙",
            "甲 abc 乙",
        ] {
            let at = s.find("abc").unwrap();
            assert_eq!(
                action(&Document::parse(s), s, at..at + 3, '"').is_some(),
                s == "甲 abc 乙"
            )
        }
        for s in ["甲[x](x)", "- [x](x)", "![a](a.png)"] {
            let at = s.len() - 1;
            assert!(
                matches!(
                    action(&Document::parse(s), s, at..at, ')'),
                    Some(Action::Skip)
                ),
                "{s}"
            )
        }
        let page = Page::new("甲()");
        assert_eq!(page.remove_pair(4).unwrap().range, 3..5);
    }
    #[::core::prelude::v1::test]
    fn link_action_preserves_selected_url() {
        for (label, insert, at) in [
            ("", "[]()", 1),
            ("示例", "[示例]()", 9),
            ("https://example.com", "[](https://example.com)", 1),
        ] {
            let op = Page::new(label).link_edit(0..label.len()).unwrap();
            assert_eq!((op.text.as_str(), op.at), (insert, at));
        }
    }
}
