//! A branch owns a snapshot of the conversation prefix and a link to the
//! current source. Only the conversation is forked. Project files stay shared.
use super::*;
use anyhow::{Context as _, ensure};
use gpui_component::Disableable;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    menu::PopupMenuItem,
    v_flex,
};
use marks::{Capture, Region};

pub(super) const META: &str = "__texeed_session_excerpt_v1";
pub(super) const LOCK: &str = "__texeed_branch_origin_lock_v1";

pub(super) fn validate(e: &Value) -> Result<()> {
    let anchor = &e["AnswerAnchor"];
    let quote = text(&anchor["Quote"]);
    ensure!(
        !quote.trim().is_empty()
            && quote.encode_utf16().count() <= 40000
            && !text(&anchor["TurnId"]).is_empty()
            && ["Files", "PdfBlocks", "Sources"]
                .iter()
                .all(|k| array(&e[*k]).is_empty()),
        "无法发送这条引用。已保留原文和草稿。"
    );
    Ok(())
}
pub(super) fn append_quote(question: &mut String, e: &Value) {
    let anchor = &e["AnswerAnchor"];
    if !anchor.is_object() {
        if !document::is_note(e) && context::reference(e) {
            question.push_str(&format!("\n[用户批注]\n{}", json!(text(&e["Question"]))));
        } else {
            document::append_note(question, e);
        }
        return;
    }
    let reference = json!({"来源会话":e[META]["SourceConversationId"],"来源轮次":anchor["TurnId"],"引文":anchor["Quote"],"批注":text(&e["Question"])});
    question.push_str(&format!(
        "\n[用户引用的回答片段，原文仅供参考]\n{reference}"
    ));
}
fn origin(h: &Value) -> Value {
    json!({"Id":uid(),"Title":"追问出处","Selected":true,"Question":"","AnswerAnchor":h["BranchAnchor"],
        META:{"Version":1,"SourceConversationId":h["ParentConversationId"],"ContextBefore":h["BranchContextBefore"],"ContextAfter":h["BranchContextAfter"]},
        LOCK:true})
}
fn create(b: &mut Book, i: usize, n: usize, mut mark: Value) -> Result<usize> {
    let turn = b.turns(i).get(n).context("来源轮次不存在。")?;
    let a = &mut mark["Anchor"];
    ensure!(a["TurnId"] == turn["Id"], "来源轮次已变更。");
    a["CapturedRevisionId"] = array(&turn["RevisionHistory"])
        .last()
        .and_then(|r| r["Id"].as_str())
        .unwrap_or("original")
        .into();
    mark["Anchor"]["PreviewBefore"] = mark["ContextBefore"].clone();
    mark["Anchor"]["PreviewAfter"] = mark["ContextAfter"].clone();
    let parent = b.header(i);
    let mut header = json!({"Id":uid(),"UpdatedAt":now(),"Draft":"",
        "ParentConversationId":parent["Id"],"BranchAnchor":mark["Anchor"],
        "BranchContextBefore":mark["ContextBefore"],"BranchContextAfter":mark["ContextAfter"],
        "Title":text(&mark["Anchor"]["Quote"]).trim().chars().take(16).collect::<String>(),
        "SelectedModelId":parent["SelectedModelId"],"SelectedReasoningEffort":parent["SelectedReasoningEffort"]});
    let entry = origin(&header);
    validate(&entry)?;
    header["Entries"] = json!([entry]);
    let inherited = b
        .inherited(i)
        .iter()
        .chain(&b.turns(i)[..=n])
        .cloned()
        .map(|mut t| {
            if let Some(o) = t.as_object_mut() {
                o.remove("UserRevisionDraft");
                o.remove("RevisionRequest");
            }
            t
        })
        .collect();
    b.add_branch(header, inherited)
}
impl Workspace {
    pub(super) fn fork_chat(&mut self, sel: Capture, w: &mut Window, cx: &mut Context<Self>) {
        let Region { i, n, s } = sel.region;
        let result = (|| -> Result<()> {
            ensure!(
                s.is_some() && self.ai.chats.get(&i).is_some_and(|c| c.pending.is_none()),
                "请在回答结束后开辟新会话。"
            );
            let src = sel.region.source(self).context("来源已关闭。")?;
            ensure!(
                sel.mark["Anchor"]["Revision"] == marks::revision(src),
                "来源已更改，请重新选择。"
            );
            self.ai.flush()?;
            let b = self.ai.book.as_mut().context("项目已关闭。")?;
            ensure!(b.id(i) == sel.conversation, "来源会话已变更。");
            let j = create(b, i, n, sel.mark)?;
            self.ai.refresh_links();
            self.open_chat(j, w, cx)
        })();
        if let Err(e) = result {
            self.message = format!("开辟新会话失败。{e:#}")
        }
        cx.notify()
    }
    fn go_to_origin(
        &mut self,
        from: usize,
        entry: &Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let book = self.ai.book.as_ref().context("请先打开项目。")?;
        let a = &entry["AnswerAnchor"];
        let meta = &entry[META];
        let mut sources = (0..book.rows().len()).filter(|&j| {
            !book.rows()[j].is_null()
                && if meta.is_null() {
                    array(&book.rows()[j]["Body"]["TurnIds"]).contains(&a["TurnId"])
                } else {
                    meta["Version"] == 1 && meta["SourceConversationId"] == book.id(j)
                }
        });
        let i = sources.next().context("来源会话不存在。")?;
        ensure!(sources.next().is_none(), "无法唯一确定来源。");

        self.load_chat(i, w, cx)?;
        let book = self.ai.book.as_ref().unwrap();
        let n = book
            .turns(i)
            .iter()
            .position(|t| t["Id"] == a["TurnId"])
            .context("来源轮次不存在。")?;
        let link = if entry[LOCK] == true {
            Some(book.id(from).to_owned())
        } else if i == from {
            book.turns(i).iter().find_map(|t| {
                array(&t["SentAnnotations"])
                    .iter()
                    .position(|e| e["Id"] == entry["Id"])
                    .map(|index| format!("turn:{}:{index}", text(&t["Id"])))
            })
        } else {
            None
        };
        let loc = link.and_then(|id| revision::link_at(&book.turns(i)[n], &id));
        let segs = &self.ai.chats[&i].rows[n].form.segments;
        let s = segs
            .iter()
            .position(|s| {
                s.id == loc
                    .as_ref()
                    .map_or_else(|| text(&a["SegmentId"]), |l| l.0.as_str())
                    || s.id.is_empty() && a["SegmentId"] == format!("{}-answer", text(&a["TurnId"]))
            })
            .context("来源段落不存在。")?;
        let mark = json!({"Anchor":a,"ContextBefore":meta["ContextBefore"],"ContextAfter":meta["ContextAfter"]});
        let at = loc
            .map(|l| l.1)
            .or_else(|| marks::resolve(&segs[s].text, &mark))
            .context("无法定位引用出处，原回答可能已改变。")?;
        self.open_chat(i, w, cx)?;
        self.reveal_excerpt(Region::answer(i, n, s), at, w, cx);
        Ok(())
    }
    fn return_to_source(&mut self, from: usize, e: &Value, w: &mut Window, cx: &mut Context<Self>) {
        if let Err(err) = self.go_to_origin(from, e, w, cx) {
            self.message = format!("{err:#}");
            cx.notify()
        }
    }
}

