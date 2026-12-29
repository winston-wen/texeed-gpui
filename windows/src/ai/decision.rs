//! A decision is a tool reply, distinct from a submitted practice field or
//! a continuation on an answer segment. Closing the dialog never selects an option.
use super::*;
use anyhow::ensure;
use futures_channel::oneshot;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    button::{Button, ButtonVariants},
    form::{field, v_form},
    h_flex,
    input::{Textarea, TextareaState},
    v_flex,
};
use input::RopeExt;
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
    command: Option<Entity<EditorState>>,
    details: bool,
    editor: Entity<TextareaState>,
    expanded: bool,
    result: Option<oneshot::Sender<String>>,
    measured: std::rc::Rc<std::cell::Cell<i32>>,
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
    pub(super) fn show(self, chat: &mut Chat, p: Palette, w: &mut Window, cx: &mut App) -> Reply {
        self.present(None, chat, p, w, cx)
    }
    pub(super) fn approval(
        question: String,
        command: String,
        chat: &mut Chat,
        p: Palette,
        w: &mut Window,
        cx: &mut App,
    ) -> Reply {
        let options = ["拒绝", "允许一次", "允许类似"]
            .into_iter()
            .map(|s| Choice {
                label: s.into(),
                description: String::new(),
            })
            .collect();
        Self { question, options }.present(Some(command), chat, p, w, cx)
    }
    fn present(
        self,
        command: Option<String>,
        chat: &mut Chat,
        p: Palette,
        owner: &mut Window,
        cx: &mut App,
    ) -> Reply {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GWLP_HWNDPARENT, SetWindowLongPtrW};
        let title = if command.is_some() {
            "允许执行此命令？"
        } else {
            "需要你的决定"
        };
        let background =
            cfg!(debug_assertions) && std::env::var_os("TEXEED_GPUI_TEST_BACKGROUND").is_some();
        let parent = native_handle(owner);
        let extent = owner
            .display(cx)
            .map(|d| d.visible_bounds())
            .unwrap_or_else(|| owner.bounds());
        let size = size(px(700.), px(440.)).min(&extent.size);
        let mut bounds = Bounds::centered_at(owner.bounds().center(), size);
        bounds.origin.x = bounds
            .left()
            .clamp(extent.left(), extent.right() - size.width);
        bounds.origin.y = bounds
            .top()
            .clamp(extent.top(), extent.bottom() - size.height);
        let options = WindowOptions {
            focus: !background,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(gpui::size(px(310.), px(250.))),
            ..TitleBar::window_options()
        };
        let (tx, rx) = oneshot::channel();
        let (live, closed) = oneshot::channel::<()>();
        chat.abort = Some(live);
        let window = cx.open_window(options, move |w, cx| {
            w.set_window_title(title);
            // A Win32 owner stays interactive. WindowKind::Dialog disables
            // its owner, including the Stop action for this very request.
            if let (Some(parent), Some(child)) = (parent, native_handle(w)) {
                unsafe {
                    SetWindowLongPtrW(child as _, GWLP_HWNDPARENT, parent);
                }
            }
            if background
                && let Some(child) = native_handle(w)
                && let Some(dir) = std::env::var_os("TEXEED_GPUI_HOME")
            {
                let _ = std::fs::write(PathBuf::from(dir).join("decision-hwnd"), child.to_string());
            }
            let command = command.map(|text| {
                cx.new(|cx| {
                    let mut e = EditorState::new(w, cx)
                        .line_number(true)
                        .soft_wrap(true)
                        .default_value(text);
                    e.set_readonly(true, cx);
                    e
                })
            });
            let editor = cx.new(|cx| TextareaState::new(w, cx).auto_grow(3, 7));
            let state = cx.new(|_| Decision {
                data: self,
                command,
                details: false,
                editor,
                expanded: false,
                result: Some(tx),
                measured: Default::default(),
                p,
            });
            let weak = state.downgrade();
            w.on_window_should_close(cx, move |_, cx| {
                let _ = weak.update(cx, |this, _| this.dismiss());
                true
            });
            w.spawn(cx, async move |cx| {
                // The initiating task owns this receiver's lifetime. A stopped
                // or superseded request must also retire its specific window.
                let _ = closed.await;
                let _ = cx.update(|w, _| w.remove_window());
            })
            .detach();
            cx.new(|cx| Root::new(state, w, cx))
        });
        Box::pin(async move {
            if let Err(e) = window.await {
                eprintln!("无法打开询问窗口。{e:#}");
            }
            rx.await
        })
    }
}
type Reply = std::pin::Pin<
    Box<dyn std::future::Future<Output = std::result::Result<String, oneshot::Canceled>>>,
