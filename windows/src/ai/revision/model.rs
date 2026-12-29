use super::*;
use crate::ai::json_text::encoded;
fn digest(values: impl Iterator<Item = String>) -> String {
    marks::revision(&format!("[{}]", values.collect::<Vec<_>>().join(",")))
}
fn links_hash(rows: &[Block]) -> String {
    digest(
        rows.iter()
            .flat_map(|r| r.links.iter())
            .map(|l| encoded(&l.id)),
    )
}
pub(super) fn parts(turn: &Value) -> Vec<(String, &str)> {
    let parts = array(&turn["Segments"]);
    if parts.is_empty() {
        return vec![(
            format!("{}-answer", text(&turn["Id"])),
            text(&turn["Answer"]),
        )];
    }
    parts
        .iter()
        .filter(|s| {
            !matches!(text(&s["Kind"]), "activity" | "status")
                && s["Id"] != "request"
                && !text(&s["Id"]).starts_with("request-state-")
        })
        .map(|s| (text(&s["Id"]).to_owned(), text(&s["Text"])))
        .collect()
}
pub(super) fn segment(turn: &Value, id: &str) -> String {
    if id.is_empty() {
        format!("{}-answer", text(&turn["Id"]))
    } else {
        id.into()
    }
}
pub(super) fn can_edit(t: &Value) -> bool {
    t["Incomplete"] != true
        && t["EndReason"] != "input"
        && (t["AnsweredAt"].is_string() || !text(&t["Answer"]).is_empty())
        && !text(&t["Answer"]).starts_with("[本轮未完成]")
}
fn latest(t: &Value) -> Option<&Value> {
    array(&t["RevisionHistory"]).last()
}
pub(super) fn base(turn: &Value) -> Result<Draft> {
    ensure!(can_edit(turn), "请待这一轮完成后再整理。");
    let segments = parts(turn);
    ensure!(!segments.is_empty(), "没有可整理的正文。");
    let mut rows = if let Some(rev) = latest(turn) {
        serde_json::from_value::<Vec<Block>>(rev["Rows"].clone())
            .context("无法读取修订行，已保留原稿。")?
    } else {
        segments
            .iter()
            .flat_map(|(id, src)| parse(id, src))
            .collect()
    };
    if rows.is_empty() {
        rows = parse(&segments[0].0, "")
    }
    let version = if let Some(rev) = latest(turn) {
        text(&rev["Id"]).to_string()
    } else {
        digest(
            segments
                .iter()
                .map(|(id, src)| format!("[{},{}]", encoded(id), encoded(src))),
        )
    };
    ensure!(!version.is_empty(), "修订版本缺失。");
    Ok(Draft {
        turn_id: text(&turn["Id"]).into(),
        version,
        rows,
        extra: Default::default(),
    })
}
struct Reference<'a> {
    id: String,
    label: String,
    anchor: &'a Value,
    before: &'a Value,
    after: &'a Value,
}
pub(super) fn begin(book: &Book, i: usize, n: usize) -> Result<Draft> {
    let turns = book.turns(i);
    let turn = turns.get(n).context("找不到该轮。")?;
    let mut d = base(turn)?;
    let mut refs = vec![];
    for c in book.rows() {
        let h = &c["Header"];
        if h["ParentConversationId"] == book.id(i) && h["BranchAnchor"]["TurnId"] == turn["Id"] {
            refs.push(Reference {
                id: text(&h["Id"]).into(),
                label: text(&h["Title"]).into(),
                anchor: &h["BranchAnchor"],
                before: &h["BranchContextBefore"],
                after: &h["BranchContextAfter"],
            })
        }
    }
    for (k, t) in turns.iter().enumerate().skip(n + 1) {
        for (a, e) in array(&t["SentAnnotations"]).iter().enumerate() {
            let meta = &e[branch::META];
            if e["AnswerAnchor"]["TurnId"] == turn["Id"]
                && (meta.is_null() || meta["SourceConversationId"] == book.id(i))
            {
                refs.push(Reference {
                    id: format!("turn:{}:{a}", text(&t["Id"])),
                    label: format!("[{}]", k + 1),
                    anchor: &e["AnswerAnchor"],
                    before: &meta["ContextBefore"],
                    after: &meta["ContextAfter"],
                })
            }
        }
    }
    for m in array(&book.header(i)["Bookmarks"]) {
        if m["Anchor"]["TurnId"] == turn["Id"]
            && !text(&m["Anchor"]["SegmentId"]).starts_with("@question:")
        {
            refs.push(Reference {
                id: format!("bookmark:{}", text(&m["Id"])),
                label: text(&m["Label"]).into(),
                anchor: &m["Anchor"],
                before: &m["ContextBefore"],
                after: &m["ContextAfter"],
            })
        }
    }
    let mut seen = HashSet::new();
    for row in &mut d.rows {
        row.links.retain_mut(|l| {
            let Some(reference) = refs.iter().find(|a| a.id == l.id) else {
                return false;
            };
            l.label.clone_from(&reference.label);
            seen.insert(l.id.clone())
        })
    }
    for r in refs {
        if !seen.insert(r.id.clone()) {
            continue;
        }
        let id = segment(turn, text(&r.anchor["SegmentId"]));
        let (src, positions) = assemble(&d.rows, &id);
        let mark = json!({"Anchor":r.anchor,"ContextBefore":r.before,"ContextAfter":r.after});
        let Some(at) = marks::resolve(&src, &mark) else {
            continue;
        };
        let raw = r.anchor["gpuiSource"]
            .as_str()
            .unwrap_or_else(|| text(&r.anchor["Quote"]));
        let pos = if r.id.starts_with("bookmark:") {
            at
        } else {
            at + raw.len()
        };
        let Some((index, range)) = positions.iter().find(|(_, p)| p.end >= pos) else {
            continue;
        };
        let block = &mut d.rows[*index];
        let len = pos
            .saturating_sub(range.start + block.prefix())
            .min(block.text.len());
        let offset = block.text[..block.text.floor_char_boundary(len)]
            .encode_utf16()
            .count();
        block.links.push(Link::new(r.id, offset, r.label));
        block.links.sort_by_key(|l| l.offset)
    }
    d.version.push('/');
    d.version.push_str(&links_hash(&d.rows));
    Ok(d)
}
pub(in crate::ai) fn link_at(turn: &Value, id: &str) -> Option<(String, usize)> {
    link_position(turn, id).map(|(seg, at, _)| (seg, at))
}
pub(in crate::ai) fn link_position(
    turn: &Value,
    id: &str,
) -> Option<(String, usize, (usize, usize))> {
    let rev = latest(turn)?;
    let rows = rev["Rows"].as_array()?;
    let owner = rows
        .iter()
        .find(|r| array(&r["Links"]).iter().any(|l| l["Id"] == id))?;
    let seg = text(&owner["SegmentId"]);
    let blocks = serde_json::from_value::<Vec<Block>>(rev["Rows"].clone()).ok()?;
    let (src, positions) = assemble(&blocks, seg);
    for (index, range) in positions {
        let row = &blocks[index];
        if let Some((order, l)) = row.links.iter().enumerate().find(|(_, l)| l.id == id) {
            let at = range.start + row.prefix() + marks::utf8(&row.text, l.offset)?;
            return src
                .is_char_boundary(at)
                .then(|| (seg.to_owned(), at, (index, order)));
        }
    }
    None
}
pub(super) fn restore(start: &Draft, raw: &Value) -> Result<Draft> {
    if raw.is_null() {
        return Ok(start.clone());
    }
    let mut draft: Draft =
        serde_json::from_value(raw.clone()).context("整理草稿格式异常，已保留。")?;
    // An annotation can create a new backlink while its source has a pending
    // manual draft. Rebase only unambiguous insertions on the same version.
    if draft.turn_id == start.turn_id && draft.version != start.version {
        merge_links(start, &mut draft)?;
    }
    ensure!(
        draft.turn_id == start.turn_id && draft.version == start.version,
        "正文或引用已有变化，手动草稿已保留。"
    );
    ensure!(
        !draft.rows.is_empty() && draft.rows.iter().all(|r| r.level <= 6),
        "整理稿段落格式异常。"
    );
    Ok(draft)
}
fn merge_links(start: &Draft, draft: &mut Draft) -> Result<()> {
    const CONFLICT: &str = "正文或引用已有变化，手动草稿已保留。";
    let (version, hash) = draft.version.split_once('/').context(CONFLICT)?;
    ensure!(
        start
            .version
            .split_once('/')
            .is_some_and(|p| p.0 == version)
            && links_hash(&draft.rows) == hash,
        CONFLICT
    );
    let previous = link_ids(draft)
        .into_iter()
        .map(str::to_owned)
        .collect::<HashSet<_>>();
    let rank = link_ids(start)
        .into_iter()
        .enumerate()
        .map(|(k, id)| (id, k))
        .collect::<HashMap<_, _>>();
    ensure!(
        previous.iter().all(|id| rank.contains_key(id.as_str())),
        CONFLICT
    );
    for row in &start.rows {
        for l in row.links.iter().filter(|l| !previous.contains(&l.id)) {
            let dest = draft
                .rows
                .iter_mut()
                .find(|r| r.id == row.id && r.segment_id == row.segment_id)
                .context(CONFLICT)?;
            let old = marks::utf8(&row.text, l.offset).context(CONFLICT)?;
            let (at, deleted, added) = text::delta(&row.text, &dest.text);
            let mapped = if old <= at {
                old
            } else if old >= at + deleted {
                old - deleted + added
            } else {
                anyhow::bail!(CONFLICT)
            };
            let mut moved = l.clone();
            moved.offset = dest
                .text
                .get(..mapped)
                .context(CONFLICT)?
                .encode_utf16()
                .count();
            dest.links.push(moved);
            dest.links.sort_by_key(|l| (l.offset, rank[l.id.as_str()]))
        }
    }
    ensure!(link_ids(start) == link_ids(draft), CONFLICT);
    draft.version.clone_from(&start.version);
    Ok(())
}
fn protected(s: &str, ai: bool) -> Vec<String> {
    fn walk(node: &::markdown::mdast::Node, s: &str, out: &mut Vec<String>) {
        use ::markdown::mdast::Node;
        if matches!(
            node,
            Node::InlineCode(_) | Node::Code(_) | Node::Image(_) | Node::ImageReference(_)
        ) {
            if let Some(p) = node.position() {
                out.push(s[p.start.offset..p.end.offset].into())
            }
        } else {
            for child in node.children().into_iter().flatten() {
                walk(child, s, out)
            }
        }
    }
    let mut keep = form::TOKEN
        .find_iter(s)
        .map(|m| m.as_str().to_string())
        .collect::<Vec<_>>();
    if !ai {
        keep.extend(
            math::notation::scan(std::iter::once(s))
                .into_iter()
                .filter(|m| m.reference.is_some() || m.formula.as_ref().is_some_and(|f| f.display))
                .map(|m| m.original),
        );
    }
    if let Ok(node) = ::markdown::to_mdast(s, &::markdown::ParseOptions::gfm()) {
        walk(&node, s, &mut keep)
    }
    keep
}
fn link_ids(d: &Draft) -> Vec<&str> {
    d.rows
        .iter()
        .flat_map(|b| b.links.iter())
        .map(|l| l.id.as_str())
        .collect()
}
pub(super) fn validate(base: &Draft, next: &Draft, ai: bool) -> Result<Vec<math::Formula>> {
    ensure!(
        next.turn_id == base.turn_id && next.version == base.version,
        "该轮的正文或引用已更新，已保留草稿。"
    );
    ensure!(
        !next.rows.is_empty() && link_ids(base) == link_ids(next),
        "会话引用须保留原有顺序和唯一归属。"
    );
    let mut ids = HashSet::new();
    let mut segments: Vec<&String> = vec![];
    let mut total = 0;
    for row in &next.rows {
        ensure!(
            row.level <= 6 && !row.id.is_empty() && ids.insert(&row.id),
            "段落编号或级别无效。"
        );
        ensure!(
            row.links
                .iter()
                .all(|l| marks::utf8(&row.text, l.offset).is_some())
                && row.links.windows(2).all(|p| p[0].offset <= p[1].offset),
            "引用位置无效。"
        );
        if segments.last().copied() != Some(&row.segment_id) {
            segments.push(&row.segment_id)
        }
        total += row.text.encode_utf16().count();
    }
    ensure!(total <= 200_000, "整理稿超过 20 万字符。");
    let mut old_segments = base.rows.iter().map(|r| &r.segment_id).collect::<Vec<_>>();
    old_segments.dedup();
    ensure!(segments == old_segments, "不能跨回答片段移动段落。");
    for row in base.rows.iter().filter(|r| r.locked) {
        let editable = ai && edits::editable(row);
        if !editable {
            ensure!(
                next.rows.iter().any(|r| r.id == row.id
                    && r.text == row.text
                    && r.level == row.level
                    && r.locked),
                "请保留行间公式、表格与代码块。"
            )
        }
    }
    let mut check = vec![];
    for segment in segments {
        let (a, _) = assemble(&base.rows, segment);
        let (b, _) = assemble(&next.rows, segment);
        if a == b {
            continue;
        }
        ensure!(
            protected(&a, ai) == protected(&b, ai),
            "请保留公式引用、练习控件、图片与代码。"
        );
        let prior = math::notation::scan(std::iter::once(&a));
        for token in math::notation::scan(std::iter::once(&b)) {
            if !prior.iter().any(|old| old.original == token.original)
                && let Some(f) = token.formula
                && !check.contains(&f)
            {
                check.push(f)
            }
        }
    }
    Ok(check)
}

