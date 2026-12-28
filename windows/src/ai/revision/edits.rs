//! The model can address existing rows by ID. Each protected atom belongs
//! to one row and has to occur exactly once in its replacement.
use super::*;
use serde::Deserialize;
use std::ops::Range;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Change {
    row: String,
    position: String,
    paragraphs: Vec<Paragraph>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Paragraph {
    level: u8,
    parts: Vec<Part>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    kind: String,
    value: String,
}
struct Atom<'a> {
    range: Range<usize>,
    link: Option<&'a Link>,
}
fn atoms(row: &Block) -> Result<Vec<Atom<'_>>> {
    let mut protected: Vec<_> = form::TOKEN
        .find_iter(&row.text)
        .map(|m| Atom {
            range: m.range(),
            link: None,
        })
        .collect();
    for link in &row.links {
        let at = marks::utf8(&row.text, link.offset).context("引用位置无效。")?;
        protected.push(Atom {
            range: at..at,
            link: Some(link),
        })
    }
    protected.sort_by_key(|a| (a.range.start, a.range.end));
    ensure!(
        protected
            .windows(2)
            .all(|pair| pair[0].range.end <= pair[1].range.start),
        "引用与练习控件重叠，请先检查原文。"
    );
    Ok(protected)
}
pub(super) fn table(s: &str) -> bool {
    if !s.contains('|') {
        return false;
    }
    ::markdown::to_mdast(s, &::markdown::ParseOptions::gfm()).is_ok_and(|doc| {
        matches!(
            doc.children().map(Vec::as_slice),
            Some([::markdown::mdast::Node::Table(_)])
        )
    })
}
fn display(s: &str) -> bool {
    let t = s.trim();
    math::notation::scan(std::iter::once(t))
        .iter()
        .any(|m| m.range == (0..t.len()) && m.formula.as_ref().is_some_and(|f| f.display))
}
pub(super) fn editable(row: &Block) -> bool {
    !row.locked || table(&row.text) || display(&row.text)
}
pub(super) fn describe(row: &Block) -> Result<Value> {
    if !editable(row) {
        return Ok(json!({"id":row.id,"level":row.level,"locked":true,"source":row.text}));
    }
    let mut parts = Vec::new();
    let mut start = 0;
    for (i, atom) in atoms(row)?.into_iter().enumerate() {
        if atom.range.start > start {
            parts.push(json!({"kind":"text","value":row.text[start..atom.range.start]}))
        }
        start = atom.range.end;
        let refs = atom.link.map(|l| vec![&l.label]).unwrap_or_default();
        parts.push(json!({"kind":"keep","value":i.to_string(),"source":row.text[atom.range],"references":refs}))
    }
    if start < row.text.len() {
        parts.push(json!({"kind":"text","value":row.text[start..]}))
    }
    let mut v = json!({"id":row.id,"level":row.level,"locked":false,"parts":parts});
    if table(&row.text) {
        v["kind"] = json!("table")
    }
    Ok(v)
}
fn expand(source: &Block, paras: Vec<Paragraph>) -> Result<Vec<Block>> {
    ensure!(editable(source), "受保护的行只能在前后插入段落。");
    let atoms = atoms(source)?;
    if paras.is_empty() && atoms.iter().all(|a| a.link.is_some()) {
        let mut cleared = source.clone();
        cleared.replace(String::new());
        cleared.locked = false;
        cleared.level = 0;
        return Ok(vec![cleared]);
    }
    let mut rows = vec![];
    let mut expected = 0;
    for (index, p) in paras.into_iter().enumerate() {
        ensure!(p.level <= 6, "段落层级须为 0 至 6。");
        let mut row = if index == 0 {
            source.clone()
        } else {
            Block::blank(&source.segment_id)
        };
        row.document_suffix = None;
        row.document_prefix = None;
        row.level = p.level;
        row.links.clear();
        row.text.clear();
        for part in p.parts {
            match part.kind.as_str() {
                "text" => row.text.push_str(&part.value),
                "keep" if expected < atoms.len() && part.value == expected.to_string() => {
                    let atom = &atoms[expected];
                    if let Some(l) = atom.link {
                        let mut l = l.clone();
                        l.offset = row.text.encode_utf16().count();
                        row.links.push(l)
                    } else {
                        row.text.push_str(&source.text[atom.range.clone()])
                    }
                    expected += 1
                }
                _ => anyhow::bail!("保护对象须按原顺序逐一保留。"),
            }
        }
        row.locked = table(&row.text) || display(&row.text);
        ensure!(
            if row.locked {
                row.level == 0
            } else {
                !row.text.contains(['\n', '\r']) || row.text == source.text
            },
            "一个段落只能包含一段正文或一个完整的表格或行间公式。"
        );
        ensure!(
            row.text == source.text
                || row.locked
                || !math::notation::scan(std::iter::once(&row.text))
                    .iter()
                    .any(|t| t.formula.as_ref().is_some_and(|f| f.display)),
            "行间公式须独占一段。"
        );
        rows.push(row)
    }
    ensure!(expected == atoms.len(), "缺少原段落的保护对象。");
    if table(&source.text) {
        ensure!(
            rows.len() == 1 && table(&rows[0].text),
            "请提交完整的管道表格。"
        )
    }
    Ok(rows)
}
pub(super) fn apply(start: &Draft, changes: Vec<Change>, read: &HashSet<String>) -> Result<Draft> {
    let mut updates = HashMap::new();
    for edit in changes {
        ensure!(read.contains(&edit.row), "请先读取要修改的段落。");
        ensure!(
            matches!(edit.position.as_str(), "before" | "replace" | "after")
                && updates
                    .insert((edit.row, edit.position), edit.paragraphs)
                    .is_none(),
            "每段的同一位置只能列一次修改。"
        )
    }
    let mut d = start.clone();
    d.rows.clear();
    let mut empty = vec![];
    for row in &start.rows {
        let first = d.rows.len();
        for pos in ["before", "replace", "after"] {
            let Some(paras) = updates.remove(&(row.id.clone(), pos.into())) else {
                if pos == "replace" {
                    d.rows.push(row.clone())
                }
                continue;
            };
            let blank = Block::blank(&row.segment_id);
            for r in expand(if pos == "replace" { row } else { &blank }, paras)? {
                if r.text.trim().is_empty() {
                    empty.push(d.rows.len())
                }
                if pos == "replace" && row.id != r.id {
                    d.extra
                        .entry("gpuiSplits".to_string())
                        .or_insert_with(|| json!({}))[&r.id] = json!(row.id);
                }
                d.rows.push(r);
            }
        }
        if first < d.rows.len() {
            let last = d.rows.len() - 1;
            for r in &mut d.rows[first..] {
                r.document_suffix = None;
                r.document_prefix = None
            }
            d.rows[first].document_prefix = row.document_prefix.clone();
            d.rows[last].document_suffix = row.document_suffix.clone();
            if d.rows[first].id != row.id {
                d.rows[first].before = row.before.clone()
            }
        }
    }
    ensure!(updates.is_empty(), "段落不属于当前稿件。");
    for k in empty.into_iter().rev() {
        d.remove(k, true).context("无法安全删除此段。")?;
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn changes(value: Value) -> Vec<Change> {
        serde_json::from_value(value).unwrap()
    }
    #[::core::prelude::v1::test]
    fn preserve_table_fields_and_references() {
        let mut base=model::base(&json!({"Id":"t","Answer":"前文\n\n|x|y|\n|---|---|\n| a | {{text:input}} |\n\n结论。"})).unwrap();
        base.rows[1]
            .links
            .push(Link::new("child".into(), 2, "追问".into()));
        let old = &base.rows[1];
        let page = describe(old).unwrap();
        assert_eq!(page["kind"], "table");
        assert_eq!(page["parts"][1]["references"][0], "追问");
        let read = HashSet::from([old.id.clone()]);
        let mut edit = json!([{"row":old.id,"position":"replace","paragraphs":[{"level":0,"parts":[{"kind":"text","value":"|甲"},{"kind":"keep","value":"0"},{"kind":"text","value":"|乙|\n|---|---|\n| $x$ | "},{"kind":"keep","value":"1"},{"kind":"text","value":" |\n|b|c|"}]}]}]);
        assert!(apply(&base, changes(edit.clone()), &HashSet::new()).is_err());
        let result = apply(&base, changes(edit.clone()), &read).unwrap();
        assert!(result.rows[1].text.contains("{{text:input}}"));
        assert_eq!(model::validate(&base, &result, true).unwrap().len(), 1);
        edit[0]["paragraphs"][0]["parts"][1]["value"] = json!("1");
        assert!(apply(&base, changes(edit), &read).is_err())
    }
    #[::core::prelude::v1::test]
    fn deleting_text_keeps_branch_owner_and_raw_history() {
        let mut base = model::base(&json!({"Id":"t","Answer":"前言\n\n删除。\n\n结论。"})).unwrap();
        base.rows[1]
            .links
            .push(Link::new("child".into(), 2, "追问".into()));
        let id = &base.rows[1].id;
        let edit = json!([{"row":id,"position":"replace","paragraphs":[]}]);
        let d = apply(&base, changes(edit), &HashSet::from([id.clone()])).unwrap();
        assert_eq!(d.rows.len(), 2);
        assert_eq!(d.rows[0].links[0].id, "child");
        assert_eq!(d.rows[0].links[0].offset, 2);
        assert!(model::validate(&base, &d, true).is_ok())
    }
}
