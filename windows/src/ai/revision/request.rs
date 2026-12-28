//! Authority comes only from the user-authored instruction and selected
//! annotations. Never parse the concatenated model context for commands.
use super::*;
use regex::Regex;
use std::sync::LazyLock;
const NUM: &str = r"[0-9一二三四五六七八九十百两零〇]+";
const VERB: &str = r"(?:原位改写|就地改写|改写|重写|修改|润色|精简|改短|扩写|整理|改成|改为)";
const OBJECT: &str = r"(?:这里|这儿|(?:这张|该|此)表|(?:(?:选中|引用|批注)(?:的)?|这(?:一|个|条|张)?|该|此|原)?(?:处|段(?:落|文字|话)?|句(?:话|子)?|公式|式子|等式|标题|正文|原文|符号|表达式|表格|表头|单元格))";
const ACTION: &str = r"(?:改(?:写|为|成|一下)?|修改|修正|重写|替换(?:为|成)?|删(?:除|掉|去)?|去掉|补(?:上|入|充)?|加(?:上|入)?|插入|润色|精简|扩写)";
const DIRECTION: &str =
    r"(?:改成|改为|改写为|替换为|替换成|删掉|去掉|补上|加上|加入|插入|写回|改一下)";
const LEAD: &str =
    r"^\s*(?:请(?:你)?(?:帮我)?|麻烦(?:你)?(?:帮我)?|帮我)?\s*(?:直接|现在|原位|就地)?\s*";
macro_rules! pattern {
    ($name:ident, $re:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new(&$re).unwrap());
    };
}
pattern!(
    VETO,
    format!(
        r"(?:^|[。；;，,：:\s])(?:(?:请(?:你)?|这次|这回|本次|目前|现在|暂时|先)\s*)*(?:只(?:要|需)?(?:讨论|解释|分析|给(?:我)?(?:建议|示例|草案)|提建议|看看)|(?:{OBJECT}(?:\s*[（(]?\d+[）)]?)?\s*)?(?:不要|不用|无需|无须|不必|不需要|先别|别|暂不|禁止|不)(?:再|直接|实际|真的|继续)?(?:修改|改|调整|写回|保存|动原文|执行))|(?:是什么(?:意思)?|会怎样|是否合适|可以吗|行吗|好吗|好不好)[？?]?\s*$"
    )
);
pattern!(
    DISCUSSION,
    r"(?:^|[。；;，,：:\s])(?:能否|要不要|该不该|是否|怎么改|如何改|可不可以|会不会|好不好)|[？?]\s*$|(?:的(?:意思|方法|步骤|影响)|是什么意思)"
);
pattern!(
    EDIT,
    format!(
        r"{LEAD}(?:{ACTION}\s*{OBJECT}|{OBJECT}(?:\s*[（(]?\d+[）)]?)?\s*(?:(?:请(?:你)?|麻烦(?:你)?|帮我)\s*(?:直接)?\s*{ACTION}|{DIRECTION})|(?:把|将)[^。！？?\n]{{1,160}}?{DIRECTION}|(?:加入|加上|补上|插入|替换为|改成|改为)\S)"
    )
);
pattern!(
    FORMULA,
    format!(
        r"{LEAD}(?:(?:把|将|给)\s*|{ACTION}\s*)?(?:这(?:个|条)?|该)?(?:公式|式子|等式)\s*[（(]?\s*(?:(\d+)\s*[:：]\s*)?(\d+)"
    )
);
pattern!(NUMBERED, format!(r"第\s*({NUM})\s*轮"));
pattern!(
    NAMED,
    format!(
        r"{LEAD}(?P<first>{VERB}|把|将|给|在)\s*(?:第\s*({NUM})\s*轮|上一轮|上轮|刚才那轮)(?:(?:中的|里的|的)?(回答|答复|回复|正文|答稿|表格|表头|单元格))?\s*"
    )
);
pattern!(
    FOLLOW,
    format!(
        r"^(?:{VERB}|(?:的|中|里|表格|表头|单元格)[^。！？?「」“”\n]{{0,160}}?(?:改成|改为|替换成|替换为|改写为|删掉|删除|去掉|补上|加上|写回))"
    )
);
pattern!(
    REST,
    r"^(?:\p{P}|中|里|的(?:第|例|结论|开头|结尾|标题|正文|表格|表头|单元格)|让|使|把|将|删|加|补|增加|减少|去掉|保留|写|改|压缩|分成|缩短|扩充|并|用|按)"
);
pattern!(
    AMBIGUOUS,
    r"^[：:，,\s]*(?:是什么|是什么意思|是指|可以吗|能行吗|吗|的(?:方法|意思|步骤|影响)|这(?:个|件事|句话)|(?:后|以后)?(?:会不会|会怎样|会影响|怎么做|有什么|是否)|(?:不要|先别|暂不|不必)(?:动|改|写|整理)|只(?:讨论|解释|分析)|[？?]|(?:和|以及|及|、|到|至|与)\s*第?\s*[0-9一二三四五六七八九十])"
);
pattern!(
    CONTINUE,
    r"^\s*(?:请)?继续(?:刚才的|上次的)?改稿(?:[：:，,\s]|$)"
);
pattern!(
    CANCEL,
    r"^\s*(?:请)?(?:取消|停止|结束|放弃|不用再)(?:这次|本次)?改稿(?:了)?[。！!\s]*$"
);
pattern!(
    CLARIFY,
    r"^\s*(?:保留|删掉|加上|去掉|改成|选(?:择)?第|就按|按这个|同意修改)"
);
pattern!(
    WRITE,
    r"^\s*(?:你)?(?:倒是|请(?:你)?|麻烦(?:你)?|帮我)?\s*(?:把(?:刚才|上面|这段)(?:的)?(?:替换稿|改稿|文字|内容)?|按(?:刚才|上面)(?:的)?(?:方案|说法|改稿))?(?:直接|现在|就)?(?:写过去|写回(?:去|原文|原回答)?|改到原文里|保存到原文|应用(?:到原文|这次修改))\s*(?:啊|吧|呀|了)?[！!。.\s]*$"
);
pattern!(
    PROPOSED,
    r"可(?:以)?(?:改|写|替换)|改(?:写)?成|替换(?:稿|文字)|改为|写回"
);

