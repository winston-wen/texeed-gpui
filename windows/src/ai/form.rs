//! TeXeed answer controls, version 1. Fields belong to a turn, never a screen row.
use super::grading;
use markdown::{ParseOptions, mdast::Node};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet},
    ops::Range,
    sync::LazyLock,
};

pub const PROTOCOL: &str = "texeedFormProtocolVersion";
pub const DRAFT: &str = "texeedFormDraftV1";
pub const LOCK: &str = "texeedFormLockedV1";
pub const SUBMISSIONS: &str = "texeedFormSubmissionsV1";
pub const REOPEN: &str = "texeedFormManualReopenV1";
pub(super) static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"\{\{(?:(text|textarea):([A-Za-z0-9-]{1,64})|radio:([A-Za-z0-9-]{1,64}):([A-Za-z0-9-]{1,64}):([^{}\r\n:|]{1,80})|(checkbox|file):([A-Za-z0-9-]{1,64}):([^{}\r\n:|]{1,80}))\}\}"
).unwrap()
});

#[derive(Debug, Clone)]
pub struct Control {
    pub key: String,
    pub label: String,
    pub option: String,
    pub range: Range<usize>,
    pub block: bool,
}
impl Control {
    pub fn kind(&self) -> &str {
        self.key.split_once(':').unwrap().0
    }
    pub fn id(&self) -> &str {
        self.key.split_once(':').unwrap().1
    }
}
#[derive(Debug, Clone)]
pub struct Table {
    pub cells: Vec<Vec<Range<usize>>>,
    pub align: Vec<markdown::mdast::AlignKind>,
}
#[derive(Debug, Clone)]
pub struct Segment {
    pub final_answer: bool,
    pub id: String,
    pub text: String,
    pub headings: Vec<super::sections::Heading>,
    pub controls: Vec<Control>,
    pub tables: Vec<Table>,
    pub frozen: Option<Value>,
}
impl Segment {
    pub(super) fn parse(id: &str, text: &str, enabled: bool) -> Self {
        let mut s = Self {
            final_answer: false,
            id: id.to_string(),
            text: text.to_string(),
            headings: vec![],
            controls: vec![],
            tables: vec![],
            frozen: None,
        };
        let interactive = enabled && text.contains("{{");
        if interactive || text.contains('#') || text.contains("==") || text.contains("--") {
            let mut options = ParseOptions::gfm();
            options.constructs.math_text = true;
            options.constructs.math_flow = true;
            if let Ok(doc) = markdown::to_mdast(text, &options) {
                if interactive {
                    s.visit(&doc, false);
                    // The native Markdown table keeps its alignment, selection
                    // and links even when another table in the turn is a form.
                    s.tables.retain(|rows| {
                        let mut cells = rows.cells.iter().flatten();
                        let Some(first) = cells.next() else {
                            return false;
                        };
                        let end = cells.next_back().unwrap_or(first).end;
                        let i = s.controls.partition_point(|c| c.range.start < first.start);
                        s.controls.get(i).is_some_and(|c| c.range.start < end)
                    });
                }
                s.headings = super::sections::scan(&doc, text);
            }
        }
        s
    }
    fn visit(&mut self, node: &Node, cell: bool) {
        let cell = cell || matches!(node, Node::TableCell(_));
        if let Node::Table(t) = node {
            self.tables.push(Table {
                align: t.align.clone(),
                cells: t
                    .children
                    .iter()
                    .map(|r| {
                        r.children()
                            .into_iter()
                            .flatten()
                            .filter_map(|c| {
                                let p = c.position()?;
                                Some(p.start.offset..p.end.offset)
                            })
                            .collect()
                    })
                    .collect(),
            });
        }
        if let Node::Text(t) = node
            && let Some(p) = &t.position
        {
            let start = p.start.offset;
            let literal = &self.text[start..p.end.offset];
            for cap in TOKEN.captures_iter(literal) {
                let token = cap.get(0).unwrap();
                let range = start + token.start()..start + token.end();
                if self.text[..range.start]
                    .bytes()
                    .rev()
                    .take_while(|&x| x == b'\\')
                    .count()
                    % 2
                    == 1
                {
                    continue;
                }
                let (kind, id, label, option) = if cap.get(1).is_some() {
                    (&cap[1], &cap[2], "", "")
                } else if cap.get(3).is_some() {
                    ("radio", &cap[3], &cap[5], &cap[4])
                } else {
                    (&cap[6], &cap[7], &cap[8], "")
                };
                if label.encode_utf16().count() > 80 {
                    continue;
                }
                let line_start = self.text[..range.start].rfind('\n').map_or(0, |n| n + 1);
                let line_end = self.text[range.end..]
                    .find('\n')
                    .map_or(self.text.len(), |n| n + range.end);
                let block = !cell && self.text[line_start..line_end].trim() == token.as_str();
                self.controls.push(Control {
                    key: format!("{kind}:{id}"),
                    label: label.into(),
                    option: option.into(),
                    range,
                    block,
                });
            }
        }
        if let Some(items) = node.children() {
            for child in items {
                self.visit(child, cell)
            }
        }
    }
}

