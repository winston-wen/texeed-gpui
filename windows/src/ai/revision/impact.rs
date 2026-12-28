//! Positions are presentation data. Resolve old references against the old
//! row first, then verify that the new key still selects that same formula.
use super::*;
use math::notation::{Token, scan};
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

fn references(turn: &Value) -> BTreeSet<(String, String)> {
    let mut list = BTreeSet::new();
    let mut read = |id: String, s: &str| {
        for key in scan(std::iter::once(s))
            .into_iter()
            .filter_map(|t| t.reference)
        {
            list.insert((id.clone(), key));
        }
    };
    read(String::new(), text(&turn["Question"]));
    for (id, s) in model::parts(turn) {
        read(id, s)
    }
    for row in array(&turn["UserRevisionDraft"]["Rows"]) {
        read(text(&row["SegmentId"]).into(), text(&row["Text"]))
    }
    list
}
struct Display {
    seg: String,
    row: String,
    token: Token,
}
fn formulas(d: &Draft) -> Vec<Display> {
    let mut segments = vec![];
    for r in &d.rows {
        if segments.last() != Some(&r.segment_id) {
            segments.push(r.segment_id.clone())
        }
    }
    let parts: Vec<_> = segments.iter().map(|id| assemble(&d.rows, id)).collect();
    scan(parts.iter().map(|p| &p.0))
        .into_iter()
        .filter(|t| t.formula.as_ref().is_some_and(|f| f.display))
        .filter_map(|t| {
            let index = parts[t.segment]
                .1
                .iter()
                .find(|(_, range)| range.contains(&t.range.start))?
                .0;
            Some(Display {
                seg: segments[t.segment].clone(),
                row: d.rows[index].id.clone(),
                token: t,
            })
        })
        .collect()
}
fn resolve(list: &[Display], key: &str, seg: Option<&str>) -> Option<usize> {
    let mut iter = list.iter().enumerate().filter(|(_, d)| {
        let t = &d.token;
        seg.is_none_or(|s| s == d.seg)
            && (t.label.as_deref() == Some(key)
                || t.tag.as_deref() == Some(key)
                || key
                    .strip_prefix("eq-")
                    .is_some_and(|n| t.tag.as_deref() == Some(n)))
    });
    let (i, _) = iter.next()?;
    iter.next().is_none().then_some(i)
}
fn counterpart(old: &[Display], new: &[Display], k: usize, splits: &Value) -> Option<usize> {
    let prior = &old[k];
    let group = new
        .iter()
        .enumerate()
        .filter(|(_, v)| v.row == prior.row || splits[&v.row] == prior.row)
        .collect::<Vec<_>>();
    let same =
        |v: &Display| v.token.formula == prior.token.formula && v.token.label == prior.token.label;
    if group.len() == 1 && old.iter().filter(|d| d.row == prior.row).count() == 1 {
        return Some(group[0].0);
    }
    if group.len() > 1 && group.iter().any(|(_, v)| splits[&v.row] == prior.row) {
        let matched = group
            .iter()
            .filter(|(_, v)| v.token.label.is_some() && v.token.label == prior.token.label)
            .collect::<Vec<_>>();
        return (matched.len() == 1).then(|| matched[0].0);
    }
    let exact = group.iter().filter(|(_, v)| same(v)).collect::<Vec<_>>();
    if exact.len() == 1 {
        return Some(exact[0].0);
    }
    prior.token.label.as_ref()?;
    let labeled = new
        .iter()
        .enumerate()
        .filter(|(_, v)| same(v))
        .collect::<Vec<_>>();
    (labeled.len() == 1).then(|| labeled[0].0)
}

