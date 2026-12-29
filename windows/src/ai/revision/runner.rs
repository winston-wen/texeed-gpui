//! Requests are frozen on the instruction turn. Recheck the live token,
//! permissions and version after every wait before persisting a change.
use super::*;
use serde::Deserialize;
use std::sync::LazyLock;
const REMINDER: &str = include_str!("../../../../prompts/tasks/RevisionReminder.md");
static TOOLS: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).unwrap());
pub(in crate::ai) fn extend(payload: &mut Value) {
    payload["instructions"] = json!(format!(
        "{}\n{}\n{}",
        text(&payload["instructions"]),
        include_str!("../../../../prompts/tasks/Revision.md"),
        include_str!("../../../../prompts/tasks/RevisionImpact.md")
    ));
    payload["tools"]
        .as_array_mut()
        .unwrap()
        .extend(TOOLS.iter().cloned())
}
pub(in crate::ai) fn is_tool(name: &str) -> bool {
    TOOLS.iter().any(|t| t["name"] == name)
}
pub(in crate::ai) fn permission(b: &Book, i: usize) -> u64 {
    let p = &b.header(i)["Permission"];
    if p.is_null() {
        0
    } else {
        p.as_u64().unwrap_or(2)
    }
}
#[derive(Deserialize)]
struct Page {
    start_row: usize,
    max_rows: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposal {
    target: String,
    version: String,
    changes: Vec<edits::Change>,
}
#[derive(Default)]
struct Review {
    version: String,
    read: HashSet<String>,
}
pub(in crate::ai) struct Runner {
    chat: usize,
    session: String,
    n: usize,
    task: String,
    target: String,
    approval: bool,
    denied: bool,
    committed: bool,
    reminded: bool,
    reviewed: HashMap<String, Review>,
    candidates: BTreeMap<String, Value>,
}
impl Runner {
    pub(in crate::ai) fn start(
        b: &Book,
        i: usize,
        n: usize,
        input: &mut Vec<Value>,
    ) -> Option<Self> {
        let t = &b.turns(i)[n];
        if let Some(note) = t["gpuiRevisionNotice"].as_str() {
            input.push(json!({"role":"developer","content":note}));
            return None;
        }
        let r = &t["RevisionRequest"];
        if r["Cancelled"] == true {
            input.push(json!({"role":"developer","content":"用户已取消改稿，保留原文。"}));
            return None;
        }
        let task = r["TaskId"].as_str()?.to_owned();
        let target = r["TargetTurnId"].as_str()?.to_owned();
        if task.is_empty() || target.is_empty() {
            return None;
        }
        let level = permission(b, i);
        if level >= 2 {
            input.push(json!({"role":"developer","content":"当前会话只读。仅讨论方案，不得声称已修改原文。"}));
            return None;
        }
        let mut runner = Self {
            chat: i,
            session: b.id(i).into(),
            n,
            task,
            target,
            approval: level == 1,
            denied: false,
            committed: false,
            reminded: false,
            reviewed: HashMap::new(),
            candidates: BTreeMap::new(),
        };
        runner.restore(b.turns(i));
        Some(runner)
    }
    fn restore(&mut self, turns: &[Value]) {
        let prefix = format!("{}/", self.task);
        for (n, t) in turns.iter().enumerate() {
            let history = array(&t["RevisionHistory"]);
            if let Some(k) = history
                .iter()
                .position(|rev| text(&rev["OperationId"]).starts_with(&prefix))
                && k > 0
            {
                self.committed |= t["Id"] == self.target;
                let prior = model::parts(t)
                    .into_iter()
                    .filter_map(|(id, _)| history[k - 1]["Sources"][&id].as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n");
                self.candidates
                    .extend(impact::related(turns, n, &prior, text(&t["Answer"])));
            }
        }
        self.candidates.remove(&self.target);
    }
    pub(in crate::ai) fn enabled(&self) -> bool {
        !self.denied
    }
    pub(in crate::ai) fn remind(&mut self, input: &mut Vec<Value>) -> bool {
        if self.committed || self.denied || self.reminded {
            return false;
        }
        self.reminded = true;
        input.push(json!({"role":"developer","content":REMINDER}));
        true
    }
    fn live<'a>(&self, ws: &'a Workspace, token: &str) -> Result<&'a Book> {
        ensure!(!self.denied, "已拒绝本次写入。");
        let b = ws.ai.book.as_ref().context("项目已关闭。")?;
        ensure!(
            ws.ai
                .chats
                .get(&self.chat)
                .and_then(|c| c.pending.as_ref())
                .is_some_and(|(n, id)| *n == self.n && id == token)
                && b.id(self.chat) == self.session
                && b.turns(self.chat)[self.n]["RevisionRequest"]["TaskId"] == self.task,
            "会话或任务已经切换。"
        );
        ensure!(permission(b, self.chat) < 2, "当前会话为只读。");
        Ok(b)
    }
    fn check_selection(&self, turns: &[Value], k: usize) -> Result<()> {
        let t = &turns[k];
        if t["Id"] != self.target
            || array(&t["RevisionHistory"])
                .last()
                .is_some_and(|h| text(&h["OperationId"]).starts_with(&format!("{}/", self.task)))
        {
            return Ok(());
        }
        for id in array(&turns[self.n]["RevisionRequest"]["AnnotationIds"]) {
            ensure!(
                turns
                    .iter()
                    .filter(|cmd| cmd["RevisionRequest"]["TaskId"] == self.task)
                    .flat_map(|cmd| array(&cmd["SentAnnotations"]))
                    .any(|e| &e["Id"] == id && request::fresh(e, t, &self.session)),
                "选区已变化。请在最新回答中重新选择目标。"
            )
        }
        Ok(())
    }
    fn history(&self, turns: &[Value]) -> Vec<Value> {
        turns.iter().filter(|t|t["RevisionRequest"]["TaskId"]==self.task).map(|t|{
            let notes=array(&t["SentAnnotations"]).iter().filter(|e|array(&t["RevisionRequest"]["AnnotationIds"]).contains(&e["Id"])).map(|e|{
                let a=&e["AnswerAnchor"];
                json!({"instruction":e["Question"],"snapshot_quote":a["Quote"],"segment":a["SegmentId"],"table_source":a["PreviewTableMarkdown"],"formula_source":a["PreviewSource"],"original_number":a["PreviewNumber"]})
            }).collect::<Vec<_>>();
            let replies=array(&t["InputReplies"]).iter().chain(array(&t[form::SUBMISSIONS])).map(|s|&s["Values"]).collect::<Vec<_>>();
            json!({"instruction":crate::ai::send::prompt(t),"annotations":notes,"clarification":t["Answer"],"replies":replies})
        }).collect()
    }
    fn read(&mut self, turns: &[Value], k: usize, d: &Draft, page: Page) -> Result<String> {
        let start = page.start_row;
        ensure!(
            start <= d.rows.len() && (1..=40).contains(&page.max_rows),
            "start_row 从 0 开始，max_rows 介于 1 与 40 之间。"
        );
        let end = (start + page.max_rows).min(d.rows.len());
        let slice = &d.rows[start..end];
        let rows = slice
            .iter()
            .map(edits::describe)
            .collect::<Result<Vec<_>>>()?;
        let seen = self.reviewed.entry(d.turn_id.clone()).or_default();
        if seen.version != d.version {
            seen.version = d.version.clone();
            seen.read.clear()
        }
        seen.read.extend(slice.iter().map(|row| row.id.clone()));
        let history = if start == 0 {
            self.history(turns)
        } else {
            vec![]
        };
        Ok(json!({"target":d.turn_id,"turn":k+1,"version":d.version,"total_rows":d.rows.len(),"next_row":(end<d.rows.len()).then_some(end),"rows":rows,"task_history":history,"potentially_affected":self.candidates.values().collect::<Vec<_>>()}).to_string())
    }
    fn saved(&self, b: &Book, k: usize) -> String {
        let branches = b
            .rows()
            .iter()
            .map(|c| &c["Header"])
            .filter(|h| {
                h["ParentConversationId"] == self.session
                    && h["BranchAnchor"]["TurnId"] == b.turns(self.chat)[k]["Id"]
            })
            .map(|h| &h["Title"])
            .collect::<Vec<_>>();
        format!(
            "已保存到第 {} 轮。已扫描本会话其他已完成轮次。请逐项复核相关轮次，仅在确有必要时连带修改。\n{}",
            k + 1,
            json!({"potentially_affected":self.candidates.values().collect::<Vec<_>>(),"branches_retaining_snapshot":branches})
        )
    }