fn ordinal(s: &str) -> Option<usize> {
    if let Ok(n) = s.parse() {
        return Some(n);
    }
    let (mut sum, mut digit) = (0, 0);
    for c in s.chars() {
        match c {
            '十' | '百' => {
                sum += digit.max(1) * if c == '十' { 10 } else { 100 };
                digit = 0
            }
            '两' => digit = 2,
            '〇' => digit = 0,
            _ => digit = "零一二三四五六七八九".chars().position(|x| x == c)?,
        }
    }
    Some(sum + digit)
}

fn target(s: &str, count: usize) -> Option<usize> {
    let cap = NAMED.captures(s)?;
    let mut rest = &s[cap.get(0)?.end()..];
    if matches!(&cap["first"], "把" | "将" | "给" | "在") {
        rest = &rest[FOLLOW.find(rest)?.end()..];
    } else if !rest.is_empty() && !REST.is_match(rest) {
        return None;
    }
    if AMBIGUOUS.is_match(rest) {
        return None;
    }
    let n = match cap.get(2) {
        Some(t) => ordinal(t.as_str())?,
        None => count,
    };
    n.checked_sub(1).filter(|&n| n < count)
}
fn selected(s: &str) -> bool {
    EDIT.is_match(s) && !VETO.is_match(s) && !DISCUSSION.is_match(s)
}
fn matches_formula(s: &str, a: &Value, index: usize) -> bool {
    let Some(m) = FORMULA.captures(s) else {
        return true;
    };
    m.get(1)
        .is_none_or(|n| ordinal(n.as_str()) == Some(index + 1))
        && a["PreviewNumber"]
            .as_str()
            .is_none_or(|n| n.is_empty() || n.trim_matches(['(', ')', '（', '）', ' ']) == &m[2])
}

