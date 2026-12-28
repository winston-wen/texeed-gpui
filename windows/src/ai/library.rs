//! Conversation history is a workspace tab. Paging never changes the active chat.
use super::*;
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent},
    v_flex,
};
use std::time::Duration;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

const ROW: f32 = 36.;
pub(super) struct Library {
    query: Entity<InputState>,
    page: Entity<InputState>,
    _events: [Subscription; 2],
    matches: Vec<usize>,
    selected: HashSet<usize>,
    first: usize,
    capacity: usize,
    rename: Option<(usize, Entity<InputState>)>,
    open_timer: Option<Task<()>>,
    search: Option<Task<()>>,
    status: String,
}
impl Library {
    fn new(b: &Book, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("搜索标题、问题或回答"));
        let page = cx.new(|cx| InputState::new(w, cx).default_value("1"));
        let search = cx.subscribe_in(&query, w, |this, e, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. })
                && this.ai.library.as_ref().is_some_and(|l| l.query == *e)
            {
                this.refresh_history(true, w, cx)
            }
        });
        let go = cx.subscribe_in(&page, w, |this, e, event: &InputEvent, w, cx| {
            if let Some(l) = this.ai.library.as_mut()
                && l.page == *e
                && matches!(event, InputEvent::PressEnter { .. })
            {
                l.go(0, w, cx)
            }
        });
        Self {
            query,
            page,
            _events: [search, go],
            matches: b.sorted(),
            selected: HashSet::new(),
            first: 0,
            capacity: 1,
            rename: None,
            open_timer: None,
            search: None,
            status: String::new(),
        }
    }
    fn pages(&self) -> usize {
        self.matches.len().div_ceil(self.capacity).max(1)
    }
    fn number(&self) -> usize {
        1 + self.first / self.capacity
    }
    fn sync_page(&mut self, w: &mut Window, cx: &mut Context<Workspace>) {
        self.open_timer = None;
        let number = self.number().to_string();
        if self.page.read(cx).value().as_ref() != number {
            self.page.update(cx, |p, cx| p.set_value(number, w, cx))
        }
        cx.notify()
    }
    fn go(&mut self, delta: isize, w: &mut Window, cx: &mut Context<Workspace>) {
        if self.rename.is_some() {
            return;
        }
        let target = if delta == 0 {
            self.page
                .read(cx)
                .value()
                .trim()
                .parse::<usize>()
                .unwrap_or(self.number())
        } else {
            self.number().saturating_add_signed(delta)
        };
        self.first = (target.clamp(1, self.pages()) - 1) * self.capacity;
        self.sync_page(w, cx)
    }
    fn replace(
        &mut self,
        next: Vec<usize>,
        reset: bool,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.first = if reset {
            0
        } else {
            self.matches
                .get(self.first)
                .and_then(|old| next.iter().position(|i| i == old))
                .unwrap_or(self.first)
                .min(next.len().saturating_sub(1))
        };
        self.matches = next;
        self.status.clear();
        self.sync_page(w, cx)
    }
}
impl Workspace {
    pub fn load_library(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let Some(b) = self.ai.book.as_ref() else {
            anyhow::bail!("请先打开项目，再使用 AI。")
        };
        if self.ai.library.is_none() {
            self.ai.library = Some(Library::new(b, w, cx))
        }
        Ok(())
    }
    pub fn focus_library(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(l) = &self.ai.library {
            l.query.read(cx).focus_handle(cx).focus(w, cx);
            self.refresh_history(false, w, cx)
        }
    }
    pub fn close_library(&mut self) {
        self.ai.library = None
    }
    pub(super) fn refresh_history(&mut self, reset: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(l) = &mut self.ai.library else {
            return;
        };
        l.open_timer = None;
        l.search = None;
        l.selected.retain(|i| !self.ai.chats.contains_key(i));
        let query = l.query.read(cx).value();
        let b = self.ai.book.as_mut().unwrap();
        if query.trim().is_empty() {
            l.replace(b.sorted(), reset, w, cx);
            return;
        }
        if let Err(e) = b.save() {
            l.status = e.to_string();
            cx.notify();
            return;
        }
        let plan = b.search(&query);
        let timer = cx.background_executor().timer(Duration::from_millis(120));
        let field = l.query.clone();
        let executor = cx.background_executor().clone();
        l.search = Some(cx.spawn_in(w, async move |this, cx| {
            timer.await;
            let found = executor.spawn(async move { plan() }).await;
            let _ = this.update_in(cx, |this, w, cx| {
                if let Some(l) = &mut this.ai.library
                    && l.query == field
                    && field.read(cx).value() == query
                {
                    match found {
                        Ok(items) => l.replace(items, reset, w, cx),
                        Err(e) => {
                            l.status = e.to_string();
                            cx.notify()
                        }
                    }
                }
            });
        }));
    }
    fn delete_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let l = self.ai.library.as_mut().unwrap();
        l.open_timer = None;
        l.selected.retain(|i| !self.ai.chats.contains_key(i));
        if let Err(e) = self.ai.book.as_mut().unwrap().delete_closed(&l.selected) {
            l.status = format!("删除未完成。{e:#}");
            cx.notify();
            return;
        }
        l.matches.retain(|i| !l.selected.contains(i));
        l.selected.clear();
        self.ai.refresh_links();
        self.refresh_history(false, w, cx)
    }
    fn rename_start(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let l = self.ai.library.as_mut().unwrap();
        l.open_timer = None;
        if l.rename.is_some() {
            return;
        }
        let title = text(&self.ai.book.as_ref().unwrap().header(i)["Title"]).to_string();
        let e = cx.new(|cx| InputState::new(w, cx).default_value(title));
        e.update(cx, |e, cx| {
            e.focus(w, cx);
            e.select_all(w, cx)
        });
        l.rename = Some((i, e));
        cx.notify()
    }
    pub fn finish_history_rename(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(l) = &mut self.ai.library else {
            return true;
        };
        let Some((i, field)) = l.rename.as_ref() else {
            return true;
        };
        let name = field.read(cx).value().trim().to_owned();
        if let Err(e) = self.ai.book.as_mut().unwrap().rename(*i, &name) {
            l.status = format!("改名未完成。{e:#}");
            cx.notify();
            return false;
        }
        l.rename = None;
        l.status.clear();
        self.ai.refresh_links();
        cx.notify();
        true
    }
    pub fn rename_chat_tab(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::{WindowExt, dialog::DialogButtonProps};
        let title = text(&self.ai.book.as_ref().unwrap().header(i)["Title"]).to_owned();
        let field = cx.new(|cx| InputState::new(w, cx).default_value(title));
        let edit = field.clone();
        let view = cx.weak_entity();
        let error = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let color = self.p.error;
        w.open_alert_dialog(cx, move |d, _, _| {
            let field = edit.clone();
            let view = view.clone();
            let error = error.clone();
            let message = error.borrow().clone();
            d.title("重命名 AI 对话")
                .width(px(390.))
                .confirm()
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("确定")
                        .cancel_text("取消"),
                )
                .child(Input::new(&field).aria_label("AI 对话标题"))
                .when(!message.is_empty(), |d| {
                    d.child(div().text_color(color).child(message))
                })
                .on_ok(move |_, w, cx| {
                    let name = field.read(cx).value();
                    let result = view.update(cx, |workspace, cx| {
                        workspace.ai.book.as_mut().unwrap().rename(i, &name)?;
                        workspace.ai.refresh_links();
                        workspace.refresh_history(false, w, cx);
                        cx.notify();
                        anyhow::Ok(())
                    });
                    if let Ok(Err(e)) = result {
                        *error.borrow_mut() = e.to_string();
                        w.refresh();
                        false
                    } else {
                        true
                    }
                })
        });
        field.update(cx, |e, cx| {
            e.focus(w, cx);
            e.select_all(w, cx)
        })
    }
    fn history_click(
        &mut self,
        i: usize,
        event: &ClickEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let l = self.ai.library.as_mut().unwrap();
        l.open_timer = None;
        if event.is_keyboard() {
            self.run(Cmd::Chat(i), w, cx);
            return;
        }
        if event.click_count() >= 2 {
            self.rename_start(i, w, cx);
            return;
        }
        // Use the user's Windows double-click interval so rename cannot race opening.
        let millis = unsafe { GetDoubleClickTime() };
        let delay = cx
            .background_executor()
            .timer(Duration::from_millis(millis.into()));
        l.open_timer = Some(cx.spawn_in(w, async move |this, cx| {
            delay.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this
                    .layout
                    .owner(Key::History)
                    .is_some_and(|(_, g)| g.active == Key::History)
                    && this
                        .ai
                        .library
                        .as_ref()
                        .is_some_and(|l| l.rename.is_none() && l.matches.contains(&i))
                {
                    this.layout.focused = Some(Key::History);
                    this.run(Cmd::Chat(i), w, cx)
                }
            });
        }));
        cx.notify()
    }
    fn history_row(&self, i: usize, cx: &Context<Self>) -> Div {
        let b = self.ai.book.as_ref().unwrap();
        let p = self.p;
        let l = self.ai.library.as_ref().unwrap();
        let open = self.ai.chats.contains_key(&i);
        let mut row = h_flex()
            .h(px(ROW))
            .gap_2()
            .px_1()
            .rounded_sm()
            .hover(move |d| d.bg(p.hover))
            .child(
                Checkbox::new(("choose-chat", i))
                    .disabled(open)
                    .checked(l.selected.contains(&i) && !open)
                    .on_change(cx.listener(move |this, on: &bool, _, cx| {
                        let l = this.ai.library.as_mut().unwrap();
                        l.open_timer = None;
                        if *on {
                            l.selected.insert(i);
                        } else {
                            l.selected.remove(&i);
                        }
                        cx.notify()
                    })),
            );
        if let Some((_, e)) = l.rename.as_ref().filter(|(idx, _)| *idx == i) {
            row = row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .capture_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                            match event.keystroke.key.as_str() {
                                "enter" => {
                                    if this.finish_history_rename(cx) {
                                        this.refresh_history(false, w, cx)
                                    }
                                }
                                "escape" => {
                                    let l = this.ai.library.as_mut().unwrap();
                                    l.rename = None;
                                    l.status.clear();
                                    cx.notify()
                                }
                                _ => return,
                            }
                            cx.stop_propagation();
                            w.prevent_default()
                        }))
                        .on_mouse_down_out(cx.listener(|this, _, w, cx| {
                            if this.finish_history_rename(cx) {
                                this.refresh_history(false, w, cx)
                            }
                            cx.stop_propagation()
                        }))
                        .child(Input::new(e).aria_label("AI 对话标题")),
                )
                .child(
                    Button::new("accept-rename")
                        .small()
                        .label("✓")
                        .tooltip("提交标题")
                        .on_click(cx.listener(|this, _, w, cx| {
                            if this.finish_history_rename(cx) {
                                this.refresh_history(false, w, cx)
                            }
                        })),
                );
        } else {
            let title = text(&b.header(i)["Title"]).to_owned();
            row = row.child(
                div()
                    .id(("history-title", i))
                    .flex_1()
                    .min_w_0()
                    .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                        if e.keystroke.key == "f2" {
                            this.rename_start(i, w, cx);
                            cx.stop_propagation()
                        }
                    }))
                    .child(
                        Button::new(("conversation", i))
                            .ghost()
                            .w_full()
                            .justify_start()
                            .tooltip(title.clone())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(16.))
                                    .text_color(if b.active(i) { p.accent } else { p.ink })
                                    .child(title),
                            )
                            .on_click(
                                cx.listener(move |this, e, w, cx| this.history_click(i, e, w, cx)),
                            ),
                    ),
            )
        }
        row.when(open, |d| {
            d.child(div().text_color(p.muted).text_size(px(11.)).child("已打开"))
        })
    }
    pub fn library_view(&self, cx: &Context<Self>) -> Div {
        let l = self.ai.library.as_ref().unwrap();
        let p = self.p;
        let weak = cx.weak_entity();
        let field_id = l.query.entity_id();
        let old_capacity = l.capacity;
        let count = l
            .selected
            .iter()
            .filter(|i| !self.ai.chats.contains_key(i))
            .count();
        let mut viewport = div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .on_scroll(cx.listener(|this, e: &ScrollEvent, w, cx| {
                let y = e.delta.pixel_delta(px(ROW)).y;
                if y != px(0.) {
                    this.ai
                        .library
                        .as_mut()
                        .unwrap()
                        .go(if y < px(0.) { 1 } else { -1 }, w, cx)
                }
            }))
            .child(
                canvas(
                    move |bounds, w, _| {
                        let capacity =
                            (f32::from(bounds.size.height) / ROW).floor().max(1.) as usize;
                        if capacity == old_capacity {
                            return;
                        }
                        let weak = weak.clone();
                        w.on_next_frame(move |w, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if let Some(l) = &mut this.ai.library
                                    && l.query.entity_id() == field_id
                                    && capacity != l.capacity
                                {
                                    l.capacity = capacity;
                                    l.sync_page(w, cx)
                                }
                            });
                        })
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        if l.matches.is_empty() {
            viewport = viewport.child(div().p_3().text_color(p.muted).child("没有匹配的对话"))
        } else {
            viewport = viewport.children(
                l.matches
                    .iter()
                    .skip(l.first)
                    .take(l.capacity)
                    .map(|&i| self.history_row(i, cx)),
            )
        }
        v_flex()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .p_4()
            .gap_2()
            .text_size(px(14.))
            .text_color(p.ink)
            .child(
                h_flex()
                    .gap_2()
                    .child(Input::new(&l.query).aria_label("搜索 AI 历史对话"))
                    .child(
                        Button::new("search").label("搜索").on_click(
                            cx.listener(|this, _, w, cx| this.refresh_history(true, w, cx)),
                        ),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        Button::new("refresh").small().label("刷新").on_click(
                            cx.listener(|this, _, w, cx| this.refresh_history(false, w, cx)),
                        ),
                    )
                    .child(
                        Button::new("all")
                            .small()
                            .label("全选")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let l = this.ai.library.as_mut().unwrap();
                                l.open_timer = None;
                                l.selected.extend(
                                    l.matches.iter().filter(|i| !this.ai.chats.contains_key(i)),
                                );
                                cx.notify()
                            })),
                    )
                    .child(
                        Button::new("clear")
                            .small()
                            .label("取消选择")
                            .on_click(cx.listener(|this, _, _, cx| {
                                let l = this.ai.library.as_mut().unwrap();
                                l.open_timer = None;
                                l.selected.clear();
                                cx.notify()
                            })),
                    )
                    .child(
                        Button::new("delete")
                            .small()
                            .disabled(count == 0)
                            .label("删除所选")
                            .on_click(cx.listener(|this, _, w, cx| this.delete_selection(w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(format!("已选中 {count} 条")),
                    ),
            )
            .child(viewport)
            .when(!l.status.is_empty(), |d| {
                d.child(div().text_color(p.error).child(l.status.clone()))
            })
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child("第")
                    .child(
                        div()
                            .w(px(50.))
                            .child(Input::new(&l.page).small().aria_label("历史页码")),
                    )
                    .child(format!("页，共 {} 页、{} 条", l.pages(), l.matches.len()))
                    .child(div().flex_1())
                    .children([("➜", 0), ("←", -1), ("→", 1)].into_iter().enumerate().map(
                        |(idx, (label, step))| {
                            Button::new(("goto", idx))
                                .small()
                                .label(label)
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    this.ai.library.as_mut().unwrap().go(step, w, cx)
                                }))
                        },
                    )),
            )
    }
}
