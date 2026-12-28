//! In-place project alias editing. The same writer serves the typeset settings
//! and the caption, preserving unrelated project configuration.
use super::*;
use input::{Input, InputState};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) struct Alias {
    field: Entity<InputState>,
    previous: Option<FocusHandle>,
    _events: Subscription,
}

impl Workspace {
    fn edit_alias(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() || self.alias.is_some() || self.navigation.is_some() {
            return;
        }
        self.nav.close();
        self.nav.revealed = w.is_fullscreen();
        let previous = w.focused(cx);
        let field = cx.new(|cx| {
            InputState::new(w, cx)
                .default_value(self.project.label().into_owned())
                .validate(|s, _| {
                    s.encode_utf16().count() <= 200 && !s.chars().any(char::is_control)
                })
        });
        let field_id = field.entity_id();
        let events = cx.on_blur(&field.focus_handle(cx), w, move |ws, w, cx| {
            if ws
                .alias
                .as_ref()
                .is_some_and(|a| a.field.entity_id() == field_id)
            {
                ws.finish_alias(true, false, w, cx)
            }
        });
        field.update(cx, |s, cx| {
            s.focus(w, cx);
            s.select_all(w, cx)
        });
        self.alias = Some(Alias {
            field,
            previous,
            _events: events,
        });
        cx.notify()
    }
    pub(super) fn finish_alias(
        &mut self,
        save: bool,
        restore: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(alias) = self.alias.take() else {
            return;
        };
        if save {
            let name = alias.field.read(cx).value();
            if name.trim() != self.project.label() {
                if let Err(e) = options::set_name(&mut self.project, &name) {
                    self.message = format!("项目别名保存失败。{e:#}")
                } else {
                    w.set_window_title(&self.caption())
                }
            }
        }
        if restore && let Some(focus) = alias.previous {
            focus.focus(w, cx)
        }
        cx.notify()
    }
    pub(super) fn caption_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let d = div()
            .id("project-caption")
            .on_any_mouse_down(cx.listener(|ws, _, w, cx| {
                if ws.nav.panel.is_some() || ws.nav.group.is_some() {
                    ws.nav.close();
                    ws.nav.revealed = w.is_fullscreen();
                    cx.notify()
                }
            }))
            .flex_1()
            .h_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_center();
        if let Some(alias) = &self.alias {
            return d
                .px_2()
                .child(
                    div()
                        .w_full()
                        .max_w(px(420.))
                        .on_mouse_down_out(
                            cx.listener(|ws, _, w, cx| ws.finish_alias(true, true, w, cx)),
                        )
                        .child(Input::new(&alias.field).h(px(30.)).text_center()),
                )
                .tooltip(|w, cx| {
                    gpui_component::tooltip::Tooltip::new(
                        "项目别名，留空恢复文件夹名。Enter 保存，Esc 取消。",
                    )
                    .build(w, cx)
                })
                .into_any_element();
        }
        let label = div()
            .min_w_0()
            .truncate()
            .text_center()
            .text_size(px(13.))
            .text_color(self.p.muted)
            .child(self.caption());
        d.on_mouse_up(MouseButton::Right, cx.listener(Self::system_menu))
            .child(
                div()
                    .id("alias-label")
                    .min_w_0()
                    .px_2()
                    .h(px(28.))
                    .flex()
                    .items_center()
                    .child(label)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|ws, e: &MouseDownEvent, w, cx| {
                            if e.click_count == 2 && !ws.tabs.is_empty() {
                                cx.stop_propagation();
                                w.prevent_default();
                                ws.edit_alias(w, cx);
                            }
                        }),
                    ),
            )
            .into_any_element()
    }
    pub(super) fn system_menu(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        use windows_sys::Win32::{
            Foundation::POINT,
            Graphics::Gdi::ClientToScreen,
            UI::WindowsAndMessaging::{HTCAPTION, PostMessageW, SC_MOUSEMENU, WM_SYSCOMMAND},
        };
        let Ok(handle) = HasWindowHandle::window_handle(w) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let hwnd = handle.hwnd.get() as *mut std::ffi::c_void;
        let mut pt = POINT {
            x: (f32::from(e.position.x) * w.scale_factor()).round() as i32,
            y: (f32::from(e.position.y) * w.scale_factor()).round() as i32,
        };
        // The system menu runs a nested message pump. Post the caption
        // command so that it starts after GPUI has released the window.
        unsafe {
            if ClientToScreen(hwnd, &mut pt) == 0 {
                return;
            }
            let packed = (pt.y as u16 as u32) << 16 | pt.x as u16 as u32;
            if PostMessageW(
                hwnd,
                WM_SYSCOMMAND,
                (SC_MOUSEMENU | HTCAPTION) as usize,
                packed as isize,
            ) == 0
            {
                return;
            }
        }
        self.nav.close();
        cx.stop_propagation();
        cx.notify()
    }
}

