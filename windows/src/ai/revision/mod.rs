//! Reading always uses the latest committed segments. Drafts, history and
//! link ownership remain local to the affected turn.
use super::*;
use anyhow::{Context as _, ensure};
use std::collections::{BTreeMap, HashSet};
mod editor;
mod edits;
mod impact;
mod model;
mod protected;
mod repair;
mod request;
pub(super) mod runner;
pub(in crate::ai) use request::bind;
mod selection;
mod view;
pub(super) use editor::Editing;
pub(super) use model::{link_at, link_position};
mod text;
use text::{Block, Draft, Link, assemble, parse};

fn compile_changes(changes: Vec<math::Formula>) -> Result<()> {
    let mut remaining = changes;
    while let Some(f) = remaining.pop() {
        let mut batch = vec![f];
        while batch.len() < 24
            && remaining
                .last()
                .is_some_and(|v| v.format() == batch[0].format())
        {
            batch.push(remaining.pop().unwrap())
        }
        math::compile(&batch).context("公式未通过 TeX 校验，已保留整理稿。")?;
    }
    Ok(())
}
impl Workspace {
    fn revision_error(&mut self, i: usize, n: usize, e: anyhow::Error, cx: &mut Context<Self>) {
        let msg = format!("{e:#}");
        if let Some(chat) = self.ai.chats.get_mut(&i)
            && let Some(s) = chat.revisions.get_mut(&n)
        {
            s.saving = false;
            s.error = msg.clone();
            let k = folding::visible(&chat.viewport.items, n);
            chat.viewport.list.remeasure_items(k..k + 1)
        }
        self.message = msg;
        cx.notify()
    }
    fn commit_revision(&mut self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self
            .ai
            .chats
            .get_mut(&i)
            .and_then(|c| c.revisions.get_mut(&n))
        else {
            return;
        };
        if s.saving {
            return;
        }
        let draft = s.draft.clone();
        s.saving = true;
        s.error.clear();
        let result = (|| -> Result<()> {
            let b = self.ai.book.as_mut().context("会话已关闭。")?;
            let start = model::begin(b, i, n)?;
            let to_check = draft.clone();
            // Persist the draft before external typesetting, even if TeX fails.
            b.save()?;
            let conn = repair::connection(&self.ai, i);
            let work = cx.background_spawn(async move { repair::check(&start, to_check, conn) });
            cx.spawn_in(w, async move |this, cx| {
                let result = work.await;
                let _ = this.update_in(cx, |ws, w, cx| {
                    if !ws
                        .ai
                        .chats
                        .get(&i)
                        .and_then(|c| c.revisions.get(&n))
                        .is_some_and(|s| s.saving && s.draft == draft)
                    {
                        return;
                    }
                    let result = result.and_then(|validated| {
                        ws.write_revision(i, n, &validated, "user", None, w, cx)
                    });
                    if let Err(e) = result {
                        ws.revision_error(i, n, e, cx)
                    }
                });
            })
            .detach();
            Ok(())
        })();
        if let Err(e) = result {
            self.revision_error(i, n, e, cx)
        }
        cx.notify()
    }
    #[allow(clippy::too_many_arguments)]
    fn write_revision(
        &mut self,
        i: usize,
        n: usize,
        draft: &Draft,
        author: &str,
        op: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let b = self.ai.book.as_mut().context("会话已关闭。")?;
        let start = model::begin(b, i, n)?;
        ensure!(
            draft.version == start.version && draft.turn_id == start.turn_id,
            "整理期间正文或引用已更新，请核对草稿。"
        );
        let turn = &b.turns(i)[n];
        ensure!(
            author != "ai" || turn["UserRevisionDraft"].is_null(),
            "该轮还有手动整理草稿。"
        );
        let mut next = model::propose(turn, &start, draft, author, op)?;
        let aliases = impact::aliases(b.turns(i), n, &start, draft, &mut next)?;
        let mut previous = Vec::new();
        for (k, value) in aliases {
            let alias = &mut b.edit_turns(i)[k]["EquationReferenceAliases"];
            previous.push((k, std::mem::replace(alias, value)));
        }
        let old = std::mem::replace(&mut b.edit_turns(i)[n], next);
        if let Err(e) = b.save() {
            b.edit_turns(i)[n] = old;
            for (k, v) in previous {
                b.edit_turns(i)[k]["EquationReferenceAliases"] = v;
            }
            return Err(e.context("保存失败，已保留草稿。"));
        }
        self.finish_revision(i, n, w, cx);
        Ok(())
    }
    fn finish_revision(&mut self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.ai.chats.get_mut(&i) else {
            return;
        };
        if let Some(d) = c.revisions.remove(&n)
            && d.field_focused(w, cx)
        {
            c.viewport.focus.focus(w, cx)
        }
        self.rebuild_row(i, n, w, cx);
        let c = self.ai.chats.get_mut(&i).unwrap();
        c.marks = marks::Shelf::new(self.ai.book.as_ref().unwrap(), i, &c.rows);
        self.ai.refresh_links();
        cx.notify()
    }
    fn cancel_revision(&mut self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(b) = self.ai.book.as_mut() else {
            return;
        };
        let slot = &mut b.edit_turns(i)[n]["UserRevisionDraft"];
        let backup = slot.take();
        if let Err(e) = b.save() {
            b.edit_turns(i)[n]["UserRevisionDraft"] = backup;
            return self.revision_error(i, n, e, cx);
        }
        self.finish_revision(i, n, w, cx)
    }
}