pub(super) fn aliases(
    turns: &[Value],
    n: usize,
    start: &Draft,
    draft: &Draft,
    next: &mut Value,
) -> Result<Vec<(usize, Value)>> {
    let old = formulas(start);
    let new = formulas(draft);
    let own = references(next);
    let keys = own
        .iter()
        .map(|(seg, key)| scope(seg, key))
        .collect::<HashSet<_>>();
    if let Some(obj) = next["EquationReferenceAliases"].as_object_mut() {
        obj.retain(|key, _| keys.contains(key))
    }
    if old.is_empty()
        || old
            .iter()
            .map(|v| (&v.row, &v.token.original))
            .eq(new.iter().map(|v| (&v.row, &v.token.original)))
    {
        return Ok(vec![]);
    }
    let mut updates = vec![];
    let splits = draft.extra.get("gpuiSplits").unwrap_or(&Value::Null);
    for (owner, t) in turns.iter().enumerate() {
        let mut aliases = if n == owner {
            next["EquationReferenceAliases"].clone()
        } else {
            t["EquationReferenceAliases"].clone()
        };
        for pair in references(t) {
            if n == owner && !own.contains(&pair) {
                continue;
            }
            let (segment, label) = pair;
            let Some((target, key, qualified)) = equations::binding(turns, owner, &segment, &label)
            else {
                continue;
            };
            if target != n {
                continue;
            }
            let seg = (!qualified).then_some(segment.as_str());
            let local = if qualified {
                label.split_once(':').unwrap().1
            } else {
                &label
            };
            let Some(k) = resolve(&old, key, seg) else {
                continue;
            };
            let broken = || {
                anyhow::anyhow!(
                    "第 {} 轮仍引用公式 \\eqref{{{label}}}。请保留被引公式和原标签，或先确认新的引用目标。",
                    owner + 1
                )
            };
            let found = counterpart(&old, &new, k, splits).ok_or_else(broken)?;
            let idx = scope(&segment, &label);
            if resolve(&new, local, seg) == Some(found) {
                if let Some(obj) = aliases.as_object_mut() {
                    obj.remove(&idx);
                }
            } else {
                let prev = &old[k].token;
                if prev.label.as_deref() == Some(local)
                    || key == local
                        && prev.tag.as_deref() != Some(local)
                        && local.strip_prefix("eq-") != prev.tag.as_deref()
                {
                    return Err(broken());
                }
                let token = &new[found].token;
                let effective = token
                    .label
                    .clone()
                    .or_else(|| token.tag.as_ref().map(|s| format!("eq-{s}")))
                    .ok_or_else(broken)?;
                if resolve(&new, &effective, seg) != Some(found) {
                    return Err(broken());
                }
                aliases[&idx] = json!(effective)
            }
        }
        if owner == n {
            next["EquationReferenceAliases"] = aliases
        } else if aliases != t["EquationReferenceAliases"] {
            updates.push((owner, aliases))
        }
    }
    Ok(updates)
}
fn scope(segment: &str, label: &str) -> String {
    if label
        .split_once(':')
        .is_some_and(|(n, _)| n.parse::<usize>().is_ok())
    {
        label.into()
    } else {
        format!("{segment}\n{label}")
    }
}
static SYMBOL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\\[a-zA-Z]+|[a-zA-Zα-ωΑ-Ω])(_(?:\{[a-zA-Z0-9]+\}|[a-zA-Z0-9])|[₀-₉]+)?(['′]+)?")
        .unwrap()
});
static COMMAND: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\(?:begin|end|text|operatorname|mathrm)\s*\{[^{}]*\}").unwrap());
fn symbols(s: &str, math: bool) -> BTreeSet<String> {
    const GREEK: &str = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma tau upsilon phi chi psi omega";
    const LETTERS: &str = "αβγδεζηθικλμνξοπρστυφχψω";
    SYMBOL
        .captures_iter(&COMMAND.replace_all(s, " "))
        .filter_map(|m| {
            let mut name = m[1].to_owned();
            if !math && name.is_ascii() {
                return None;
            }
            if let Some(tex) = name.strip_prefix('\\') {
                let i = GREEK
                    .split_whitespace()
                    .position(|w| w.eq_ignore_ascii_case(tex))?;
                let c = LETTERS.chars().nth(i)?;
                name = if tex.starts_with(char::is_uppercase) {
                    c.to_uppercase().collect()
                } else {
                    c.to_string()
                }
            }
            if let Some(sub) = m.get(2) {
                name.push('_');
                for c in sub.as_str().trim_matches(['_', '{', '}']).chars() {
                    name.push(if ('₀'..='₉').contains(&c) {
                        (b'0' + (c as u32 - '₀' as u32) as u8) as char
                    } else {
                        c
                    })
                }
            }
            if let Some(p) = m.get(3) {
                name.push_str(&p.as_str().replace('′', "'"))
            }
            Some(name)
        })
        .collect()
}
fn expressions(source: &str) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for f in scan(std::iter::once(source))
        .into_iter()
        .filter_map(|t| t.formula)
    {
        *counts.entry(f.source).or_default() += 1
    }
    counts
}
pub(super) fn related(
    turns: &[Value],
    index: usize,
    before: &str,
    after: &str,
) -> BTreeMap<String, Value> {
    let n = index + 1;
    let mention = Regex::new(&format!(
        r"第\s*0*{n}\s*轮|(?:公式|式)\s*[（(]\s*0*{n}\s*[:：]"
    ))
    .unwrap();
    let removed = before
        .split(['。', '！', '？', '；', '\r', '\n'])
        .map(str::trim)
        .filter(|s| s.encode_utf16().count() >= 12 && !after.contains(s))
        .collect::<Vec<_>>();
    let a = expressions(before);
    let b = expressions(after);
    let mut changed = symbols(before, false)
        .symmetric_difference(&symbols(after, false))
        .cloned()
        .collect::<BTreeSet<_>>();
    for expr in a.keys().chain(b.keys()).filter(|s| a.get(*s) != b.get(*s)) {
        changed.extend(symbols(expr, true))
    }
    let mut found = BTreeMap::new();
    for (k, t) in turns.iter().enumerate() {
        if k == index || !model::can_edit(t) {
            continue;
        }
        let mut reasons = BTreeSet::new();
        if array(&t["SentAnnotations"])
            .iter()
            .any(|e| e["AnswerAnchor"]["TurnId"] == turns[index]["Id"])
        {
            reasons.insert("提问引用了改稿轮次".to_owned());
        }
        for (id, s) in model::parts(t) {
            if mention.is_match(s) {
                reasons.insert(format!("正文提及第 {n} 轮"));
            }
            if removed.iter().any(|v| s.contains(v)) {
                reasons.insert("正文沿用了已修改的表述".into());
            }
            let mut syms = if changed.is_empty() {
                BTreeSet::new()
            } else {
                symbols(s, false)
            };
            for tok in scan(std::iter::once(s)) {
                if let Some(key) = tok.reference
                    && equations::binding(turns, k, &id, &key).is_some_and(|v| v.0 == index)
                {
                    reasons.insert(format!("请核对公式引用 {key}"));
                }
                if !changed.is_empty()
                    && let Some(f) = tok.formula
                {
                    syms.extend(symbols(&f.source, true))
                }
            }
            let shared = changed.intersection(&syms).cloned().collect::<Vec<_>>();
            if !shared.is_empty() {
                reasons.insert(format!("请核对符号 {} 的定义和结论", shared.join("、")));
            }
        }
        if !reasons.is_empty() {
            found.insert(
                text(&t["Id"]).to_owned(),
                json!({"target":t["Id"],"turn":k+1,"reasons":reasons}),
            );
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn renumber_legacy_reference_and_reject_ambiguous_removal() {
        let turns = vec![
            json!({"Id":"a","Answer":"$$x$$\n\n$$y$$"}),
            json!({"Id":"b","Answer":r"见 \eqref{1:2}。"}),
            json!({"Id":"c","Answer":"$x=1$"}),
            json!({"Id":"d","Answer":"$z$"}),
        ];
        let start = model::base(&turns[0]).unwrap();
        let mut d = start.clone();
        d.rows.remove(0);
        let mut next = model::propose(&turns[0], &start, &d, "ai", Some("op")).unwrap();
        let changes = aliases(&turns, 0, &start, &d, &mut next).unwrap();
        assert_eq!(changes[0].1["1:2"], "eq-1");
        let mut wrong = start.clone();
        wrong.rows.remove(1);
        assert!(aliases(&turns, 0, &start, &wrong, &mut next).is_err());
        let linked = related(&turns, 0, text(&turns[0]["Answer"]), text(&next["Answer"]));
        assert_eq!(linked.keys().cloned().collect::<Vec<_>>(), ["b", "c"]);
        assert_eq!(symbols(r"\alpha_{1}", true), symbols("α₁", false));
    }
}