>;
fn native_handle(w: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get())
}
impl Decision {
    fn dismiss(&mut self) {
        self.send("用户关闭了询问，未作决定；不要擅自代选。".into());
    }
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
            w.remove_window()
        }
    }
}
impl Render for Decision {
    fn render(&mut self, _w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let mut choices = h_flex().flex_wrap().justify_end().gap_2();
        let mut form = v_form().child(field().child(self.data.question.clone()));
        if let Some(editor) = &self.command {
            form = form.child(
                field().child(
                    Button::new("inspect-command")
                        .ghost()
                        .label(if self.details {
                            "⌄ 收起命令全文"
                        } else {
                            "› 查看命令全文"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.details = !this.details;
                            cx.notify()
                        })),
                ),
            );
            if self.details {
                form = form.child(
                    field().child(
                        Editor::new(editor)
                            .readonly(true)
                            .h(px(
                                ((editor.read(cx).text().lines_len() + 1) * 20).clamp(90, 230)
                                    as f32,
                            ))
                            .aria_label("PowerShell 命令"),
                    ),
                )
            }
        }
        for (idx, choice) in self.data.options.iter().enumerate() {
            let label = choice.label.clone();
            if self.command.is_none() {
                form = form.child(
                    field()
                        .label(label.clone())
                        .child(div().text_color(p.muted).child(choice.description.clone())),
                );
            }
            choices = choices.child(
                Button::new(("choice", idx))
                    .label(label.clone())
                    .when(idx == 0, |d| d.primary())
                    .on_click(cx.listener(move |this, _, w, _| {
                        this.send(format!("用户选择：{label}"));
                        w.remove_window()
                    })),
            )
        }
        choices = choices.child(
            Button::new("other")
                .label("其他意见")
                .on_click(cx.listener(|this, _, w, cx| this.feedback(w, cx))),
        );
        let mut panel = v_flex()
            .flex_none()
            .w_full()
            .p_4()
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
        let title = if self.command.is_some() {
            "允许执行此命令？"
        } else {
            "需要你的决定"
        };
        v_flex()
            .size_full()
            .bg(p.bg)
            .text_color(p.ink)
            .child(
                TitleBar::new()
                    .h(px(BAR))
                    .bg(p.panel)
                    .on_close_window(cx.listener(|this, _, w, _| {
                        this.dismiss();
                        w.remove_window()
                    }))
                    .child(div().pl_3().child(title)),
            )
            .child(
                v_flex()
                    .id("decision")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scrollbar()
                    .child(
                        v_flex()
                            .flex_none()
                            .w_full()
                            .on_children_prepainted({
                                let measured = self.measured.clone();
                                move |items, w, cx| {
                                    let Some(item) = items.first() else { return };
                                    let height = (f32::from(item.size.height) + BAR).ceil() as i32;
                                    if measured.replace(height) != height {
                                        w.defer(cx, move |w, cx| fit_content(height, w, cx));
                                    }
                                }
                            })
                            .child(panel),
                    ),
            )
    }
}
// Size to the form only when its measured height changes. Manual resizing
// and scrolling should never trigger another layout pass by themselves.
fn fit_content(height: i32, w: &mut Window, cx: &App) {
    use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
    let Some(handle) = native_handle(w) else {
        return;
    };
    let Some(display) = w.display(cx) else { return };
    let extent = display.visible_bounds();
    let target = px(height.max(250) as f32).min((extent.size.height - px(80.)).max(px(400.)));
    let delta = (f32::from(target - w.bounds().size.height) * w.scale_factor()).round() as i32;
    if delta.abs() < 2 {
        return;
    }
    // WM_SIZE needs an unborrowed application to resize the GPUI viewport.
    let scale = w.scale_factor();
    cx.foreground_executor()
        .spawn(async move {
            let hwnd = handle as _;
            let mut rect = RECT::default();
            // The decision can be in the background while editing the main draft.
            // Keep its activation and stacking order when the feedback field grows.
            unsafe {
                if IsIconic(hwnd) != 0 || IsZoomed(hwnd) != 0 || GetWindowRect(hwnd, &mut rect) == 0
                {
                    return;
                }
                let height = rect.bottom - rect.top + delta;
                let lo = (f32::from(extent.top()) * scale).round() as i32;
                let hi = (f32::from(extent.bottom()) * scale).round() as i32 - height;
                let top = (rect.top - delta / 2).clamp(lo, hi.max(lo));
                SetWindowPos(
                    hwnd,
                    std::ptr::null_mut(),
                    rect.left,
                    top,
                    rect.right - rect.left,
                    height,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                );
            }
        })
        .detach();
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
