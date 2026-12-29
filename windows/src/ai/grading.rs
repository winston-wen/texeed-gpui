//! Assessments refer to an immutable submission. Editing a draft must never
//! mutate the old answer, or resurrect feedback from a previous field version.
use super::*;
use regex::Regex;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};

pub(super) const INSTRUCTIONS: &str = include_str!("../../../prompts/tasks/Grading.md");
const KEY: &str = "texeedFormGradingV1";
const APPLIED: &str = "texeedFormGradingAppliedV1";
static BLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?ms)^\x60{3}texeed-grade[ \t]*\r?\n(.+?)\r?\n\x60{3}[ \t]*(?:\r?\n|$)").unwrap()
});
fn hash(t: &Value) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(text(&t["Answer"]).as_bytes()) {
        write!(out, "{byte:02X}").unwrap()
    }
    out
}
pub(super) fn applied(t: &Value) -> bool {
    t[APPLIED].is_string() && t[APPLIED] == hash(t)
}
pub(super) fn display(raw: &str) -> String {
    BLOCK.replace_all(raw, "").trim_end().to_owned()
}
fn unique(turns: &[Value], id: &str) -> Option<usize> {
    if id.is_empty() {
        return None;
    }
    let mut iter = turns.iter().enumerate().filter(|(_, t)| t["Id"] == id);
    let (n, _) = iter.next()?;
    iter.next().is_none().then_some(n)
}
use form::submissions;
pub(super) fn manifest(
    turns: &[Value],
    input: &mut Vec<Value>,
    window: Option<u64>,
) -> HashSet<String> {
    let mut complete = HashSet::new();
    let Some((current, history)) = turns.split_last() else {
        return complete;
    };
    let mut ids = Vec::new();
    let mut previous = HashSet::new();
    let mut seen = HashSet::new();
    for s in submissions(current).chain(
        history
            .iter()
            .rev()
            .flat_map(submissions)
            .filter(|s| previous.insert(text(&s["TurnId"])))
            .take(3),
    ) {
        let id = text(&s["TurnId"]);
        if seen.insert(id) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        return complete;
    }
    const INTRO: &str =
        "可供判题的最近表单快照。这是历史资料，当前消息中更新的提交优先。资料不完整时不要猜测。\n";
    let at = input.len().saturating_sub(1);
    let reserve = json!({"unavailable":ids})
        .to_string()
        .encode_utf16()
        .count()
        + 120;
    let mut remaining =
        budget::grading_budget(window).saturating_sub(reserve + INTRO.encode_utf16().count());
    if remaining == 0 {
        input.insert(at,json!({"role":"user","content":"[本次待判题表单过多，无法完整提供源题；不要判对错，请用户分批提交。]"}));
        return complete;
    }
    let mut available = vec![];
    let mut missing = vec![];
    for id in ids {
        let record=unique(history,id).and_then(|n|{
            let source=&history[n];
            if source[form::PROTOCOL]!=1 {return None}
            let (sent,s)=form::latest(turns,id)?;
            let answer=text(&source["Answer"]);
            let visible;
            let answer=if applied(source) {visible=display(answer); &visible} else {answer};
            if answer.encode_utf16().count()+text(&source["Question"]).encode_utf16().count()>remaining {return None}
            Some(json!({"turn":id,"submission":sent["Id"],"question":source["Question"],"answer":answer,
                "values":s["Values"],"attachments":s["Attachments"]}))
        });
        if let Some(row) = record
            && let Some(left) = remaining.checked_sub(row.to_string().encode_utf16().count() + 1)
        {
            remaining = left;
            available.push(row);
            complete.insert(id.to_string());
        } else {
            missing.push(id)
        }
    }
    let mut data = json!({"forms":available,"unavailable":missing});
    if !missing.is_empty() {
        data["reason"] = json!("源题超出预算或不可用；不要判对错，请用户缩小范围。");
    }
    input.insert(
        at,
        json!({"role":"user","content":format!("{INTRO}{data}")}),
    );
    complete
}
fn valid(state: &Value) -> bool {
    state["Version"] == 1
        && state["Records"].is_array()
        && state["Invalidated"].is_array()
        && (state["FieldVersions"].is_null() || state["FieldVersions"].is_object())
        && array(&state["Records"]).iter().all(|r| {
            r["Fields"].is_object()
                && r["Values"].is_object()
                && !text(&r["ReplyId"]).is_empty()
                && !text(&r["SubmissionId"]).is_empty()
        })
}
fn available(turns: &[Value], id: &str, r: &Value) -> Option<usize> {
    let n = unique(turns, text(&r["ReplyId"]))?;
    let sent = unique(turns, text(&r["SubmissionId"]))?;
    submissions(&turns[sent])
        .any(|s| {
            s["TurnId"] == id && s["Values"] == r["Values"] && s["Attachments"] == r["Attachments"]
        })
        .then_some(n)
}
pub(super) fn reopened(turns: &[Value], source: &Value) -> bool {
    let state = &source[KEY];
    if !valid(state) {
        return false;
    }
    let id = text(&source["Id"]);
    let Some((idx, n)) = array(&state["Records"])
        .iter()
        .rev()
        .enumerate()
        .find_map(|(idx, r)| available(turns, id, r).map(|n| (idx, n)))
    else {
        return false;
    };
    (idx > 0 || state["Reopened"] == true)
        && !turns[n + 1..]
            .iter()
            .any(|t| submissions(t).any(|s| s["TurnId"] == id))
}
pub(super) fn close(source: &mut Value) {
    if valid(&source[KEY]) {
        source[KEY]["Reopened"] = json!(false)
    }
}
pub(super) fn invalidate(source: &mut Value, key: &str) {
    let Some(state) = source.get_mut(KEY) else {
        return;
    };
    if !valid(state) || array(&state["Records"]).is_empty() {
        return;
    }
    state["FieldVersions"][key] = json!(
        state["FieldVersions"][key]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(1)
    );
    if !array(&state["Invalidated"]).iter().any(|k| k == key) {
        state["Invalidated"]
            .as_array_mut()
            .unwrap()
            .push(json!(key))
    }
}
pub(super) fn feedback(
    turns: &[Value],
    source: &Value,
    form: &Schema,
) -> BTreeMap<String, (&'static str, String)> {
    let state = &source[KEY];
    let mut marks = BTreeMap::new();
    if !valid(state) {
        return marks;
    }
    let id = text(&source["Id"]);
    for c in form.controls() {
        let key = &c.key;
        let Some(r) = array(&state["Records"])
            .iter()
            .rev()
            .find(|r| r["Fields"][key].is_object() && available(turns, id, r).is_some())
        else {
            continue;
        };
        let version = |v: &Value| v["FieldVersions"][key].as_u64().unwrap_or_default();
        if version(r) != version(state)
            || state["FieldVersions"].is_null()
                && array(&state["Invalidated"]).iter().any(|v| v == key)
        {
            continue;
        }
        if c.kind() != "file" {
            let old = r["Values"][key]
                .as_str()
                .or(r["Values"][c.id()].as_str())
                .unwrap_or(if c.kind() == "checkbox" { "false" } else { "" });
            if form.values.get(key).is_none_or(|s| s != old) {
                continue;
            }
        }
        let field = &r["Fields"][key];
        let (mark, name) = match text(&field["Result"]) {
            "correct" => ("✓", "正确"),
            "incorrect" => ("✕", "错误"),
            "uncertain" => ("?", "待核实"),
            _ => continue,
        };
        marks.insert(
            key.clone(),
            (
                mark,
                format!("AI 判定为{name}\n{}", text(&field["Comment"]))
                    .trim_end()
                    .to_owned(),
            ),
        );
    }
    marks
}