    pub(in crate::ai) async fn call(
        &mut self,
        name: &str,
        raw: &str,
        token: &str,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let args: Value = serde_json::from_str(raw)?;
        let i = self.chat;
        let target = if name == "read_answer_revision" {
            self.target.clone()
        } else {
            text(&args["target"]).into()
        };
        let op = format!("{}/{}", self.task, marks::revision(raw));
        if name == "await_revision_reply" {
            owner.update_in(cx, |ws, _, _| self.live(ws, token).map(|_| ()))??;
            return Ok("已保留改稿任务，请给出澄清问题和表单。".into());
        }
        ensure!(
            target == self.target || self.candidates.contains_key(&target),
            "目标未授权。仅能改写指定轮次或扫描列出的相关轮次。"
        );
        let (k, done, manual) = owner.update_in(cx, |ws, _, _| -> Result<_> {
            let b = self.live(ws, token)?;
            let k = b
                .turns(i)
                .iter()
                .position(|t| t["Id"] == target && model::can_edit(t))
                .context("授权轮次不可用。")?;
            let turn = &b.turns(i)[k];
            if name == "apply_answer_revision"
                && array(&turn["RevisionHistory"])
                    .iter()
                    .any(|h| h["OperationId"] == op)
            {
                return Ok((k, Some(self.saved(b, k)), None));
            }
            let manual = if !turn["UserRevisionDraft"].is_null() {
                ensure!(
                    !ws.ai.chats[&i].revisions.get(&k).is_some_and(|s| s.saving),
                    "手动稿正在保存。"
                );
                let start = model::begin(b, i, k)?;
                let draft = model::restore(&start, &turn["UserRevisionDraft"])?;
                Some((
                    turn["UserRevisionDraft"].clone(),
                    start,
                    draft,
                    repair::connection(&ws.ai, i),
                ))
            } else {
                None
            };
            Ok((k, None, manual))
        })??;
        if let Some(reply) = done {
            return Ok(reply);
        }
        if let Some((previous, start, draft, conn)) = manual {
            let draft = cx
                .background_spawn(async move { repair::check(&start, draft, conn) })
                .await?;
            owner.update_in(cx, |ws, w, cx| -> Result<()> {
                let b = self.live(ws, token)?;
                ensure!(
                    b.turns(i)[k]["UserRevisionDraft"] == previous,
                    "手动草稿已经变化，暂不写入。"
                );
                ws.write_revision(i, k, &draft, "user", None, w, cx)
            })??;
        }
        let (base, ask) = owner.update_in(cx, |ws, _, _| -> Result<_> {
            let b = self.live(ws, token)?;
            self.check_selection(b.turns(i), k)?;
            ensure!(
                b.turns(i)[k]["UserRevisionDraft"].is_null(),
                "请先完成手动整理。"
            );
            Ok((
                model::begin(b, i, k)?,
                self.approval || permission(b, i) == 1,
            ))
        })??;
        if name != "apply_answer_revision" {
            let page = serde_json::from_value(args)?;
            return owner.update_in(cx, |ws, _, _| {
                let b = self.live(ws, token)?;
                self.read(b.turns(i), k, &base, page)
            })?;
        }
        let proposed: Proposal = serde_json::from_value(args)?;
        let review = self.reviewed.get(&target).context("请先读取改稿目标。")?;
        ensure!(
            base.turn_id == proposed.target
                && base.version == proposed.version
                && base.version == review.version,
            "稿件或引用已变化，请重新读取最新版。"
        );
        let draft = edits::apply(&base, proposed.changes, &review.read)?;
        let work = model::validate(&base, &draft, true)?;
        if draft.rows == base.rows {
            self.committed |= target == self.target;
            return Ok("稿件无变化，未增加修订记录。".into());
        }
        cx.background_spawn(async move { compile_changes(work) })
            .await?;
        if ask {
            let src = draft
                .rows
                .iter()
                .map(Block::markup)
                .collect::<Vec<_>>()
                .join("\n\n");
            let query = if target == self.target {
                format!("AI 请求把整理稿保存到第 {} 轮。", k + 1)
            } else {
                format!("AI 请求连带修改第 {} 轮。", k + 1)
            };
            let q=decision::Question::parse(&json!({"question":query,"options":[{"label":"拒绝","description":"保留上一版"},{"label":"同意修改","description":src}]}).to_string())?;
            let rx = owner.update_in(cx, |ws, w, cx| -> Result<_> {
                self.live(ws, token)?;
                ws.ai.chats.get_mut(&i).unwrap().status = "等待你的决定…".into();
                cx.notify();
                Ok(q.show(ws.ai.chats.get_mut(&i).unwrap(), ws.p, w, cx))
            })??;
            let choice = rx.await.context("确认窗口已关闭。")?;
            if choice.starts_with("用户意见：") {
                return Ok(format!("尚未写入，请按反馈调整。{choice}"));
            }
            if choice != "用户选择：同意修改" {
                self.denied = true;
                return Ok("用户已拒绝本次改稿，原文已保留。".into());
            }
        }
        owner.update_in(cx, |ws, w, cx| -> Result<_> {
            let b = self.live(ws, token)?;
            ensure!(permission(b, i) == 0 || ask, "权限已改变。请重新请求确认。");
            self.check_selection(b.turns(i), k)?;
            let before = text(&b.turns(i)[k]["Answer"]).to_owned();
            ws.write_revision(i, k, &draft, "ai", Some(&op), w, cx)?;
            let b = ws.ai.book.as_ref().unwrap();
            let turns = b.turns(i);
            self.committed |= target == self.target;
            self.reviewed.remove(&target);
            self.candidates.extend(impact::related(
                turns,
                k,
                &before,
                text(&turns[k]["Answer"]),
            ));
            self.candidates.remove(&target);
            self.candidates.remove(&self.target);
            Ok(self.saved(b, k))
        })?
    }
}