pub fn array(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
pub fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
pub(super) fn submissions(t: &Value) -> impl Iterator<Item = &Value> {
    let legacy = t
        .get("texeedFormSubmissionV1")
        .filter(|_| t.get(SUBMISSIONS).is_none());
    array(&t[SUBMISSIONS])
        .iter()
        .chain(legacy)
        .filter(|s| !text(&s["TurnId"]).is_empty() && s["Values"].is_object())
}

pub(super) fn has_response(submission: &Value) -> bool {
    submission["Values"].as_object().is_some_and(|values| {
        values.iter().any(|(k, v)| {
            if k.starts_with("checkbox:") {
                v == "true"
            } else {
                !text(v).is_empty()
            }
        })
    })
}

pub fn latest<'a>(turns: &'a [Value], id: &str) -> Option<(&'a Value, &'a Value)> {
    turns.iter().rev().find_map(|t| {
        submissions(t)
            .filter(|s| s["TurnId"] == id)
            .last()
            .map(|s| (t, s))
    })
}
#[derive(Debug)]
pub struct Schema {
    pub segments: Vec<Segment>,
    pub waiting: bool,
    pub locked: bool,
    pub feedback: BTreeMap<String, (&'static str, String)>,
    pub values: BTreeMap<String, String>,
    pub ambiguous: BTreeMap<String, String>,
    unresolved: Vec<String>,
    pub files: BTreeMap<String, Vec<String>>,
    pub previous: BTreeMap<String, Vec<String>>,
}
impl Schema {
    pub fn read(turn: &Value, turns: &[Value]) -> Self {
        let enabled = turn[PROTOCOL] == 1;
        let waiting = turn["EndReason"] == "input";
        let id = text(&turn["Id"]);
        let last = latest(turns, id);
        let reopened = grading::reopened(turns, turn)
            || turn[REOPEN].as_str() == Some(last.map_or("", |(t, _)| text(&t["Id"])));
        let locked = if waiting || reopened {
            None
        } else {
            turn.get(LOCK)
                .filter(|s| s["Values"].is_object())
                .or_else(|| last.map(|(_, s)| s))
        };
        let mut segments = vec![];
        let parts = array(&turn["Segments"]);
        let graded = grading::applied(turn);
        let parse = |id: &str, raw: &str| {
            if graded {
                Segment::parse(id, &grading::display(raw), enabled)
            } else {
                Segment::parse(id, raw, enabled)
            }
        };
        if parts.is_empty() {
            let mut segment = parse("", text(&turn["Answer"]));
            segment.final_answer = !segment.text.is_empty();
            segments.push(segment)
        }
        for part in parts {
            if matches!(text(&part["Kind"]), "activity" | "status")
                || part["Id"] == "request"
                || text(&part["Id"]).starts_with("request-state-")
            {
                continue;
            }
            let mut s = parse(text(&part["Id"]), text(&part["Text"]));
            s.final_answer = part["Kind"] == "final" || part["Kind"].is_null();
            let pending = array(&turn["PendingInputSegmentIds"]).contains(&part["Id"]);
            if let Some(confirmed) = array(&turn["InputReplies"])
                .iter()
                .rev()
                .find(|r| array(&r["SegmentIds"]).contains(&part["Id"]))
            {
                s.frozen = Some(confirmed.clone())
            } else if pending != waiting {
                s.frozen = Some(json!({"Values":turn[DRAFT]}))
            }
            segments.push(s)
        }
        super::sections::number(&mut segments, id);
        let mut schema = Self {
            segments,
            waiting,
            locked: locked.is_some(),
            feedback: BTreeMap::new(),
            values: BTreeMap::new(),
            ambiguous: BTreeMap::new(),
            unresolved: vec![],
            files: BTreeMap::new(),
            previous: if reopened {
                last.and_then(|(_, v)| serde_json::from_value(v["Attachments"].clone()).ok())
                    .unwrap_or_default()
            } else {
                BTreeMap::new()
            },
        };
        let draft = locked.map_or(&turn[DRAFT], |s| &s["Values"]);
        let mut types: BTreeMap<&str, HashSet<&str>> = BTreeMap::new();
        for c in schema.controls() {
            types.entry(c.id()).or_default().insert(c.kind());
        }
        let mut values = BTreeMap::new();
        let mut ambiguous = BTreeMap::new();
        let mut unresolved = vec![];
        for (&id, kinds) in &types {
            let submitted = locked.and_then(|s| s["AmbiguousLegacy"][id].as_str());
            let old = submitted.or_else(|| (kinds.len() > 1).then(|| draft[id].as_str()).flatten());
            let Some(old) = old else {
                continue;
            };
            for kind in kinds {
                let key = format!("{kind}:{id}");
                if submitted.is_some() || *kind == "file" || draft.get(&key).is_none() {
                    ambiguous.insert(id.to_owned(), old.to_owned());
                    unresolved.push(key);
                }
            }
        }
        let mut files = BTreeMap::new();
        for c in schema.controls() {
            if c.kind() == "file" {
                let paths = locked.map_or(&turn["texeedFormFileDraftV1"], |s| &s["Attachments"]);
                files.insert(
                    c.id().into(),
                    array(&paths[c.id()])
                        .iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect(),
                );
                continue;
            }
            let mut val = draft[&c.key].as_str();
            if val.is_none() && types[c.id()].len() == 1 && !ambiguous.contains_key(c.id()) {
                val = draft[c.id()].as_str()
            }
            let default = if c.kind() == "checkbox" { "false" } else { "" };
            values.insert(
                c.key.clone(),
                val.filter(|s| !s.is_empty()).unwrap_or(default).to_owned(),
            );
        }
        schema.values = values;
        schema.ambiguous = ambiguous;
        schema.unresolved = unresolved;
        schema.files = files;
        schema.feedback = grading::feedback(turns, turn, &schema);
        schema
    }
    pub fn controls(&self) -> impl Iterator<Item = &Control> {
        self.segments
            .iter()
            .filter(|s| s.frozen.is_none())
            .flat_map(|s| &s.controls)
    }
    pub fn old_value(&self, c: &Control) -> Option<&str> {
        let value = self.ambiguous.get(c.id())?;
        (c.kind() != "file" && self.unresolved.contains(&c.key)).then_some(value.as_str())
    }

