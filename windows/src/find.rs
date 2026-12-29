//! The source and instant views share a document, a match list and an undo stack.
use super::*;
use gpui_component::{
    Disableable, Selectable, Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};

pub(crate) struct Fields {
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    _events: Subscription,
}

#[derive(Clone, Copy)]
enum Action {
    Case,
    Word,
    Regex,
    Toggle,
    Previous,
    Next,
    Close,
    One,
    All,
}

impl Workspace {
    pub(crate) fn find_document(&mut self, replace: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let editor = tab.editor.clone();
        tab.sequence.hide_multi(&editor, cx);
        let fields = tab.find.get_or_insert_with(|| {
            let query = cx.new(|cx| InputState::new(w, cx).placeholder("查找"));
            let replacement = cx.new(|cx| InputState::new(w, cx).placeholder("替换为"));
            let target = editor.downgrade();
            let events = cx.subscribe(&query, move |_, field, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text = field.read(cx).value();
                    let _ = target.update(cx, |e, cx| {
                        let s = e.search_session();
                        if s.is_active() && text.as_ref() != s.query {
                            e.set_search_query(text.to_string(), s.case_insensitive, cx);
                        }
                    });
                    cx.notify();
                }
            });
            Fields {
                query,
                replacement,
                _events: events,
            }
        });
        let e = editor.read(cx);
        let s = e.search_session();
        let selected = e.selected_text().to_string();
        let query = if (replace && s.is_active())
            || selected.trim().is_empty()
            || selected.contains(['\n', '\r'])
            || fields.query.focus_handle(cx).is_focused(w)
            || fields.replacement.focus_handle(cx).is_focused(w)
        {
            s.query.clone()
        } else if s.is_regex() {
            regex::escape(&selected)
        } else {
            selected
        };
        editor.update(cx, |e, cx| {
            e.set_search_replace_mode(replace, cx);
            e.set_search_query(query.clone(), e.search_session().case_insensitive, cx);
        });
        fields.query.update(cx, |field, cx| {
            if field.value().as_ref() != query {
                field.set_value(query, w, cx)
            }
            field.focus(w, cx);
            field.select_all(w, cx);
        });
        cx.notify();
    }

    pub(crate) fn find_key(
        &mut self,
        event: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = event.key.as_str();
        let m = event.modifiers;
        if !matches!(k, "f" | "h" | "escape" | "enter" | "tab" | "r" | "f3")
            || self.nav.group.is_some()
            || self.nav.panel.is_some()
            || self.tab_menu.is_some()
        {
            return false;
        }
        let Some(tab) = self.current() else {
            return false;
        };
        let e = tab.editor.read(cx);
        let in_document = e.focus_handle(cx).is_focused(w);
        let fields = tab.find.as_ref().filter(|_| e.search_session().is_active());
        let query = fields.is_some_and(|s| s.query.focus_handle(cx).is_focused(w));
        let replace = fields.is_some_and(|s| s.replacement.focus_handle(cx).is_focused(w));
        if !in_document && !query && !replace {
            return false;
        }
        if matches!(k, "f" | "h") && m == Modifiers::control() {
            self.find_document(k == "h", w, cx);
            return true;
        }
        let Some(fields) = fields else { return false };
        if (query && fields.query.read(cx).is_composing())
            || (replace && fields.replacement.read(cx).is_composing())
        {
            return false;
        }
        let action = match k {
            "escape" if !m.modified() && !e.completion_menu_state().open => Action::Close,
            "r" if m == Modifiers::alt() && !in_document => Action::Regex,
            "tab"
                if !in_document
                    && e.search_session().replace_mode
                    && !m.control
                    && !m.alt
                    && !m.platform =>
            {
                let field = if query {
                    &fields.replacement
                } else {
                    &fields.query
                };
                field.update(cx, |s, cx| {
                    s.focus(w, cx);
                    s.select_all(w, cx)
                });
                return true;
            }
            "enter" if replace && !m.modified() => Action::One,
            "enter" | "f3" if (query || k == "f3") && !m.control && !m.alt && !m.platform => {
                if m.shift {
                    Action::Previous
                } else {
                    Action::Next
                }
            }
            _ => return false,
        };
        self.find_action(self.active, action, w, cx);
        true
    }

    fn find_action(&mut self, i: usize, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get(i) else { return };
        let Some(fields) = &tab.find else { return };
        tab.editor.update(cx, |editor, cx| {
            let s = editor.search_session();
            if !s.is_active() {
                return;
            }
            match action {
                Action::Case => editor.set_search_query(s.query.clone(), !s.case_insensitive, cx),
                Action::Regex => editor.set_search_regex(!s.is_regex(), cx),
                Action::Word => editor.set_search_whole_word(!s.is_whole_word(), cx),
                Action::Next => {
                    editor.next_search_match(cx);
                }
                Action::Previous => {
                    editor.previous_search_match(cx);
                }
                Action::Close => {
                    editor.close_search(cx);
                    editor.focus(w, cx)
                }
                Action::Toggle => {
                    let visible = !s.replace_mode;
                    editor.set_search_replace_mode(visible, cx);
                    let input = if visible {
                        &fields.replacement
                    } else {
                        &fields.query
                    };
                    input.focus_handle(cx).focus(w, cx);
                }
                Action::One | Action::All => {
                    let text = fields.replacement.read(cx).value();
                    let replaced = match action {
                        Action::All => editor.replace_all_search_matches(&text, w, cx) > 0,
                        _ => editor.replace_current_search_match(&text, w, cx),
                    };
                    if !replaced {
                        fields.replacement.focus_handle(cx).focus(w, cx)
                    }
                }
            }
        });
        cx.notify();
    }

    pub(crate) fn search_bar(&self, i: usize, cx: &Context<Self>) -> Option<impl IntoElement> {
        let tab = &self.tabs[i];
        let fields = tab.find.as_ref()?;
        let state = tab.editor.read(cx);
        let session = state.search_session();
        if !session.is_active() {
            return None;
        }
        let matches = !session.matcher.is_empty();
        let button = |id: &'static str,
                      label: &'static str,
                      tip: &'static str,
                      action: Action,
                      selected: bool,
                      enabled: bool| {
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .tooltip(tip)
                .selected(selected)
                .disabled(!enabled)
                .on_click(cx.listener(move |this, _, w, cx| this.find_action(i, action, w, cx)))
        };
        let input = |field: &Entity<InputState>| {
            div()
                .flex_1()
                .min_w_0()
                .child(Input::new(field).small().w_full())
        };
        let count = if session.matcher.is_invalid() {
            "无效".to_owned()
        } else {
            session.matcher.label()
        };
        Some(
            v_flex()
                .id(("find", i))
                .flex_none()
                .w_full()
                .overflow_hidden()
                .px_2()
                .py_2()
                .gap_1()
                .bg(self.p.panel)
                .border_b_1()
                .border_color(self.p.line)
                .capture_any_mouse_down(cx.listener(move |ws, _, _, _| ws.start_source(i)))
                .child(
                    h_flex()
                        .w_full()
                        .gap_1()
                        .child(input(&fields.query))
                        .child(button(
                            "case",
                            "Aa",
                            "区分大小写",
                            Action::Case,
                            !session.case_insensitive,
                            true,
                        ))
                        .child(button(
                            "word",
                            "ab",
                            "全字匹配",
                            Action::Word,
                            session.is_whole_word(),
                            true,
                        ))
                        .child(button(
                            "regex",
                            ".*",
                            "正则表达式 · Alt+R",
                            Action::Regex,
                            session.is_regex(),
                            true,
                        ))
                        .child(button(
                            "replace",
                            "替换",
                            "显示或隐藏替换框",
                            Action::Toggle,
                            session.replace_mode,
                            state.is_replaceable(),
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(self.p.muted)
                                .text_center()
                                .min_w(px(44.))
                                .child(count),
                        )
                        .child(button(
                            "previous",
                            "↑",
                            "上一处 · Shift+Enter",
                            Action::Previous,
                            false,
                            matches,
                        ))
                        .child(button(
                            "next",
                            "↓",
                            "下一处 · Enter",
                            Action::Next,
                            false,
                            matches,
                        ))
                        .child(button(
                            "close",
                            "×",
                            "关闭 · Esc",
                            Action::Close,
                            false,
                            true,
                        )),
                )
                .when(session.replace_mode && state.is_replaceable(), |panel| {
                    panel.child(
                        h_flex()
                            .w_full()
                            .gap_1()
                            .child(input(&fields.replacement))
                            .child(button(
                                "current",
                                "替换当前",
                                "替换当前 · Enter",
                                Action::One,
                                false,
                                matches,
                            ))
                            .child(button(
                                "all",
                                "全部替换",
                                "替换当前文件中的全部匹配",
                                Action::All,
                                false,
                                matches,
                            )),
                    )
                }),
        )
    }
}