#[derive(serde::Deserialize)]
struct Assessment {
    forms: Vec<Report>,
}
#[derive(serde::Deserialize)]
struct Report {
    turn: String,
    submission: String,
    #[serde(deserialize_with = "fields")]
    fields: BTreeMap<String, FieldGrade>,
}
#[derive(serde::Deserialize)]
struct FieldGrade {
    result: String,
    #[serde(default)]
    comment: String,
}
fn fields<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<BTreeMap<String, FieldGrade>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, FieldGrade>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a unique assessment per field")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, v)) = map.next_entry()? {
                if out.len() >= 200 || out.insert(key, v).is_some() {
                    return Err(serde::de::Error::custom("duplicate or too many grades"));
                }
            }
            Ok(out)
        }
    }
    deserializer.deserialize_map(Unique)
}

// Stage every source before committing any of them. Keep unknown fields and
// expose a malformed block as ordinary reply text instead of silently losing it.
fn plan(turns: &[Value], n: usize, allowed: &HashSet<String>) -> Option<Vec<(usize, Value)>> {
    let reply = &turns[n];
    if reply["AnsweredAt"].is_null()
        || reply["Incomplete"] == true
        || unique(turns, text(&reply["Id"]))? != n
    {
        return None;
    }
    let mut found = BLOCK.captures_iter(text(&reply["Answer"]));
    let raw = found.next()?.get(1)?.as_str();
    if found.next().is_some() || raw.encode_utf16().count() > 30000 {
        return None;
    }
    let batch = serde_json::from_str::<Assessment>(raw).ok()?;
    if !(1..=20).contains(&batch.forms.len()) {
        return None;
    }
    let mut changes = vec![];
    let mut seen = HashSet::new();
    for report in batch.forms {
        let id = &report.turn;
        if !allowed.contains(id) || !seen.insert(id.clone()) || report.fields.is_empty() {
            return None;
        }
        let pos = unique(turns, id)?;
        let source = &turns[pos];
        let (submitted, snapshot) = form::latest(turns, id)?;
        let sent = unique(turns, &report.submission)?;
        if submitted["Id"] != report.submission
            || pos >= sent
            || sent > n
            || source[form::PROTOCOL] != 1
        {
            return None;
        }
        let schema = Schema::read(source, turns);
        let mut fields = json!({});
        for (key, g) in report.fields {
            if !schema.controls().any(|c| c.key == key)
                || !matches!(g.result.as_str(), "correct" | "incorrect" | "uncertain")
                || g.comment.encode_utf16().count() > 500
            {
                return None;
            }
            fields[key] = json!({"Result":g.result,"Comment":g.comment});
        }
        let mut state = source
            .get(KEY)
            .cloned()
            .unwrap_or_else(|| json!({"Version":1,"Records":[],"Invalidated":[]}));
        if !valid(&state)
            || array(&state["Records"])
                .iter()
                .any(|r| r["ReplyId"] == reply["Id"])
        {
            return None;
        }
        if state["FieldVersions"].is_null() {
            state["FieldVersions"] = json!({})
        }
        let values = snapshot["Values"].as_object()?;
        let mut out = source.clone();
        if !reopened(turns, source) && source.get(form::REOPEN).is_none() {
            if out[DRAFT].is_null() {
                out[DRAFT] = json!({})
            }
            out[DRAFT].as_object_mut()?.extend(values.clone());
        }
        let record = json!({"ReplyId":reply["Id"],"ReplyTime":reply["AnsweredAt"],"SubmissionId":submitted["Id"],"Fields":fields,"Values":values,"Attachments":snapshot["Attachments"],"FieldVersions":state["FieldVersions"]});
        state["Records"].as_array_mut()?.push(record);
        state["Invalidated"] = json!([]);
        state["Reopened"] = json!(true);
        out[KEY] = state;
        changes.push((pos, out));
    }
    Some(changes)
}
pub(super) fn apply(
    turns: &mut [Value],
    n: usize,
    allowed: &HashSet<String>,
) -> Vec<(usize, Value)> {
    if allowed.is_empty() {
        return vec![];
    }
    let Some(mut changes) = plan(turns, n, allowed) else {
        return vec![];
    };
    for (idx, source) in &mut changes {
        std::mem::swap(source, &mut turns[*idx])
    }
    turns[n][APPLIED] = json!(hash(&turns[n]));
    changes
}
pub(super) fn rollback(turns: &mut [Value], n: usize, old: Vec<(usize, Value)>) {
    if old.is_empty() {
        return;
    }
    for (idx, source) in old {
        turns[idx] = source
    }
    turns[n].as_object_mut().unwrap().remove(APPLIED);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Vec<Value> {
        let s = json!({"TurnId":"exercise","Values":{"text:a":"1","checkbox:b":"true"}});
        let raw = format!(
            "解答\n\n\x60\x60\x60texeed-grade\n{}\n\x60\x60\x60",
            json!({"forms":[{"turn":"exercise","submission":"submit","fields":{"text:a":{"result":"incorrect"},"checkbox:b":{"result":"correct"}}}]})
        );
        vec![
            json!({"Id":"exercise","Question":"practice",form::PROTOCOL:1,"Answer":"{{text:a}} {{checkbox:b:选项}}",form::LOCK:s}),
            json!({"Id":"submit","Question":"批改",form::SUBMISSIONS:[s],"Answer":raw,"AnsweredAt":"now"}),
        ]
    }
    fn allowed() -> HashSet<String> {
        HashSet::from(["exercise".into()])
    }
    #[::core::prelude::v1::test]
    fn matching_snapshot_unlocks_and_revisions_do_not_resurrect_old_marks() {
        let mut rows = sample();
        invalidate(&mut rows[0], "text:a");
        assert!(rows[0].get(KEY).is_none());
        let saved = rows.clone();
        let restore = apply(&mut rows, 1, &allowed());
        let schema = Schema::read(&rows[0], &rows);
        assert!(!schema.locked);
        assert_eq!(schema.feedback.len(), 2);
        assert_eq!(Schema::read(&rows[1], &rows).segments[0].text, "解答");
        assert!(apply(&mut rows, 1, &allowed()).is_empty());
        rollback(&mut rows, 1, restore);
        assert_eq!(rows, saved);
        apply(&mut rows, 1, &allowed());
        invalidate(&mut rows[0], "text:a");
        let state = Schema::read(&rows[0], &rows);
        assert_eq!(state.feedback.len(), 1);
        assert!(state.feedback.contains_key("checkbox:b"));
        rows[1][form::SUBMISSIONS][0]["Values"]["checkbox:b"] = json!("false");
        assert!(Schema::read(&rows[0], &rows).feedback.is_empty());
        assert!(Schema::read(&rows[0], &rows).locked);
        rows[1]["Answer"] = json!("changed");
        assert!(!applied(&rows[1]))
    }
    #[::core::prelude::v1::test]
    fn rejects_cross_turn_stale_duplicate_and_partial_grades() {
        let original = sample();
        let body = text(&original[1]["Answer"]);
        for invalid in [
            body.replace("submit", "bogus"),
            body.replace("text:a", "text:missing"),
            body.replace("incorrect", "good"),
            body.replace("checkbox:b", "text:a"),
            body.replace(
                "incorrect",
                &format!("incorrect\",\"comment\":\"{}", "字".repeat(501)),
            ),
            format!("{body}\n{body}"),
        ] {
            let mut rows = original.clone();
            rows[1]["Answer"] = json!(invalid);
            assert!(apply(&mut rows, 1, &allowed()).is_empty());
            assert_eq!(rows[0], original[0]);
            assert!(!applied(&rows[1]));
        }
        let mut rows = original.clone();
        rows.push(json!({"Id":"again",form::SUBMISSIONS:original[1][form::SUBMISSIONS]}));
        assert!(apply(&mut rows, 1, &allowed()).is_empty());
        let mut rows = original.clone();
        rows[0][KEY] = json!({"Version":2,"future":true});
        assert!(apply(&mut rows, 1, &allowed()).is_empty());
        assert_eq!(rows[0][KEY]["future"], true);
        let mut rows = original.clone();
        assert!(apply(&mut rows, 1, &HashSet::new()).is_empty());
        rows[1]["Incomplete"] = json!(true);
        assert!(apply(&mut rows, 1, &allowed()).is_empty());
    }
    #[::core::prelude::v1::test]
    fn preserves_all_current_and_three_recent_sources_within_context() {
        let mut turns=(0..8).map(|n|json!({"Id":n.to_string(),form::PROTOCOL:1,"Question":"题","Answer":"{{text:a}}"})).collect::<Vec<_>>();
        let sub = |n: usize| json!({"TurnId":n.to_string(),"Values":{"text:a":n.to_string()}});
        for n in 0..4 {
            turns.push(json!({"Id":format!("old{n}"),form::SUBMISSIONS:[sub(n)]}));
        }
        turns.push(json!({"Id":"now",form::SUBMISSIONS:[sub(4),sub(5),sub(6),sub(7)],"texeedFormSubmissionV1":sub(0)}));
        let mut input = vec![];
        assert_eq!(
            manifest(&turns, &mut input, None),
            (1..8).map(|n| n.to_string()).collect()
        );
        input.clear();
        turns[4]["Answer"] = json!("🧭".repeat(500));
        let allowed = manifest(&turns, &mut input, Some(4096));
        assert!(!allowed.contains("4"));
        assert!(allowed.contains("5"));
        let record = text(&input[0]["content"]);
        assert!(record.encode_utf16().count() <= 1024);
        assert!(record.contains("不要判对错"));
        input.clear();
        turns.last_mut().unwrap()[form::SUBMISSIONS] =
            json!([{"TurnId":"a".repeat(980),"Values":{}}]);
        assert!(manifest(&turns, &mut input, Some(4096)).is_empty());
        assert!(text(&input[0]["content"]).contains("分批提交"));
    }
    #[::core::prelude::v1::test]
    fn omitted_source_cannot_be_graded() {
        let mut turns = sample();
        let mut input = vec![json!({"role":"user","content":"批改"})];
        assert_eq!(manifest(&turns, &mut input, None), allowed());
        assert_eq!(input.last().unwrap()["content"], "批改");
        turns[0]["Answer"] = json!("字".repeat(33000));
        assert!(manifest(&turns, &mut input, None).is_empty());
    }
}