    pub fn assigned(&mut self, key: &str) {
        if self.unresolved.is_empty() {
            return;
        }
        self.unresolved.retain(|v| v != key);
        self.ambiguous.retain(|id, _| {
            self.unresolved
                .iter()
                .any(|v| v.split_once(':').is_some_and(|(_, v)| v == id))
        });
    }

    pub fn complete(&self) -> bool {
        let mut any = false;
        for c in self.controls() {
            let value = self.values.get(&c.key).map(String::as_str).unwrap_or("");
            if c.kind() == "checkbox" {
                any |= value == "true";
                continue;
            }
            if c.kind() == "file" {
                if self.files.get(c.id()).is_none_or(Vec::is_empty) {
                    return false;
                }
            } else if value.trim().is_empty()
                || c.kind() == "radio"
                    && !self.controls().any(|o| o.key == c.key && o.option == value)
            {
                return false;
            }
            any = true;
        }
        any
    }
    pub fn snapshot(&self, id: &str) -> Option<Value> {
        if self.locked || self.controls().next().is_none() {
            return None;
        }
        let mut out = json!({"TurnId":id,"Values":self.values});
        if !self.files.is_empty() {
            out["Attachments"] = json!(self.files)
        }
        if !self.ambiguous.is_empty() {
            out["AmbiguousLegacy"] = json!(self.ambiguous)
        }
        Some(out)
    }
}

// Count the .NET representation even when the connector supports compact UTF-8.
// Submissions contain only string fields, maps and attachment name arrays.
pub(super) fn describe(s: &Value) -> String {
    use super::json_text::encoded;
    fn write(v: &Value) -> String {
        match v {
            Value::String(s) => encoded(s),
            Value::Array(a) => format!("[{}]", a.iter().map(write).collect::<Vec<_>>().join(",")),
            Value::Object(m) => format!(
                "{{{}}}",
                m.iter()
                    .map(|(k, v)| format!("{}:{}", encoded(k), write(v)))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
            _ => v.to_string(),
        }
    }
    let mut out = String::from(
        "用户填写的回答控件（字段键使用 text: 单行、textarea: 多行、radio: 单选、checkbox: 多选加原始字段 id；空字符串表示未填写）：\n",
    );
    let fields = ["TurnId", "Values", "Attachments", "AmbiguousLegacy"]
        .map(|key| format!("\"{key}\":{}", write(&s[key])));
    out.push_str(&format!("{{{}}}", fields.join(",")));
    if s["AmbiguousLegacy"]
        .as_object()
        .is_some_and(|a| !a.is_empty())
    {
        out.push_str("\nAmbiguousLegacy 中的旧值因多个不同类型的控件共用同一 ID 而无法确定归属，请先向用户核对，不要推断。");
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    fn sample(body: &str) -> Value {
        json!({"Id":"turn",PROTOCOL:1,"Answer":body})
    }
    #[test]
    fn response_presence_and_legacy_snapshot() {
        for (value, want) in [
            (json!({"checkbox:a":"false","text:b":""}), false),
            (json!({"checkbox:a":"true"}), true),
            (json!({"text:b":"0"}), true),
        ] {
            let t = json!({"texeedFormSubmissionV1":{"TurnId":"a","Values":value}});
            let s = submissions(&t).next().unwrap();
            assert_eq!(has_response(s), want);
            let t = json!({"texeedFormSubmissionV1":s,SUBMISSIONS:[]});
            assert!(submissions(&t).next().is_none());
        }
    }
    #[test]
    fn only_an_interactive_table_is_a_form() {
        let body = "| **题意** | 数量 |\n|---|---:|\n| \x60{{text:q}}\x60 | 10 |\n\n| 判断 | 回答 |\n|---|---|\n| **甲** | {{text:q}} |";
        let s = Schema::read(&sample(body), &[]);
        let tables = &s.segments[0].tables;
        assert_eq!(tables.len(), 1);
        assert!(body[tables[0].cells[0][0].clone()].contains("判断"));
        assert_eq!(s.controls().count(), 1);
    }
    #[test]
    fn literal_only_versioned_controls() {
        let body = "题干 {{text:q}} {{radio:r:x:甲}}\n\n\x60{{text:code}}\x60 $x+{{text:math}}$\n\n~~~\n{{file:bad:附件}}\n~~~\n\n{{textarea:a}}\n\n|甲|乙|\n|---|---|\n|{{textarea:b}}|{{checkbox:c:选}}|";
        let s = Schema::read(&sample(body), &[]);
        assert_eq!(
            s.controls().map(|c| (&*c.key, c.block)).collect::<Vec<_>>(),
            [
                ("text:q", false),
                ("radio:r", false),
                ("textarea:a", true),
                ("textarea:b", false),
                ("checkbox:c", false)
            ]
        );
        assert_eq!(s.segments[0].tables.len(), 1);
        assert!(
            Schema::read(&json!({"Answer":body}), &[])
                .controls()
                .next()
                .is_none()
        )
    }
    #[test]
    fn ambiguous_legacy_and_check_only() {
        let mut turn = sample("{{text:q}} {{checkbox:q:是}}");
        turn[DRAFT] = json!({"q":"old"});
        let s = Schema::read(&turn, &[]);
        assert_eq!(s.ambiguous["q"], "old");
        assert_eq!(s.values["text:q"], "");
        let mut check = Schema::read(&sample("{{checkbox:y:是}} {{checkbox:n:否}}"), &[]);
        assert!(!check.complete());
        check.values.insert("checkbox:y".into(), "true".into());
        assert!(check.complete())
    }
    #[test]
    fn typed_values_resolve_conflicts_independently() {
        let mut t = sample("{{text:q}} {{checkbox:q:确认}} {{radio:q:x:选项}}");
        t[DRAFT] = json!({"q":"旧答","text:q":"新答"});
        let mut s = Schema::read(&t, &[]);
        assert_eq!(s.old_value(&s.segments[0].controls[0]), None);
        assert_eq!(s.old_value(&s.segments[0].controls[1]), Some("旧答"));
        s.assigned("checkbox:q");
        assert_eq!(s.old_value(&s.segments[0].controls[1]), None);
        assert_eq!(s.old_value(&s.segments[0].controls[2]), Some("旧答"));
        s.assigned("radio:q");
        assert!(s.snapshot("turn").unwrap().get("AmbiguousLegacy").is_none());
        t[LOCK] = json!({"Values":{"text:q":"新答","checkbox:q":"false"},"AmbiguousLegacy":{"q":"原始值"}});
        let s = Schema::read(&t, &[]);
        assert_eq!(s.old_value(&s.segments[0].controls[0]), Some("原始值"));
        assert_eq!(s.values["text:q"], "新答");
    }
    #[test]
    fn file_and_text_cannot_share_an_untyped_answer() {
        let mut t = sample("{{file:q:文件}} {{text:q}}");
        t[DRAFT] = json!({"q":"旧答","text:q":"新答"});
        let s = Schema::read(&t, &[]);
        assert_eq!(s.ambiguous["q"], "旧答");
        assert_eq!(s.old_value(&s.segments[0].controls[1]), None);
    }
    #[test]
    fn repeated_question_preserves_prior_reply_and_validates_current_options() {
        let mut turn = sample("");
        turn["EndReason"] = json!("input");
        turn["Segments"] = json!([{"Id":"a","Kind":"final","Text":"{{text:q}}"},{"Id":"b","Kind":"final","Text":"{{radio:r:x:推导}} {{radio:r:y:例子}}"}]);
        turn["PendingInputSegmentIds"] = json!(["b"]);
        turn["InputReplies"] = json!([{"SegmentIds":["a"],"Values":{"text:q":"旧答案"}}]);
        let mut form = Schema::read(&turn, &[]);
        assert_eq!(
            form.segments[0].frozen.as_ref().unwrap()["Values"]["text:q"],
            "旧答案"
        );
        assert!(!form.complete());
        form.values.insert("radio:r".into(), "z".into());
        assert!(!form.complete());
        form.values.insert("radio:r".into(), "y".into());
        assert!(form.complete());
        assert_eq!(
            form.snapshot("turn").unwrap()["Values"],
            json!({"radio:r":"y"})
        )
    }
}