use std::time::{Duration, Instant};

pub(super) struct FullscreenHint {
    entered: bool,
    start: Instant,
    palette: Palette,
    _dismiss: Task<()>,
}

impl Render for FullscreenHint {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.start.elapsed().as_secs_f32();
        let alpha = if cx.reduce_motion() {
            1.
        } else if t < 0.18 {
            w.request_animation_frame();
            t / 0.18
        } else if t < 2.2 {
            1.
        } else {
            if t < 2.6 {
                w.request_animation_frame()
            }
            ((2.6 - t) / 0.4).max(0.)
        };
        let p = self.palette;
        div()
            .absolute()
            .top(px(54.))
            .w_full()
            .flex()
            .justify_center()
            .child(
                div()
                    .bg(p.raised)
                    .text_color(p.ink)
                    .border_1()
                    .border_color(p.line)
                    .rounded(px(6.))
                    .px(px(20.))
                    .py(px(10.))
                    .opacity(alpha)
                    .child(if self.entered {
                        "已进入全屏 · 按 F11 退出"
                    } else {
                        "已退出全屏"
                    }),
            )
    }
}
impl Workspace {
    pub(super) fn toggle_fullscreen(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let entered = !w.is_fullscreen();
        w.toggle_fullscreen();
        let host = cx.weak_entity();
        self.fullscreen_hint = Some(cx.new(|cx| {
            let _dismiss = cx.spawn(async move |hint, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(2200))
                    .await;
                let _ = hint.update(cx, |_, cx| cx.notify());
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let _ = host.update(cx, |ws, cx| {
                    if ws
                        .fullscreen_hint
                        .as_ref()
                        .is_some_and(|h| h.entity_id() == hint.entity_id())
                    {
                        ws.fullscreen_hint = None;
                        cx.notify()
                    }
                });
            });
            FullscreenHint {
                entered,
                start: Instant::now(),
                palette: self.p,
                _dismiss,
            }
        }));
    }
    pub(super) fn fullscreen_buttons(&self, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui_component::{Icon, IconName};
        let p = self.p;
        div().flex().h_full().flex_none().children(
            [
                ("最小化", IconName::WindowMinimize),
                ("还原", IconName::WindowRestore),
                ("关闭", IconName::WindowClose),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (name, icon))| {
                div()
                    .id(("full-caption", i))
                    .role(Role::Button)
                    .aria_label(name)
                    .w(px(34.))
                    .h_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .hover(move |s| {
                        if i == 2 {
                            s.bg(rgb(0xc42b1c)).text_color(white())
                        } else {
                            s.bg(p.hover)
                        }
                    })
                    .child(Icon::new(icon).size(px(12.)))
                    .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(name).build(w, cx))
                    .on_click(cx.listener(move |ws, _, w, cx| match i {
                        0 => w.minimize_window(),
                        1 => ws.run(Cmd::Fullscreen, w, cx),
                        _ => ws.run(Cmd::Exit, w, cx),
                    }))
            }),
        )
    }
}
