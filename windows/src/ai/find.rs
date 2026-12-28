//! Search the currently loaded transcript one turn at a time. Do not load
//! adjacent conversations or match system prompts, activities or drafts.
use super::*;
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputEvent},
};

pub(super) struct Search {
    field: Entity<InputState>,
    _events: Subscription,
    visible: bool,
    hits: Vec<usize>,
    current: usize,
}

fn matches(turns: &[Value], query: &str) -> Vec<usize> {
    let query = query.trim();
    if query.is_empty() {
        return vec![];
    }
    let pattern = regex::RegexBuilder::new(&regex::escape(query))
        .case_insensitive(true)
        .build();
    let contains = |s: &str| match &pattern {
        Ok(p) => p.is_match(s),
        Err(_) => s.to_lowercase().contains(&query.to_lowercase()),
    };
    turns
        .iter()
        .enumerate()
        .filter_map(|(n, t)| {
            (contains(text(&t["Question"])) || contains(text(&t["Answer"]))).then_some(n)
        })
        .collect()
}

impl Search {
    pub(super) fn refresh(&mut self, turns: &[Value], cx: &App) {
        let prev = self.hits.get(self.current).copied();
        self.hits = matches(turns, &self.field.read(cx).value());
        self.current = prev
            .and_then(|n| self.hits.binary_search(&n).ok())
            .unwrap_or(0);
    }
}

impl Workspace {
    pub(crate) fn message_key(
        &mut self,
        event: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let open = event.modifiers == Modifiers::control() && event.key == "f";
        let close = !event.modifiers.modified() && event.key == "escape";
        if (!open && !close)
            || self.ai.has_popup()
            || self.nav.panel.is_some()
            || self.tab_menu.is_some()
        {
            return false;
        }
        let Some(Key::Chat(i)) = self.layout.focused else {
            return false;
        };
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return false;
        };
        if close {
            let Some(search) = chat.search.as_mut().filter(|s| s.visible) else {
                return false;
            };
            if search.field.read(cx).is_composing() {
                return false;
            }
            search.visible = false;
            chat.composer.read(cx).focus_handle(cx).focus(w, cx);
        } else {
            let search = chat.search.get_or_insert_with(|| {
                let field = cx.new(|cx| InputState::new(w, cx).placeholder("查找问题和回答"));
                let events = cx.subscribe_in(&field, w, move |ws, field, e: &InputEvent, w, cx| {
                    if !matches!(e, InputEvent::Change) {
                        return;
                    }
                    let Some(search) = ws
                        .ai
                        .chats
                        .get_mut(&i)
                        .and_then(|c| c.search.as_mut())
                        .filter(|s| s.field == *field)
                    else {
                        return;
                    };
                    search.refresh(ws.ai.book.as_ref().unwrap().turns(i), cx);
                    if search.visible {
                        ws.find_turn(i, 0, w, cx);
                    }
                });
                Search {
                    field,
                    _events: events,
                    visible: true,
                    hits: vec![],
                    current: 0,
                }
            });
            search.visible = true;
            search.field.update(cx, |field, cx| {
                field.focus(w, cx);
                field.select_all(w, cx)
            });
        }
        cx.notify();
        true
    }

    fn find_turn(&mut self, i: usize, step: isize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(s) = chat.search.as_mut().filter(|s| s.visible) else {
            return;
        };
        if !s.hits.is_empty() {
            s.current = (s.current as isize + step).rem_euclid(s.hits.len() as isize) as usize;
            let n = s.hits[s.current];
            let focus = s.field.focus_handle(cx);
            chat.viewport.line.clear();
            chat.marks.jump = None;
            self.ai.jump = None;
            self.reveal_chat_position(i, n, None, w, cx);
            focus.focus(w, cx)
        }
        cx.notify()
    }
    pub(super) fn message_search(&self, i: usize, cx: &Context<Self>) -> Option<Div> {
        let s = self
            .ai
            .chats
            .get(&i)?
            .search
            .as_ref()
            .filter(|s| s.visible)?;
        let count = if s.hits.is_empty() {
            "0".into()
        } else {
            format!("{}/{}", s.current + 1, s.hits.len())
        };
        let button = |id: &'static str, label: &'static str, step, cx: &Context<Self>| {
            Button::new(id)
                .small()
                .ghost()
                .label(label)
                .on_click(cx.listener(move |ws, _, w, cx| ws.find_turn(i, step, w, cx)))
        };
        Some(
            h_flex()
                .w_full()
                .flex_none()
                .px_3()
                .py_1()
                .gap_1()
                .bg(self.p.panel)
                .border_b_1()
                .border_color(self.p.line)
                .child(div().flex_1().min_w_0().child(Input::new(&s.field).small()))
                .child(
                    div()
                        .px_1()
                        .text_size(px(13.))
                        .text_color(self.p.muted)
                        .child(count),
                )
                .child(button("previous-match", "↑", -1, cx))
                .child(button("next-match", "↓", 1, cx)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn each_matching_turn_appears_once_in_order() {
        let turns = [
            json!({"Question":"TeX + 速度","Answer":"tex +"}),
            json!({"Answer":"TEX +","Collapsed":true}),
            json!({"Answer":"TeX 速度","Draft":"TeX +"}),
        ];
        assert_eq!(matches(&turns, " tEx + "), [0, 1]);
        assert_eq!(matches(&turns, "速度"), [0, 2]);
        assert!(matches(&turns, "  ").is_empty());
    }
}