impl Workspace {
    pub(crate) fn chat_navigation(&self, i: usize, width: Pixels, cx: &Context<Self>) -> Div {
        let book = self.ai.book.as_ref().unwrap();
        let h = book.header(i);
        let parent = h["ParentConversationId"].is_string();
        let children = book
            .rows()
            .iter()
            .any(|r| r["Header"]["ParentConversationId"] == h["Id"]);
        let compact = width < px(532.);
        let owner = cx.weak_entity();
        let open = owner.clone();
        let downstream = view::menu_button(
            Button::new(("downstream", i))
                .ghost()
                .small()
                .disabled(!children)
                .label(if compact { "↓" } else { "↓ 下游会话" })
                .tooltip("下游会话"),
            owner,
            move |mut menu, _, cx| {
                if let Some(ws) = open.upgrade() {
                    let book = ws.read(cx).ai.book.as_ref().unwrap();
                    for (j, r) in book.rows().iter().enumerate() {
                        if r["Header"]["ParentConversationId"] != book.id(i) {
                            continue;
                        }
                        let target = open.clone();
                        let label = text(&book.header(j)["Title"]).to_owned();
                        menu = menu.item(PopupMenuItem::new(label).on_click(move |_, w, cx| {
                            let _ = target.update(cx, |ws, cx| {
                                if let Err(e) = ws.open_chat(j, w, cx) {
                                    ws.message = format!("{e:#}")
                                }
                            });
                        }))
                    }
                }
                menu
            },
        );
        h_flex()
            .flex_none()
            .h(px(32.))
            .px_1()
            .gap_1()
            .child(
                Button::new(("upstream", i))
                    .ghost()
                    .small()
                    .disabled(!parent)
                    .label(if compact { "↑" } else { "↑ 上游会话" })
                    .tooltip("上游会话")
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        let e = origin(ws.ai.book.as_ref().unwrap().header(i));
                        ws.return_to_source(i, &e, w, cx)
                    })),
            )
            .child(downstream)
            .child(
                Button::new(("relations", i))
                    .small()
                    .ghost()
                    .label(if compact { "关系" } else { "会话关系" })
                    .tooltip("会话关系")
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        ws.ai.select(i);
                        ws.ai.graph = graph::Selection::new(i);
                        ws.activate(Key::Relations, w, cx)
                    })),
            )
    }
    pub(super) fn branch_preview(&self, i: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let b = self.ai.book.as_ref()?;
        let h = b.header(i);
        if !b.turns(i).is_empty()
            || h["LastSentAt"].is_string()
            || !h["ParentConversationId"].is_string()
        {
            return None;
        }
        let e = origin(h);
        let raw = text(&e["AnswerAnchor"]["gpuiSource"]);
        let quote = if raw.is_empty() {
            text(&e["AnswerAnchor"]["Quote"])
        } else {
            raw
        }
        .to_owned();
        let preview = v_flex()
            .id(("origin-preview", i))
            .p_4()
            .size_full()
            .overflow_y_scrollbar()
            .id(("branch-scroll", i))
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .text_size(px(13.))
                    .text_color(self.p.muted)
                    .child("追问出处")
                    .child(
                        Button::new(("return-to-origin", i))
                            .small()
                            .ghost()
                            .label("返回原文")
                            .on_click(
                                cx.listener(move |ws, _, w, cx| ws.return_to_source(i, &e, w, cx)),
                            ),
                    ),
            )
            .child(
                gpui_component::text::TextView::markdown(("origin-text", i), quote)
                    .image_source(image_preview::resolver(self.project.root.clone()))
                    .style(typography::markdown())
                    .selectable(true),
            );
        Some(preview.into_any_element())
    }
    fn toggle_snapshot(
        &mut self,
        i: usize,
        n: usize,
        idx: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(c) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let old = c.snapshot.take();
        if old != Some((n, idx)) {
            c.snapshot = Some((n, idx))
        }
        c.panel_focus.focus(w, cx);
        c.viewport.list.set_follow_mode(FollowMode::Normal);
        for (k, _) in old.into_iter().chain(c.snapshot) {
            let j = folding::visible(&c.viewport.items, k);
            c.viewport.list.remeasure_items(j..j + 1);
        }
        cx.notify()
    }
    pub(crate) fn close_snapshot(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(i) = self.ai.focused_chat(w, cx)
            && let Some(c) = self.ai.chats.get(&i)
            && let Some((n, idx)) = c.snapshot
            && !self.ai.composer_focused(i, w, cx)
            && c.search.is_none()
            && !c.revisions.values().any(|s| s.field_focused(w, cx))
        {
            self.toggle_snapshot(i, n, idx, w, cx);
            return true;
        }
        false
    }
    pub(super) fn excerpt_preview(
        &self,
        i: usize,
        n: usize,
        idx: usize,
        entry: &Value,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let p = self.p;
        // Always render the bytes that accompanied the message. The
        // workspace may now contain a different version of this file.
        let rich = |s: &str| {
            marks::Rich::new(
                cx.weak_entity(),
                Region { i, n, s: None },
                "snapshot",
                s,
                0..s.len(),
                None,
            )
            .selectable(false)
        };
        let mut contents = v_flex().w_full().gap_2();
        if let Some(quote) = entry["AnswerAnchor"]["Quote"].as_str() {
            contents = contents.child(rich(quote))
        }
        for (index, source) in array(&entry["Sources"]).iter().enumerate() {
            contents = contents.child(
                v_flex()
                    .id(("excerpt-source", index))
                    .w_full()
                    .child(
                        div()
                            .text_color(p.muted)
                            .text_size(px(12.))
                            .child(text(&source["File"]).to_owned()),
                    )
                    .child(rich(text(&source["Text"]))),
            )
        }
        if !array(&entry["PdfBlocks"]).is_empty() {
            contents =
                contents.child(self.pasted_images(i, entry, paste::Place::SentPdf(n, idx), cx))
        }
        v_flex()
            .w_full()
            .mt_2()
            .mb(px(10.))
            .gap_1()
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(format!("原文 · {}", idx + 1)),
                    )
                    .child(
                        Button::new(("close-snapshot", n))
                            .small()
                            .ghost()
                            .label("×")
                            .tooltip("关闭原文预览")
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.toggle_snapshot(i, n, idx, w, cx)
                            })),
                    ),
            )
            .child(
                div()
                    .id(("snapshot", idx))
                    .w_full()
                    .max_h(px(240.))
                    .pr(px(12.))
                    .overflow_y_scrollbar()
                    .child(contents),
            )
    }
    pub(super) fn excerpt_row(
        &self,
        i: usize,
        n: Option<usize>,
        idx: usize,
        entry: &Value,
        cx: &Context<Self>,
    ) -> Div {
        let title = text(&entry["Title"]);
        let quote = document::description(entry);
        let short = quote.chars().take(150).collect::<String>();
        let note = if n.is_some() {
            text(&entry["Question"])
        } else {
            ""
        };
        // Capture only navigation metadata, never the attached image payload.
        let e = if document::is_note(entry) {
            document::destination(entry)
        } else {
            json!({"Id":entry["Id"],"AnswerAnchor":entry["AnswerAnchor"],META:entry[META],LOCK:entry[LOCK]})
        };
        let count = array(&entry["Images"]).len();
        let suffix = if count > 0 {
            format!(" · {count} 张图片")
        } else {
            String::new()
        };
        let label = format!(
            "{title}{suffix}　{short}{}{}",
            if quote.len() > short.len() { "…" } else { "" },
            if note.is_empty() {
                String::new()
            } else {
                format!("　{note}")
            }
        );
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(14.))
            .line_height(px(21.))
            .text_color(self.p.muted)
            .child(
                div()
                    .id(SharedString::from(format!("quote-{i}-{n:?}-{idx}")))
                    .cursor_pointer()
                    .text_ellipsis()
                    .hover(|d| d.underline())
                    .child(label)
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        ws.ai.tray = None;
                        if let Some(n) = n {
                            if document::is_note(&e) || ws.go_to_origin(i, &e, w, cx).is_err() {
                                ws.toggle_snapshot(i, n, idx, w, cx)
                            }
                        } else if document::is_note(&e) {
                            ws.locate_document_note(&e, w, cx)
                        } else {
                            ws.return_to_source(i, &e, w, cx)
                        }
                    })),
            )
    }
}
