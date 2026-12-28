//! Keyboard actions inside fenced code operate on the same undo history as
//! prose. Delimiters and language names remain ordinary source spans.
use super::*;
use crate::typing::Action;

pub(super) struct Body<'a> {
    pub bytes: Range<usize>,
    pub language: &'a str,
    pub prefix: &'a str,
}
impl Document {
    pub fn body<'a>(&self, text: &'a str, at: usize) -> Option<Body<'a>> {
        let Block::Code(rows) = self.block(self.line_at(at))? else {
            return None;
        };
        let line = &text[self.lines[rows.start].clone()];
        let (prefix, mark) = fences::header(line)?;
        let language = line[prefix.len() + mark.len()..]
            .split_whitespace()
            .next()
            .unwrap_or("");
        let bytes = if rows.len() < 3 {
            let end = self.lines[rows.start].end;
            end..end
        } else {
            self.lines[rows.start + 1].start..self.lines[rows.end - 2].end
        };
        Some(Body {
            bytes,
            language,
            prefix,
        })
    }
}
fn close(lang: &str, key: char) -> Option<char> {
    match key {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' | '\'' => Some(key),
        '\x60'
            if [
                "js",
                "javascript",
                "jsx",
                "ts",
                "typescript",
                "tsx",
                "json",
                "go",
                "sh",
                "bash",
                "shell",
                "sql",
            ]
            .iter()
            .any(|name| lang.eq_ignore_ascii_case(name)) =>
        {
            Some(key)
        }
        _ => None,
    }
}
fn quoted(before: &str, key: char) -> bool {
    let mut in_quote = false;
    let mut chars = before.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == key {
            in_quote = !in_quote;
        }
    }
    in_quote
}
fn pair(lang: &str, key: char, before: &str, after: &str, selected: bool) -> Option<Action> {
    let end = close(lang, key);
    if selected {
        return end.map(Action::Wrap);
    }
    let quote = end == Some(key);
    if after.starts_with(key)
        && (matches!(key, ')' | ']' | '}') || quote && (lang.is_empty() || quoted(before, key)))
    {
        return Some(Action::Skip);
    }
    let end = end?;
    let word = |c: char| c == '_' || c.is_alphanumeric();
    if quote {
        if before.ends_with(key) || before.ends_with(word) || after.starts_with(word) {
            return None;
        }
    } else if after.chars().next().is_some_and(|c| {
        !c.is_whitespace() && !matches!(c, ')' | ']' | '}' | '>' | ':' | ';' | '"' | '\'')
    }) {
        return None;
    }
    Some(Action::Wrap(end))
}
impl Geometry {
    pub fn code_action(&self, sel: Range<usize>, key: char) -> Option<Option<Action>> {
        let source = self.code.borrow();
        let (doc, text) = source.as_ref()?;
        let body = doc.body(text, sel.start)?;
        if sel.start < body.bytes.start
            || sel.end > body.bytes.end
            || body.bytes.is_empty() && !text[sel.start..].starts_with('\n')
        {
            return Some(None);
        }
        let row = &doc.lines[doc.line_at(sel.start)];
        Some(pair(
            body.language,
            key,
            &text[row.start..sel.start],
            &text[sel.start..row.end],
            !sel.is_empty(),
        ))
    }
}
impl Page {
    pub(super) fn empty_pair(&self, at: usize) -> Option<edit::Edit> {
        let body = self.doc.body(&self.text, at)?;
        if at <= body.bytes.start || at >= body.bytes.end {
            return None;
        }
        let c = self.text[..at].chars().next_back()?;
        self.text[at..]
            .starts_with(close(body.language, c)?)
            .then(|| edit::change(at - 1..at + 1, ""))
    }
}
// The bar shares the last row with the closing marker. Its track is shorter
// than a code line. Only the actual overflow, not the marker width, scrolls.
#[derive(Clone)]
struct Track {
    scroll: ScrollHandle,
    width: Rc<Cell<Pixels>>,
}
impl gpui_component::scroll::ScrollbarHandle for Track {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.scroll.bounds()
    }
    fn content_size(&self) -> Size<Pixels> {
        size(self.width.get() + self.scroll.max_offset().x, px(10.))
    }
    fn offset(&self) -> Point<Pixels> {
        self.scroll.offset()
    }
    fn set_offset(&self, p: Point<Pixels>) {
        self.scroll.set_offset(p)
    }
}
pub(super) fn bar(index: usize, scroll: ScrollHandle) -> Div {
    use gpui_component::scroll::{Scrollbar, ScrollbarMode};
    let width = Rc::new(Cell::new(px(0.)));
    let track = Track {
        scroll,
        width: width.clone(),
    };
    div()
        .relative()
        .flex_1()
        .h(px(10.))
        .ml_3()
        .child(
            canvas(move |b, _, _| width.set(b.size.width), |_, _, _, _| {})
                .absolute()
                .inset_0(),
        )
        .child(
            Scrollbar::horizontal(&track)
                .viewport_from_layout()
                .id(("code-bar", index))
                .mode(ScrollbarMode::Always)
                .styles(|s| {
                    s.thumb(|t| t.width(px(4.)))
                        .thumb_hover(|t| t.width(px(6.)))
                }),
        )
}
impl Geometry {
    pub(super) fn reveal_code(&self, at: usize, rect: Bounds<Pixels>, w: &mut Window) {
        let Some((pending, idx)) = self.follow.get() else {
            return;
        };
        if pending != at {
            return;
        }
        self.follow.set(None);
        let handles = self.horizontal.borrow();
        let Some(h) = handles.get(&idx) else { return };
        let bounds = h.bounds();
        let max = h.max_offset().x;
        let old = h.offset();
        let delta =
            (bounds.left() - rect.left()).max(px(0.)) - (rect.right() - bounds.right()).max(px(0.));
        let x = (old.x + delta - if delta < px(0.) { px(1.) } else { px(0.) }).clamp(-max, px(0.));
        if x != old.x {
            h.set_offset(point(x, old.y));
            w.request_animation_frame();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn language_and_neighbors() {
        for (lang, before, key, after, action) in [
            ("js", "f", '(', ";", 1),
            ("js", "f", '(', ",", 0),
            ("js", "f", '(', "abc", 0),
            ("", "f", '[', ")", 1),
            ("js", "a = ", '\x60', "", 1),
            ("", "a = ", '\x60', "", 0),
            ("python", "s = ", '"', "", 1),
            ("js", "x", '\'', "", 0),
            ("python", "s = \"abc", '"', "\"", 2),
            ("js", "x = ", '"', "\"s\"", 1),
        ] {
            let value = match pair(lang, key, before, after, false) {
                Some(Action::Skip) => 2,
                Some(Action::Wrap(_)) => 1,
                None => 0,
                _ => unreachable!(),
            };
            assert_eq!(value, action, "{lang} {before} {after}")
        }
    }
}
