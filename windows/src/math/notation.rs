//! Byte ranges always refer to the original segment. Rendering replaces just the
//! math ranges with private Markdown nodes, leaving draft and copy text intact.
use super::tex::Formula;
use markdown::{ParseOptions, mdast::Node};
use regex::Regex;
use std::{ops::Range, sync::LazyLock};
#[derive(Clone, Debug)]
pub struct Token {
    pub segment: usize,
    pub range: Range<usize>,
    pub original: String,
    pub formula: Option<Formula>,
    pub tag: Option<String>,
    pub label: Option<String>,
    pub reference: Option<String>,
    pub parentheses: bool,
}
fn protect(node: &Node, spans: &mut Vec<Range<usize>>) {
    if matches!(node, Node::Code(_) | Node::InlineCode(_))
        && let Some(p) = node.position()
    {
        spans.push(p.start.offset..p.end.offset)
    } else if let Some(children) = node.children() {
        for n in children {
            protect(n, spans)
        }
    }
}
static PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?s)\\\[(.*?)\\\]|\\\((.*?)\\\)|\$\$(.*?)\$\$|\$([^\s$\r\n](?:[^$\r\n]*[^\s$\r\n])?)\$|",
    r"\\begin\{(equation\*?|align\*?)\}(.*?)\\end\{(equation\*?|align\*?)\}|\\(eqref|ref)\{([^{}\r\n]+)\}"
)).unwrap()
});
static META: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(label|tag\*?)\{([^{}]+)\}").unwrap());
pub fn scan(parts: impl Iterator<Item = impl AsRef<str>>) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut count = 0;
    for (segment, part) in parts.enumerate() {
        let text = part.as_ref();
        if !text.contains(['\\', '$']) {
            continue;
        }
        let mut code = Vec::new();
        if text.contains(['\x60', '~'])
            && let Ok(doc) = markdown::to_mdast(text, &ParseOptions::gfm())
        {
            protect(&doc, &mut code)
        }
        let mut start = 0;
        code.push(text.len()..text.len());
        for span in code {
            let chunk = &text[start..span.start];
            let mut cursor = 0;
            while let Some(m) = PATTERN.captures_at(chunk, cursor) {
                let whole = m.get(0).unwrap();
                cursor = whole.end();
                if chunk[..whole.start()].ends_with('\\') {
                    cursor = whole.start() + 1;
                    continue;
                }
                if m.get(5).is_some() && m[5] != m[7] {
                    continue;
                }
                let mut token = Token {
                    segment,
                    range: start + whole.start()..start + whole.end(),
                    original: m[0].into(),
                    tag: None,
                    label: None,
                    reference: None,
                    parentheses: false,
                    formula: None,
                };
                if let Some(name) = m.get(9) {
                    token.reference = Some(name.as_str().into());
                    token.parentheses = &m[8] == "eqref";
                } else {
                    let display = m.get(2).is_none() && m.get(4).is_none();
                    let raw = [1, 2, 3, 4, 6]
                        .into_iter()
                        .find_map(|i| m.get(i))
                        .unwrap()
                        .as_str();
                    let trimmed = META.replace_all(raw, |c: &regex::Captures| {
                        if &c[1] == "label" {
                            token.label = Some(c[2].into())
                        } else {
                            token.tag = Some(c[2].into())
                        }
                        ""
                    });
                    let mut source = trimmed.trim().to_owned();
                    if source.is_empty() {
                        continue;
                    }
                    if m.get(5)
                        .is_some_and(|env| env.as_str().starts_with("align"))
                    {
                        source = format!(r"\begin{{aligned}}{source}\end{{aligned}}");
                    }
                    if display {
                        count += 1;
                        token.tag.get_or_insert_with(|| count.to_string());
                    }
                    token.formula = Some(Formula { source, display });
                }
                tokens.push(token);
            }
            start = span.end;
        }
    }
    tokens
}
pub(crate) fn unclosed(s: &str) -> bool {
    if !s.contains(['$', '\\']) {
        return false;
    }
    let mut covered = scan(std::iter::once(s))
        .into_iter()
        .map(|t| t.range)
        .collect::<Vec<_>>();
    if let Ok(doc) = markdown::to_mdast(s, &ParseOptions::gfm()) {
        protect(&doc, &mut covered)
    }
    let mut skip = 0;
    for (i, c) in s.char_indices() {
        if i < skip || !matches!(c, '$' | '\\') || covered.iter().any(|r| r.contains(&i)) {
            continue;
        }
        if c == '\\' {
            match s[i + 1..].chars().next() {
                Some('\\' | '$') => skip = i + 2,
                Some('(' | ')' | '[' | ']') => return true,
                _ => {}
            }
        } else if s[i + 1..].starts_with(|x: char| !x.is_whitespace() && !x.is_ascii_digit())
            || s[..i].ends_with(|x: char| x.is_ascii_alphabetic())
        {
            return true;
        }
    }
    false
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrappers_labels_and_numbering() {
        let tokens = scan(
            [
                r"前\(a\) 与 $b$。 \[c\label{a}\] \eqref{a}",
                r"\begin{align*} b&=a\\c&=d\tag{B}\end{align*}",
                r"$$ e $$",
            ]
            .into_iter(),
        );
        assert_eq!(tokens.len(), 6);
        assert_eq!(tokens[2].tag.as_deref(), Some("1"));
        assert_eq!(tokens[2].label.as_deref(), Some("a"));
        assert!(tokens[3].parentheses);
        assert_eq!(tokens[4].tag.as_deref(), Some("B"));
        assert!(
            tokens[4]
                .formula
                .as_ref()
                .unwrap()
                .source
                .starts_with(r"\begin{aligned}")
        );
        assert_eq!(tokens[5].tag.as_deref(), Some("3"));
    }
    #[test]
    fn literals_and_code() {
        let tokens = scan(["\\$1 与 \x60$x$\x60 \n\n~~~\n$$y$$\n~~~\n\n$z$"].into_iter());
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].original, "$z$");
    }
}