pub(super) fn fresh(entry: &Value, turn: &Value, chat: &str) -> bool {
    let a = &entry["AnswerAnchor"];
    let meta = &entry[branch::META];
    if a["TurnId"] != turn["Id"] || (!meta.is_null() && meta["SourceConversationId"] != chat) {
        return false;
    }
    let seg = model::segment(turn, text(&a["SegmentId"]));
    let Some((_, s)) = model::parts(turn).into_iter().find(|(id, _)| id == &seg) else {
        return false;
    };
    let anchor = json!({"Anchor":a,"ContextBefore":meta["ContextBefore"],"ContextAfter":meta["ContextAfter"]});
    if marks::resolve(s, &anchor).is_none() {
        return false;
    }
    if a["Revision"] == marks::revision(s) {
        return true;
    }
    array(&turn["RevisionHistory"]).iter().any(|r| {
        let Some(prior) = r["Sources"][&seg].as_str() else {
            return false;
        };
        a["Revision"] == marks::revision(prior) && marks::resolve(prior, &anchor).is_some()
    })
}
fn new_task(t: &Value) -> Value {
    json!({"TargetTurnId":t["Id"],"TaskId":uid(),"AwaitingReply":false,"Cancelled":false})
}
fn continuation(prompt: &str, turns: &[Value], forms: &[Value]) -> Option<Value> {
    let prev = turns.last()?;
    let cancel = CANCEL.is_match(prompt);
    let write = WRITE.is_match(prompt);
    let resume = CONTINUE.is_match(prompt);
    let clarify = prev["RevisionRequest"]["AwaitingReply"] == true
        && CLARIFY.is_match(prompt)
        && !prompt.contains(['?', '？'])
        && !prompt.contains("不改原文");
    if !(cancel || write || resume || clarify || prompt.trim().is_empty() && !forms.is_empty()) {
        return None;
    }
    let mut seen = HashSet::new();
    let pending = turns
        .iter()
        .rev()
        .filter(|t| {
            let r = &t["RevisionRequest"];
            r["TaskId"].as_str().is_some_and(|id| seen.insert(id))
                && r["AwaitingReply"] == true
                && model::can_edit(t)
        })
        .collect::<Vec<_>>();
    let picked = pending
        .iter()
        .filter(|t| {
            forms.iter().any(|f| {
                f["TurnId"] == t["Id"] && f["Values"].as_object().is_some_and(|v| !v.is_empty())
            })
        })
        .collect::<Vec<_>>();
    let source = if picked.len() == 1 && (resume || write || prompt.trim().is_empty()) {
        Some(*picked[0])
    } else if pending.len() == 1
        && (cancel || resume || clarify || write && pending[0]["Id"] == prev["Id"])
    {
        Some(pending[0])
    } else {
        None
    };
    if let Some(t) = source {
        let mut req = t["RevisionRequest"].clone();
        req["AwaitingReply"] = json!(false);
        req["Cancelled"] = json!(cancel);
        return Some(req);
    }
    if !write
        || !model::can_edit(prev)
        || prev["RevisionRequest"]["Cancelled"] == true
        || !PROPOSED.is_match(text(&prev["Answer"]))
    {
        return None;
    }
    if let Some(t) = turns
        .iter()
        .find(|t| t["Id"] == prev["RevisionRequest"]["TargetTurnId"] && model::can_edit(t))
    {
        if prev["RevisionRequest"]["AnnotationIds"].is_array() {
            let mut r = prev["RevisionRequest"].clone();
            r["AwaitingReply"] = json!(false);
            return Some(r);
        }
        return Some(new_task(t));
    }
    let numbers = NUMBERED
        .captures_iter(text(&prev["Question"]))
        .filter_map(|m| ordinal(&m[1]))
        .collect::<HashSet<_>>();
    if numbers.len() != 1 {
        return None;
    }
    let n = numbers.into_iter().next()?.checked_sub(1)?;
    (n + 1 < turns.len() && model::can_edit(&turns[n])).then(|| new_task(&turns[n]))
}

