//! A decision is a tool reply, distinct from a submitted practice field or
//! a continuation on an answer segment. Closing the dialog never selects an option.
use super::*;
use anyhow::ensure;
use futures_channel::oneshot;
use gpui_component::{
    WindowExt,
    button::{Button, ButtonVariants},
    form::{field, v_form},
    h_flex,
    input::{Textarea, TextareaState},
    v_flex,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Question {
    question: String,
    options: Vec<Choice>,
}
#[derive(Deserialize)]
struct Choice {
    label: String,
    description: String,
}
struct Decision {
    data: Question,
    editor: Entity<TextareaState>,
    expanded: bool,
    result: Option<oneshot::Sender<String>>,
    p: Palette,
}
impl Question {
    pub fn parse(raw: &str) -> Result<Self> {
        let q: Question = serde_json::from_str(raw)?;
        ensure!(
            (2..=4).contains(&q.options.len())
                && q.options.iter().all(|o| !o.label.trim().is_empty()),
            "请提供 2–4 个有明确标签的决策选项。"
        );
        Ok(q)
    }
    pub fn show(self, p: Palette, w: &mut Window, cx: &mut App) -> oneshot::Receiver<String> {
        let (tx, rx) = oneshot::channel();
        let editor = cx.new(|cx| TextareaState::new(w, cx).auto_grow(3, 7));
        let state = cx.new(|_| Decision {
            data: self,
            editor,
            expanded: false,
            result: Some(tx),
            p,
        });
        w.open_dialog(cx, move |dialog, _, _| {
            let state = state.clone();
            dialog
                .title("需要你的决定")
                .width(px(700.))
                .overlay_closable(false)
                .child(state.clone())
                .on_close(move |_, _, cx| {
                    state.update(cx, |this, _| {
                        this.send("用户关闭了询问，未作决定；不要擅自代选。".into())
                    })
                })
        });
        rx
    }
}
impl Decision {
    fn send(&mut self, answer: String) {
        if let Some(sender) = self.result.take() {
            let _ = sender.send(answer);
        }
    }
    fn feedback(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let reply = self.editor.read(cx).value().trim().to_owned();
        if !self.expanded || reply.is_empty() {
            self.expanded = true;
            self.editor.read(cx).focus_handle(cx).focus(w, cx);
            cx.notify()
        } else {
            self.send(format!("用户意见：{reply}"));
            w.close_dialog(cx)
        }
    }
}
impl Render for Decision {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let mut choices = h_flex().flex_wrap().justify_end().gap_2();
        let mut form = v_form().child(field().child(self.data.question.clone()));
        for (idx, choice) in self.data.options.iter().enumerate() {
            let label = choice.label.clone();
            form = form.child(
                field()
                    .label(label.clone())
                    .child(div().text_color(p.muted).child(choice.description.clone())),
            );
            choices = choices.child(
                Button::new(("choice", idx))
                    .label(label.clone())
                    .when(idx == 0, |d| d.primary())
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.send(format!("用户选择：{label}"));
                        w.close_dialog(cx)
                    })),
            )
        }
        choices = choices.child(
            Button::new("other")
                .label("其他意见")
                .on_click(cx.listener(|this, _, w, cx| this.feedback(w, cx))),
        );
        let mut panel = v_flex()
            .id("decision")
            .max_h((w.viewport_size().height - px(200.)).max(px(116.)))
            .overflow_y_scroll()
            .gap_3()
            .child(form.footer(choices));
        if self.expanded {
            panel = panel
                .child(
                    v_form()
                        .child(field().child(Textarea::new(&self.editor).aria_label("其他意见")))
                        .footer(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.muted)
                                        .child("Enter 换行，Ctrl+Enter 提交"),
                                )
                                .child(
                                    Button::new("submit").primary().label("提交").on_click(
                                        cx.listener(|this, _, w, cx| this.feedback(w, cx)),
                                    ),
                                ),
                        ),
                )
                .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                    if e.keystroke.key == "enter" && e.keystroke.modifiers.control {
                        if !e.is_held {
                            this.feedback(w, cx)
                        }
                        cx.stop_propagation();
                        w.prevent_default()
                    }
                }))
        }
        panel
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn decision_accepts_two_to_four_labelled_choices() {
        for count in 0..6 {
            let v = json!({"question":"下一步","options":vec![json!({"label":"路线","description":"描述"});count]});
            assert_eq!(
                Question::parse(&v.to_string()).is_ok(),
                (2..=4).contains(&count)
            )
        }
        assert!(Question::parse(&json!({"question":"下一步","options":[{"label":" ","description":""},{"label":"二","description":""}]}).to_string()).is_err())
    }
}
