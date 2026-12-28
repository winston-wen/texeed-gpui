//! One turn has a prompt, zero or more responses and a single status footer.
//! Keep the ordinal in the margin so it does not contribute to line height.
use super::*;
use folding::Item;
use gpui_component::h_flex;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Sent,
    Hint,
    Footer,
    Number,
}
impl Part {
    pub(super) fn focus(self) -> usize {
        match self {
            Self::Hint => 1,
            Self::Footer => 2,
            _ => 0,
        }
    }
    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Hint => "fold-run",
            Self::Footer => "fold-footer",
            Self::Number => "fold-number",
            Self::Sent => "fold-turn",
        }
    }
}

fn failure(t: &Value) -> Option<&Value> {
    array(&t["Segments"]).iter().rev().find(|s| {
        s["Kind"] == "activity"
            && (s["Id"] == "failure"
                || text(&s["Text"]).starts_with("已停止。")
                || text(&s["Text"]).starts_with("本轮未完成："))
    })
}

pub(super) fn incomplete(t: &Value) -> bool {
    t["Incomplete"].as_bool().unwrap_or_else(|| {
        t["AnsweredAt"].is_null()
            && (text(&t["Answer"]).trim().is_empty()
                || text(&t["Answer"]).starts_with("[本轮未完成]")
                || failure(t).is_some())
    })
}

pub(super) fn footer(t: &Value) -> String {
    let ended = &t["EndedAt"];
    let user = t["EndReason"] == "user";
    let (time, action) = if incomplete(t) {
        let reason = failure(t);
        let user = user
            || (t["EndReason"].is_null()
                && reason.is_some_and(|s| text(&s["Text"]).starts_with("已停止。")));
        (
            if ended.is_string() {
                ended
            } else {
                reason.map_or(&Value::Null, |s| &s["CreatedAt"])
            },
            if user { "用户中止" } else { "程序中止" },
        )
    } else if user && ended.is_string() {
        (ended, "用户结束本轮")
    } else {
        (&t["AnsweredAt"], "答复")
    };
    format!("{} {action}", folding::stamp(time))
}

pub(super) const META: f32 = 26.5;
pub(super) fn gutter(item: Item) -> f32 {
    // Reserve enough space for the largest ordinary label in a run.
    46. + 11. * (item.last + 1).ilog10() as f32
}

pub(super) fn rule(cx: &App) -> Div {
    div()
        .h(px(1.))
        .bg(cx.global::<palette::themes::Definition>().colors["ChatDivider"])
}

impl Workspace {
    pub(super) fn ordinal(
        &self,
        i: usize,
        item: Item,
        at_answer: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        // Align the visible brackets rather than the em box with the rule
        // or the first line of the prompt in the reading font.
        let offset = if at_answer { -6.25 } else { 7. };
        self.fold_action(i, item, Part::Number, cx)
            .absolute()
            .top(px(offset))
            .right(relative(1.))
            .w(px(gutter(item)))
            .pr(px(10.))
            .h(px(28.125))
            .text_right()
            .text_color(self.p.heading)
            .child(item.label())
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |ws, e: &MouseUpEvent, w, cx| {
                    ws.revision_menu(i, item.n, e.position, w, cx)
                }),
            )
    }

    pub(super) fn divider(&self, i: usize, item: Item, number: bool, cx: &Context<Self>) -> Div {
        let mut d = div().relative().w_full().py(px(8.)).child(rule(cx));
        if number {
            d = d.child(self.ordinal(i, item, true, cx))
        }
        d
    }
    pub(super) fn metadata(
        &self,
        i: usize,
        item: Item,
        part: Part,
        label: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let n = item.n;
        let footer = part == Part::Footer;
        let mut d = self
            .fold_action(i, item, part, cx)
            .min_w_0()
            .text_size(px(13.))
            .line_height(px(META))
            .text_color(self.p.muted)
            .child(label)
            .tooltip(move |w, cx| {
                gpui_component::tooltip::Tooltip::new(if footer {
                    "双击收起本轮，右键整理或查看编辑历史"
                } else {
                    "双击收起本轮回答"
                })
                .build(w, cx)
            });
        if footer {
            d = d
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(move |ws, e: &MouseUpEvent, w, cx| {
                        ws.revision_menu(i, n, e.position, w, cx)
                    }),
                )
                .on_key_down(cx.listener(move |ws, e: &KeyDownEvent, w, cx| {
                    let k = &e.keystroke;
                    if k.key == "menu" || (k.key == "f10" && k.modifiers.shift) {
                        let list = &ws.ai.chats[&i].viewport.list;
                        let bounds = list.viewport_bounds();
                        let index = folding::visible(&ws.ai.chats[&i].viewport.items, n);
                        let y = list
                            .bounds_for_item(index)
                            .map_or(bounds.top(), |r| r.bottom() - px(40.))
                            .clamp(bounds.top(), bounds.bottom());
                        ws.revision_menu(i, n, point(bounds.left() + px(gutter(item)), y), w, cx);
                        cx.stop_propagation();
                        w.prevent_default();
                    }
                }));
        }
        d
    }

    pub(super) fn folded_row(&self, i: usize, item: Item, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let mut d = self
            .fold_action(i, item, Part::Sent, cx)
            .flex()
            .items_center()
            .w_full()
            .h(px(28.))
            .gap(px(10.))
            .overflow_hidden()
            .tooltip(move |w, cx| {
                gpui_component::tooltip::Tooltip::new(if item.compact {
                    "双击或按 Enter、空格展开为逐条折叠"
                } else {
                    "双击或按 Enter、空格展开这一轮"
                })
                .build(w, cx)
            })
            .child(
                h_flex()
                    .flex_none()
                    .justify_end()
                    .min_w(px(gutter(item) - 10.))
                    .text_color(p.heading)
                    .child(item.label()),
            );
        if let Some(label) = item.hint() {
            d = d.child(rule(cx).flex_initial().w(px(72.))).child(
                self.fold_action(i, item, Part::Hint, cx)
                    .tooltip(move |w, cx| {
                        gpui_component::tooltip::Tooltip::new(if item.compact {
                            "双击或长按后左右轻抖，展开为逐条折叠"
                        } else {
                            "双击或长按后左右轻抖，收纳这段连续折叠"
                        })
                        .build(w, cx)
                    })
                    .text_color(p.muted)
                    .text_size(px(12.8))
                    .px_1()
                    .hover(move |s| s.text_color(p.ink))
                    .child(label),
            );
        }
        d.child(rule(cx).flex_1().min_w_0())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn legacy_and_current_status_show_the_matching_time() {
        let then = "2026-11-02T08:15:03+08:00";
        let mut t = json!({"Segments":[{"Kind":"activity","Text":"已停止。","CreatedAt":then}]});
        assert_eq!(footer(&t), "2026-11-02 (+8) 08:15:03 用户中止");
        t["EndReason"] = json!("program");
        t["EndedAt"] = json!("2026-11-02T08:16:42+08:00");
        assert_eq!(footer(&t), "2026-11-02 (+8) 08:16:42 程序中止");
        t["Incomplete"] = json!(false);
        t["EndReason"] = json!("user");
        assert_eq!(footer(&t), "2026-11-02 (+8) 08:16:42 用户结束本轮");
        assert_eq!(
            footer(&json!({"Answer":"done","AnsweredAt":then})),
            "2026-11-02 (+8) 08:15:03 答复"
        );
        assert_eq!(footer(&json!({"Answer":"done"})), "未记录 答复");
    }
}
