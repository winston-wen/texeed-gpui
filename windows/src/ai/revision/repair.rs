//! A separate, tool-free request containing only failed inline expressions.
//! Returned text can change the expression body but never its delimiters.
use super::*;
use math::notation::{scan, unclosed};
use serde::Deserialize;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Repairs {
    repairs: Vec<Fix>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fix {
    id: String,
    tex: String,
}

fn diagnostic(e: &anyhow::Error) -> String {
    let message = e.to_string();
    let line = message
        .lines()
        .find_map(|l| l.split_once("formula.tex:").map(|(_, s)| s))
        .unwrap_or_else(|| message.lines().next().unwrap_or(""));
    if line.contains(":\\") || line.contains(":/") || line.contains("\\\\") {
        return "行内公式未通过本地 TeX 排版。".into();
    }
    line.chars().take(360).collect()
}
fn replacements(issues: &[Value], raw: &str) -> Result<HashMap<String, String>> {
    let fixes: Repairs = serde_json::from_str(raw).context("AI 返回的行内公式修正格式无效。")?;
    ensure!(fixes.repairs.len() == issues.len(), "AI 未返回全部修正。");
    let mut map = HashMap::new();
    for item in fixes.repairs {
        let issue = issues
            .iter()
            .find(|v| v["id"] == item.id)
            .context("AI 返回了未知公式编号。")?;
        let tex = item.tex.trim();
        ensure!(
            !tex.is_empty()
                && !tex.contains(['\r', '\n', '$'])
                && !["\\(", "\\)", "\\[", "\\]", "\\tag", "\\label"]
                    .iter()
                    .any(|s| tex.contains(s)),
            "修正改变了公式的定界范围。"
        );
        ensure!(
            map.insert(text(&issue["tex"]).to_owned(), tex.to_owned())
                .is_none(),
            "重复的公式修正。"
        )
    }
    Ok(map)
}
fn apply(start: &Draft, d: &mut Draft, map: &HashMap<String, String>) -> Result<()> {
    for row in &mut d.rows {
        if row.locked
            || start
                .rows
                .iter()
                .any(|old| old.id == row.id && old.text == row.text)
        {
            continue;
        }
        let tokens = scan(std::iter::once(&row.text));
        let mut expected = Vec::new();
        for t in tokens.into_iter().rev() {
            let Some(f) = t.formula.as_ref().filter(|f| !f.display) else {
                continue;
            };
            let Some(replacement) = map.get(&f.source) else {
                expected.push(f.source.clone());
                continue;
            };
            let (open, close) = if t.original.starts_with('$') {
                ("$", "$")
            } else {
                ("\\(", "\\)")
            };
            let mut updated = row.text.clone();
            updated.replace_range(t.range, &format!("{open}{replacement}{close}"));
            row.replace(updated);
            expected.push(replacement.clone())
        }
        let actual = scan(std::iter::once(&row.text))
            .into_iter()
            .filter_map(|t| t.formula)
            .filter(|f| !f.display)
            .map(|f| f.source);
        ensure!(
            !unclosed(&row.text) && actual.eq(expected.into_iter().rev()),
            "AI 修正改变了公式范围。"
        )
    }
    Ok(())
}
pub(super) fn connection(ai: &Session, i: usize) -> Option<send::Connection> {
    let mut c = ai.connection.clone()?;
    c.choose(ai.book.as_ref()?.header(i), None, &ai.models)
        .ok()?;
    Some(c)
}
pub(super) fn check(
    start: &Draft,
    mut draft: Draft,
    conn: Option<send::Connection>,
) -> Result<Draft> {
    let changed = model::validate(start, &draft, false)?;
    for r in &draft.rows {
        if !r.locked && !start.rows.iter().any(|p| p.id == r.id && p.text == r.text) {
            ensure!(
                !unclosed(&r.text),
                "行内公式的定界符没有配对，请补全后再保存。"
            )
        }
    }
    let mut issues = vec![];
    for f in changed {
        if let Err(e) = math::compile(std::slice::from_ref(&f)) {
            if f.display || conn.is_none() {
                return Err(e.context("公式未通过 TeX 校验，已保留整理稿。"));
            }
            issues
                .push(json!({"id":issues.len().to_string(),"tex":f.source,"error":diagnostic(&e)}))
        }
    }
    if !issues.is_empty() {
        let reply = conn.unwrap().repair(&issues)?;
        let map = replacements(&issues, &reply)?;
        apply(start, &mut draft, &map)?;
        compile_changes(model::validate(start, &draft, false)?)?;
    }
    Ok(draft)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn reject_invalid_repairs_and_preserve_surrounding_prose() {
        let issues = [json!({"id":"0","tex":"xx"})];
        for bad in ["$z$", r"x\) 写回正文 \(", "z\nx", r"\label{other} x"] {
            let raw = json!({"repairs":[{"id":"0","tex":bad}]}).to_string();
            assert!(replacements(&issues, &raw).is_err())
        }
        let start = model::base(&json!({"Id":"a","Answer":"前文"})).unwrap();
        let mut d = start.clone();
        d.rows[0].text = r"前文 $xx$ 保留 \(\alpha\) 和 \(xx\)".into();
        let end = d.rows[0].text.encode_utf16().count();
        d.rows[0]
            .links
            .push(Link::new("b".into(), end, "引用".into()));
        apply(&start, &mut d, &HashMap::from([("xx".into(), "x".into())])).unwrap();
        assert_eq!(d.rows[0].text, r"前文 $x$ 保留 \(\alpha\) 和 \(x\)");
        assert_eq!(
            d.rows[0].links[0].offset,
            d.rows[0].text.encode_utf16().count()
        );
        assert!(unclosed("错误 $x"));
        assert!(!unclosed(r"\$1 与 $x$ 和 \(\alpha\)"));
    }
}