pub(super) fn propose(
    original: &Value,
    start: &Draft,
    d: &Draft,
    author: &str,
    operation: Option<&str>,
) -> Result<Value> {
    ensure!(
        matches!(author, "ai" | "user") && can_edit(original),
        "此轮不能保存。"
    );
    let mut updated = original.clone();
    updated["UserRevisionDraft"] = Value::Null;
    if start.rows == d.rows {
        return Ok(updated);
    }
    let mut history = array(&original["RevisionHistory"]).to_vec();
    let old = parts(original);
    let sources = old.iter().cloned().collect::<BTreeMap<_, _>>();
    if history.is_empty() {
        let time = original["AnsweredAt"]
            .as_str()
            .or(original["CreatedAt"].as_str())
            .unwrap_or_else(|| text(&original["SentAt"]));
        history.push(
            json!({"Id":"original","Author":"ai","At":time,"Rows":start.rows,"Sources":sources}),
        );
    }
    let mut current = BTreeMap::new();
    let mut folded = original["CollapsedSections"].clone();
    let mut moved = vec![];
    let mut answer = vec![];
    for (id, prior) in &old {
        let (before, ranges) = assemble(&start.rows, id);
        let (after, positions) = assemble(&d.rows, id);
        let source = if before == after {
            prior.to_string()
        } else {
            after
        };
        if !source.is_empty() {
            answer.push(source.clone())
        }
        if let Some(keys) = folded.as_object_mut() {
            for (index, r) in ranges {
                let row = &start.rows[index];
                if row.level == 0 {
                    continue;
                }
                let key = format!("{id}:{}", before[..r.start].encode_utf16().count());
                if let Some(value) = keys.remove(&key)
                    && let Some((_, at)) = positions
                        .iter()
                        .find(|(ix, _)| d.rows[*ix].id == row.id && d.rows[*ix].level > 0)
                {
                    moved.push((
                        format!("{id}:{}", source[..at.start].encode_utf16().count()),
                        value,
                    ))
                }
            }
        }
        current.insert(id.clone(), source);
    }
    for (key, value) in moved {
        folded[&key] = value
    }
    updated["CollapsedSections"] = folded;
    let mut v = json!({"Id":uid(),"Author":author,"At":now(),"Rows":d.rows,"Sources":current});
    if let Some(op) = operation {
        v["OperationId"] = json!(op)
    }
    history.push(v);
    updated["RevisionHistory"] = Value::Array(history);
    if array(&updated["Segments"]).is_empty() {
        updated["Segments"] = json!([{"Kind":"final","Id":old[0].0,"Text":old[0].1,"CreatedAt":original["CreatedAt"]}])
    }
    for s in updated["Segments"]
        .as_array_mut()
        .context("无法读取回答分段。")?
    {
        if let Some(src) = current.get(text(&s["Id"])) {
            s["Text"] = json!(src)
        }
    }
    updated["Answer"] = json!(answer.join("\n\n"));
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn turn() -> Value {
        json!({"Id":"t1","Answer":"\n# 原题\n\n一🍎二三\n\n## 说明\n\n同一句\n\n同一句\n","AnsweredAt":"2026-12-28T00:00:00Z","Future":{"version":2}})
    }
    #[::core::prelude::v1::test]
    fn join_preserves_destination_heading_and_link_affinity() {
        let mut d = base(&turn()).unwrap();
        let title = d.rows[2].id.clone();
        let at = d.rows[1].text.len();
        d.rows[1]
            .links
            .push(Link::new("first".into(), 5, "a".into()));
        d.rows[2]
            .links
            .push(Link::new("second".into(), 0, "b".into()));
        assert_eq!(d.join(1, false), Some((1, at, Some(1))));
        let row = &d.rows[1];
        assert_eq!(row.id, title);
        assert_eq!(row.level, 2);
        assert_eq!(row.text, "一🍎二三说明");
        assert_eq!(
            row.links
                .iter()
                .map(|l| (l.id.as_str(), l.offset))
                .collect::<Vec<_>>(),
            [("first", 5), ("second", 5)]
        );
        assert_eq!(d.split(1, at..at, 1), Some((2, 0)));
        assert_eq!(d.rows[1].links[0].id, "first");
        assert_eq!(d.rows[2].links[0].id, "second");
        assert_eq!(d.rows[2].links[0].offset, 0);
    }
    #[::core::prelude::v1::test]
    fn first_link_only_paragraph_can_join_forward_without_losing_the_reference() {
        let mut d = base(&turn()).unwrap();
        d.rows[0].links.push(Link::new("x".into(), 1, "x".into()));
        assert_eq!(d.remove(0, true), Some((0, 0)));
        assert_eq!(d.rows[0].text, "");
        assert_eq!(d.rows[0].links[0].offset, 0);
        assert_eq!(d.join(0, true), None);
        assert_eq!(d.join(0, false), Some((0, 0, Some(1))));
        assert_eq!(d.rows[0].text, "一🍎二三");
        assert_eq!(d.rows[0].links[0].id, "x");
        assert_eq!(d.rows[0].links[0].offset, 0);
        let last = d.rows.len() - 1;
        d.rows[last].text.clear();
        assert_eq!(d.join(last, false), None);
        assert_eq!(d.join(last, true), Some((last - 1, "同一句".len(), None)));
    }
    #[::core::prelude::v1::test]
    fn round_trip_preserves_noncanonical_blocks() {
        for raw in [
            "\r\n# 题目 ###\r\n\r\n内容\r\n\r\n| 甲 | 乙 |\r\n| --- | --- |\r\n| 1 | 2 |\r\n",
            "副标题\n===\n\n$$\na+b\n$$\n\n末尾",
            "- 甲\n- 乙\n\n    code\n\n",
        ] {
            let rows = parse("t", raw);
            assert_eq!(assemble(&rows, "t").0, raw);
        }
    }
    #[::core::prelude::v1::test]
    fn utf16_links_survive_split_join_remove_and_commit() {
        let t = turn();
        let mut start = base(&t).unwrap();
        let r = &mut start.rows[1];
        r.links = vec![
            Link::new("a".into(), 1, "a".into()),
            Link::new("b".into(), 4, "b".into()),
        ];
        let mut d = start.clone();
        let cursor = "一🍎".len();
        assert_eq!(d.split(1, cursor..cursor, 1), Some((2, 0)));
        assert_eq!(d.rows[1].links.len(), 1);
        assert_eq!(d.rows[2].links[0].offset, 1);
        assert_eq!(d.join(2, true), Some((1, cursor, Some(1))));
        assert_eq!(d.rows[1].links, start.rows[1].links);
        d.rows[1].replace("一🍎三".into());
        assert_eq!(d.rows[1].links[1].offset, 3);
        d.remove(1, true);
        assert_eq!(d.rows[0].links[1].offset, 2);
        validate(&start, &d, false).unwrap();
        let updated = propose(&t, &start, &d, "user", None).unwrap();
        assert_eq!(
            updated["RevisionHistory"][0]["Sources"]["t1-answer"],
            t["Answer"]
        );
        assert_eq!(updated["RevisionHistory"][1]["Author"], "user");
        assert_eq!(updated["Future"], t["Future"]);
        assert_eq!(link_at(&updated, "b").unwrap().1, "\n# 原题".len());
        let fresh = base(&updated).unwrap();
        assert_eq!(fresh.rows, d.rows);
        assert_eq!(
            propose(&updated, &fresh, &fresh, "user", None).unwrap()["RevisionHistory"],
            updated["RevisionHistory"]
        );
    }
    #[::core::prelude::v1::test]
    fn rebase_new_annotation_before_saving_manual_draft() {
        let mut base = base(&turn()).unwrap();
        let mut d = base.clone();
        d.version.push('/');
        d.version.push_str(&links_hash(&d.rows));
        d.rows[1].text = "前文一🍎二三".into();
        base.rows[1]
            .links
            .push(Link::new("turn:t:1".into(), 4, "批注".into()));
        base.version.push('/');
        base.version.push_str(&links_hash(&base.rows));
        let result = restore(&base, &json!(d)).unwrap();
        assert_eq!(result.rows[1].links[0].offset, 6);
        d.rows[1].text = "完全重写".into();
        assert!(restore(&base, &json!(d)).is_err())
    }
    #[::core::prelude::v1::test]
    fn form_math_and_citations_are_invariants() {
        let mut t = turn();
        t["Answer"] = json!(
            "公式 $x$，见 \\eqref{标识}。{{text:a}}\n\n| 甲 | 乙 |\n| --- | --- |\n| 1 | 2 |"
        );
        let start = base(&t).unwrap();
        let mut d = start.clone();
        d.rows[0].text = d.rows[0].text.replace("$x$", "$x^2$");
        assert_eq!(validate(&start, &d, false).unwrap().len(), 1);
        d.rows[1].text = d.rows[1].text.replace("乙", "丙");
        assert!(validate(&start, &d, false).is_err());
        assert!(validate(&start, &d, true).is_ok());
        d.rows[0].text = d.rows[0].text.replace("text:a", "text:b");
        assert!(validate(&start, &d, true).is_err());
    }
}
