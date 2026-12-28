//! Markdown labels have document scope and no implicit numbering. Retain
//! authored delimiters and metadata in the editor, translating only TeX input.
use super::*;
use crate::math::{self, Formula};
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

#[derive(Debug)]
pub(super) struct Entry {
    pub range: Range<usize>,
    pub body: Range<usize>,
    pub value: Formula,
    pub tag: Option<String>,
    pub reference: Option<usize>,
}
pub(super) static META: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(tag|label)\s*\{([\p{L}\p{N}_.: -]{1,128})\}").unwrap());
pub(super) static REF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(eqref|ref)\s*\{([\p{L}\p{N}_.: -]{1,128})\}").unwrap());
static ALIAS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\[A-Za-z]+").unwrap());
fn clean(source: &str) -> (String, Option<String>, Option<String>) {
    let (mut label, mut tag) = (None, None);
    let tex = META.replace_all(source, |m: &regex::Captures| {
        if source[..m.get(0).unwrap().start()].ends_with('\\') {
            return m[0].to_owned();
        }
        if &m[1] == "tag" {
            tag = Some(m[2].to_owned())
        } else {
            label = Some(m[2].to_owned())
        }
        String::new()
    });
    let text = tex
        .lines()
        .filter(|s| !s.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    let text = text
        .trim()
        .replace("{align}", "{aligned}")
        .replace("{align*}", "{aligned}");
    (text, label.clone(), tag.or(label))
}
pub(super) fn scan(text: &str) -> Vec<Entry> {
    if !text.contains(['\\', '$']) {
        return vec![];
    }
    let mut entries = Vec::new();
    let mut labels = HashMap::new();
    for token in math::notation::scan([text].into_iter()) {
        let raw = &text[token.range.clone()];
        let delimiter = if raw.starts_with("$$") || raw.starts_with(r"\[") || raw.starts_with(r"\(")
        {
            2
        } else if raw.starts_with('$') {
            1
        } else {
            0
        };
        let body = token.range.start + delimiter..token.range.end - delimiter;
        let display = token.formula.is_some_and(|f| f.display);
        let (source, label, tag) = if display {
            let (mut source, label, tag) = clean(&text[body.clone()]);
            if delimiter == 0
                && raw.starts_with(r"\begin{equation")
                && let Some((_, content)) = source.split_once('}')
                && let Some((value, _)) = content.rsplit_once(r"\end{")
            {
                source = value.trim().to_string()
            }
            (source, label, tag)
        } else {
            (text[body.clone()].trim().to_owned(), None, None)
        };
        if let Some(name) = &label
            && let Some(number) = &tag
        {
            labels
                .entry(name.clone())
                .or_insert((number.clone(), token.range.start));
        }
        entries.push(Entry {
            range: token.range,
            body,
            value: Formula { source, display },
            tag,
            reference: None,
        });
    }
    for e in &mut entries {
        let raw = &e.value.source;
        if !raw.contains('\\') {
            continue;
        }
        let source = ALIAS.replace_all(raw, |c: &regex::Captures| {
            if &c[0] == r"\Z" && !raw[..c.get(0).unwrap().start()].ends_with('\\') {
                r"\mathbb{Z}".to_string()
            } else {
                c[0].to_owned()
            }
        });
        e.value.source = REF
            .replace_all(&source, |c: &regex::Captures| {
                if source[..c.get(0).unwrap().start()].ends_with('\\') {
                    return c[0].to_owned();
                }
                let dest = labels.get(&c[2]);
                if e.reference.is_none() {
                    e.reference = dest.map(|(_, pos)| *pos)
                }
                let t = dest.map_or("??", |(n, _)| n).replace('_', r"\_");
                if &c[1] == "eqref" {
                    format!(r"\text{{({t})}}")
                } else {
                    format!(r"\text{{{t}}}")
                }
            })
            .into_owned()
    }
    entries
}
impl Workspace {
    pub(crate) fn document_formula_ready(
        &mut self,
        i: usize,
        b: usize,
        epoch: &Arc<()>,
        cx: &mut Context<Self>,
    ) {
        let Some(page) = self.tabs.get(i).and_then(|tab| tab.markdown.as_ref()) else {
            return;
        };
        if page.instant && Arc::ptr_eq(epoch, &page.epoch) && b < page.doc.blocks.len() {
            page.list.remeasure_items(b..b + 1);
            cx.notify()
        }
    }
}
impl Document {
    pub fn formula_word(&self, source: &str, at: usize, back: bool) -> Option<usize> {
        let i = self.formulas.partition_point(|f| {
            if back {
                f.range.end < at
            } else {
                f.range.end <= at
            }
        });
        let f = self.formulas.get(i)?;
        if f.value.display || at < f.range.start || at > f.range.end {
            return None;
        }
        if back {
            return (at > f.range.start).then_some(f.range.start);
        }
        if source[f.range.clone()].starts_with('\\') {
            return Some(f.range.end);
        }
        let col = source.get(f.body.start..at)?.encode_utf16().count();
        let value = &f.value.source;
        (value.contains(char::is_whitespace)
            || (value.encode_utf16().count() / 2 > col + 1 && math::spaced(value) > col + 1))
            .then_some(f.range.end)
    }
}
#[::core::prelude::v1::test]
fn skip_objects_by_word() {
    let text = r"a\(x\)b $a + b$ $a+b+c$";
    let doc = Document::parse(text);
    for f in &doc.formulas {
        assert_eq!(
            doc.formula_word(text, f.range.end, true),
            Some(f.range.start)
        );
        assert_eq!(
            doc.formula_word(text, f.body.start, false),
            Some(f.range.end)
        );
    }
    assert_eq!(
        doc.formula_word(text, doc.formulas[1].range.start, false),
        None
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn metadata_is_a_projection() {
        let text = "由 $\\eqref{a_b}$ 和 $\\Z$ 可知。\n\n$$\nx=2\\label{a_b}$$\n\n\\[y=3\\]\n\n\x60$code$\x60";
        let rows = scan(text);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].value.source, r"\text{(a\_b)}");
        assert_eq!(rows[0].reference, Some(rows[2].range.start));
        assert_eq!(rows[1].value.source, r"\mathbb{Z}");
        assert_eq!(rows[2].value.source, "x=2");
        assert_eq!(rows[2].tag.as_deref(), Some("a_b"));
        assert_eq!(rows[3].tag, None);
        assert_eq!(&text[rows[2].range.clone()], "$$\nx=2\\label{a_b}$$");
    }
}