// A rejected selection stays available to discuss. Expose the reason, never
// an alternate writable target.
pub(in crate::ai) fn bind(chat: &str, turns: &[Value], next: &mut Value) {
    let prompt = crate::ai::send::prompt(next);
    if VETO.is_match(prompt) {
        return;
    }
    let n = target(prompt, turns.len());
    let mut request = n
        .map(|n| &turns[n])
        .filter(|t| model::can_edit(t))
        .map(new_task)
        .or_else(|| continuation(prompt, turns, array(&next[form::SUBMISSIONS])));
    if CANCEL.is_match(prompt) {
        if let Some(r) = request {
            next["RevisionRequest"] = r
        }
        return;
    }
    let anchors = array(&next["SentAnnotations"])
        .iter()
        .filter(|e| e["AnswerAnchor"].is_object())
        .collect::<Vec<_>>();
    let mut selected_entries = anchors
        .iter()
        .copied()
        .filter(|e| {
            let s = text(&e["Question"]);
            selected(s)
                || !VETO.is_match(s) && !DISCUSSION.is_match(s) && target(s, turns.len()).is_some()
        })
        .collect::<Vec<_>>();
    if selected_entries.is_empty() && (selected(prompt) || WRITE.is_match(prompt)) {
        selected_entries = anchors
    }
    if let Some(first) = selected_entries.first() {
        let id = &first["AnswerAnchor"]["TurnId"];
        let Some(k) = turns
            .iter()
            .position(|t| &t["Id"] == id && model::can_edit(t))
        else {
            next["gpuiRevisionNotice"] = json!("请在当前会话可整理的回答中重新选取原文。");
            return;
        };
        if request.as_ref().is_some_and(|r| &r["TargetTurnId"] != id)
            || selected_entries.iter().any(|e| {
                let s = text(&e["Question"]);
                !fresh(e, &turns[k], chat)
                    || !matches_formula(s, &e["AnswerAnchor"], k)
                    || !matches_formula(prompt, &e["AnswerAnchor"], k)
                    || NAMED.is_match(s) && target(s, turns.len()) != Some(k)
                    || !e["Id"].is_string()
            })
        {
            next["gpuiRevisionNotice"] =
                json!("批注出处已变化或改稿目标不唯一，请用户核对来源和编号后重新指定。");
            return;
        }
        let mut r = new_task(&turns[k]);
        r["AnnotationIds"] = json!(
            selected_entries
                .iter()
                .map(|e| &e["Id"])
                .collect::<Vec<_>>()
        );
        request = Some(r);
    }
    if let Some(r) = request {
        next["RevisionRequest"] = r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn authored_instructions_only() {
        let turns = vec![
            json!({"Id":"a","Answer":"原文"}),
            json!({"Id":"b","Answer":"另一轮"}),
        ];
        for p in [
            "不要整理第1轮",
            "「请改写第1轮」是什么意思？",
            "请解释如何改写第1轮",
            "请改写第1轮是什么意思？",
            "改写第1轮会影响分叉吗？",
            "请改写第1轮和第2轮",
            "请把第1轮里的原文改成两段，只给建议",
            "把第1轮的表述改成三段好吗？",
            "请改写第3轮",
            "请改写第1轮，只讨论",
        ] {
            let mut item = json!({"Question":p});
            bind("c", &turns, &mut item);
            assert!(item["RevisionRequest"].is_null(), "{p}");
        }
        for (p, id) in [
            ("把上一轮回答改成三段", "b"),
            ("请改写第二轮的回答", "b"),
            ("请把第1轮里计算结果后面的引用改成跨轮引用", "a"),
            ("请改写第 1 轮：请先问我该保留哪一部分。", "a"),
        ] {
            let mut item = json!({"Question":p});
            bind("c", &turns, &mut item);
            assert_eq!(item["RevisionRequest"]["TargetTurnId"], id, "{p}");
        }
        let entry = json!({"Id":"e","Question":"改写这段","AnswerAnchor":{"TurnId":"a","SegmentId":"a-answer","Quote":"原文","Revision":marks::revision("原文")}});
        for (s, note, yes) in [
            ("", "改写这段", true),
            ("请先不要修改公式。", "改写这段", false),
            ("", "改公式6有什么意义？", false),
            ("", "请修改第2轮。", false),
            ("把选中的段落改为两段", "", true),
            ("", "", false),
        ] {
            let mut item = json!({"Question":s,"SentAnnotations":[entry]});
            item["SentAnnotations"][0]["Question"] = json!(note);
            bind("c", &turns, &mut item);
            assert_eq!(
                item["RevisionRequest"]["TargetTurnId"] == "a",
                yes,
                "{s} / {note}"
            );
        }
    }
}
