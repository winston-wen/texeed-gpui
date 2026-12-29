//! A live path grant only comes from a deliberate selection. Text copied or
//! typed into the editor can never grant access to another file on its own.
use super::*;

pub(super) const TOKEN: &str = "__texeed_mention_token_v1";
fn prefix(c: char) -> bool {
    c.is_whitespace() || matches!(c, '(' | '[')
}
fn query(s: &str, caret: usize) -> Option<(usize, String)> {
    let s = s.get(..caret)?;
    let (left, tail) = s.rsplit_once('@')?;
    if left.chars().next_back().is_some_and(|c| !prefix(c)) {
        return None;
    }
    let fragment = if let Some(rest) = tail.strip_prefix('"') {
        if rest.contains(['"', '\r', '\n']) {
            return None;
        }
        rest
    } else {
        if tail.contains(char::is_whitespace) {
            return None;
        }
        tail
    };
    Some((left.len(), fragment.replace('\\', "/")))
}
fn count(s: &str, token: &str) -> usize {
    if token.is_empty() {
        return 0;
    }
    s.match_indices(token)
        .filter(|(at, _)| {
            s[..*at].chars().next_back().is_none_or(prefix)
                && s[*at + token.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| c.is_whitespace() || matches!(c, ',' | '.' | ')' | ']'))
        })
        .count()
}
pub(super) fn detach(entry: &mut Value) {
    if let Some(o) = entry.as_object_mut() {
        o.remove(TOKEN);
    }
}

struct PathChoice {
    name: String,
    folder: bool,
    search: String,
}
impl PathChoice {
    fn label(&self) -> String {
        if self.folder {
            format!("{}/", self.name)
        } else {
            self.name.clone()
        }
    }
    fn token(&self) -> String {
        let label = self.label();
        if label.contains(char::is_whitespace) {
            format!("@\"{label}\"")
        } else {
            format!("@{label}")
        }
    }
}
#[derive(Default)]
struct Popup {
    loading: Option<Task<()>>,
    items: Vec<PathChoice>,
    rows: Vec<usize>,
    selected: usize,
    scroll: ScrollHandle,
    filter: String,
}
impl Popup {
    fn filter(&mut self, fragment: String) {
        self.filter = fragment;
        let lower = self.filter.to_lowercase();
        self.rows = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, e)| e.search.contains(&lower))
            .take(12)
            .map(|(i, _)| i)
            .collect();
        self.selected = 0;
        self.scroll.set_offset(Default::default());
    }
}
#[derive(Default)]
pub(super) struct State {
    popup: Option<Box<Popup>>,
    removed: Vec<(usize, Value)>,
    replay: bool,
}
impl State {
    pub(super) fn reset_history(&mut self) {
        self.removed.clear();
        self.replay = false;
    }

    fn reconcile(&mut self, header: &mut Value, after: &str) {
        let replay = std::mem::take(&mut self.replay);
        let before = text(&header["Draft"]);
        if self.removed.is_empty()
            && !array(&header["Entries"])
                .iter()
                .any(|e| e[TOKEN].is_string())
        {
            return;
        }
        let mut added = HashMap::new();
        for (_, e) in &self.removed {
            let token = text(&e[TOKEN]);
            added
                .entry(token.to_owned())
                .or_insert_with(|| count(after, token).saturating_sub(count(before, token)));
        }
        let Some(entries) = header["Entries"].as_array_mut() else {
            return;
        };
        // A hand-typed token invalidates the pending undo record, including
        // when the user types exactly the same spelling as an earlier grant.
        self.removed.sort_by_key(|(index, _)| *index);
        self.removed.retain_mut(|(index, e)| {
            let Some(n) = added.get_mut(text(&e[TOKEN])).filter(|v| **v > 0) else {
                return true;
            };
            if !replay {
                return false;
            }
            if count(after, text(&e[TOKEN]))
                <= entries.iter().filter(|v| v[TOKEN] == e[TOKEN]).count()
            {
                return true;
            }
            *n -= 1;
            entries.insert((*index).min(entries.len()), e.take());
            false
        });
        let mut remaining = HashMap::new();
        let previous = self.removed.len();
        let mut i = 0;
        while i < entries.len() {
            let token = text(&entries[i][TOKEN]);
            if !token.is_empty() {
                let n = remaining
                    .entry(token.to_owned())
                    .or_insert_with(|| count(after, token));
                if *n == 0 {
                    let position = i + (self.removed.len() - previous);
                    self.removed.push((position, entries.remove(i)));
                    continue;
                }
                *n -= 1;
            }
            i += 1;
        }
    }
}

fn editor_query(chat: &Chat, w: &Window, cx: &App) -> Option<(usize, String)> {
    let editor = chat.composer.read(cx);
    if !editor.focus_handle(cx).is_focused(w) || editor.is_composing() {
        return None;
    }
    query(&editor.value(), editor.cursor())
}
impl Workspace {
    pub(super) fn mention_replay(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        if chat.mentions.removed.is_empty() {
            return;
        }
        chat.mentions.replay = true;
        // An empty undo stack emits no Change. Do not leave authorization
        // pending for the next edit.
        let owner = chat.composer.clone();
        let before = owner.read(cx).value();
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |ws, cx| {
                if let Some(c) = ws.ai.chats.get_mut(&i).filter(|c| c.composer == owner)
                    && owner.read(cx).value() == before
                {
                    c.mentions.replay = false
                }
            });
        });
    }

    pub(super) fn composer_event(
        &mut self,
        i: usize,
        event: &input::InputEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let chat = self.ai.chats.get_mut(&i).unwrap();
        if matches!(event, input::InputEvent::Blur) {
            if chat.mentions.popup.take().is_some() {
                cx.notify()
            }
            return;
        }
        if !matches!(event, input::InputEvent::Change) {
            return;
        }
        let draft = chat.composer.read(cx).value();
        let book = self.ai.book.as_mut().unwrap();
        let changed = text(&book.header(i)["Draft"]) != draft.as_ref();
        if changed {
            let h = book.edit_header(i);
            if chat.pending.is_none() || !draft.is_empty() {
                chat.mentions.reconcile(h, &draft);
            }
            h["Draft"] = json!(draft.to_string());
            self.save_chat_later(cx);
        }
        let chat = self.ai.chats.get_mut(&i).unwrap();
        let Some((_, fragment)) = editor_query(chat, w, cx) else {
            if chat.mentions.popup.take().is_some() {
                cx.notify()
            }
            return;
        };
        if let Some(p) = chat.mentions.popup.as_mut() {
            p.filter(fragment);
            cx.notify();
            return;
        }
        let root = self.project.root.clone();
        let owner = chat.composer.entity_id();
        let load = cx.background_executor().spawn(async move {
            host::mention_catalog(&root)
                .unwrap_or_default()
                .into_iter()
                .map(|(name, folder)| PathChoice {
                    search: name.to_lowercase(),
                    name,
                    folder,
                })
                .collect::<Vec<_>>()
        });
        let loading = cx.spawn_in(w, async move |this, cx| {
            let items = load.await;
            let _ = this.update_in(cx, move |ws, w, cx| {
                let Some(chat) = ws
                    .ai
                    .chats
                    .get_mut(&i)
                    .filter(|c| c.composer.entity_id() == owner)
                else {
                    return;
                };
                let Some((_, filter)) = editor_query(chat, w, cx) else {
                    chat.mentions.popup = None;
                    return;
                };
                let Some(p) = chat.mentions.popup.as_mut() else {
                    return;
                };
                p.loading = None;
                p.items = items;
                p.filter(filter);
                cx.notify()
            });
        });
        chat.mentions.popup = Some(Box::new(Popup {
            loading: Some(loading),
            filter: fragment,
            ..Default::default()
        }));
    }

    fn choose_path(&mut self, i: usize, row: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(p) = chat.mentions.popup.take() else {
            return;
        };
        cx.notify();
        let Some((start, filter)) = editor_query(chat, w, cx) else {
            return;
        };
        let Some(item) = p
            .rows
            .get(row)
            .map(|n| &p.items[*n])
            .filter(|_| p.filter == filter)
        else {
            return;
        };
        let path = self.project.root.join(item.name.replace('/', "\\"));
        let kind = if item.folder {
            attachments::Kind::Directory
        } else {
            attachments::Kind::File
        };
        let Ok(file) = attachments::prepare(&attachments::root(), &path, kind) else {
            chat.status = "所选路径已不存在。".into();
            return;
        };
        let token = item.token();
        let entry = json!({"Id":uid(),"EntryKind":"attachment","Title":format!("路径引用：{}",text(&file["Name"])),"Selected":true,"Question":"","Files":[file],TOKEN:token});
        let h = self.ai.book.as_mut().unwrap().edit_header(i);
        if h["Entries"].is_null() {
            h["Entries"] = json!([]);
        }
        let Some(entries) = h["Entries"].as_array_mut() else {
            self.message = "附件列表损坏".into();
            return;
        };
        chat.composer.update(cx, |e, cx| {
            e.begin_undo_group();
            e.set_selected_range(start..e.cursor(), cx);
            e.replace(format!("{token} "), w, cx);
            e.end_undo_group();
        });
        entries.push(entry);
        self.save_chat_later(cx);
    }

    pub(crate) fn mention_key(
        &mut self,
        key: &Keystroke,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Key::Chat(i)) = self.layout.focused else {
            return false;
        };
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return false;
        };
        let Some(p) = chat.mentions.popup.as_mut() else {
            return false;
        };
        let editor = chat.composer.read(cx);
        if !editor.focus_handle(cx).is_focused(w) || editor.is_composing() {
            return false;
        }
        if key.key == "escape" {
            let shown = !p.rows.is_empty();
            chat.mentions.popup = None;
            cx.notify();
            return shown;
        }
        if key.modifiers.modified() || p.rows.is_empty() {
            return false;
        }
        match key.key.as_str() {
            "up" | "down" => {
                p.selected = if key.key == "up" {
                    p.selected.saturating_sub(1)
                } else {
                    (p.selected + 1).min(p.rows.len() - 1)
                };
                p.scroll.scroll_to_item(p.selected);
                cx.notify()
            }
            "tab" | "enter" => {
                let n = p.selected;
                self.choose_path(i, n, w, cx)
            }
            _ => return false,
        }
        true
    }

    pub(super) fn mention_menu(&self, i: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.ai.chats.get(&i)?.mentions.popup.as_ref()?;
        if p.rows.is_empty() {
            return None;
        }
        let colors = self.p;
        let list = div()
            .id(("mention-list", i))
            .occlude()
            .min_w(px(260.))
            .max_w(px(520.))
            .max_h(px(220.))
            .bg(colors.panel)
            .rounded(px(5.))
            .shadow_md()
            .border_1()
            .border_color(colors.line)
            .p_1()
            .text_size(px(13.))
            .line_height(px(26.))
            .text_color(colors.ink)
            .track_scroll(&p.scroll)
            .overflow_y_scroll()
            .children(p.rows.iter().enumerate().map(|(row, &n)| {
                let label = p.items[n].label();
                div()
                    .id(("mention", row))
                    .cursor_pointer()
                    .px_2()
                    .rounded(px(4.))
                    .h(px(26.))
                    .truncate()
                    .when(p.selected == row, |d| d.bg(colors.selected))
                    .hover(move |d| d.bg(colors.hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |ws, _, w, cx| {
                            w.prevent_default();
                            cx.stop_propagation();
                            ws.choose_path(i, row, w, cx)
                        }),
                    )
                    .child(label)
            }));
        Some(
            deferred(
                anchored()
                    .anchor(Anchor::BottomLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(
                        div()
                            .child(list)
                            .child(gpui_component::scroll::Scrollbar::vertical(&p.scroll)),
                    ),
            )
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn query_and_token_boundaries() {
        let at_end = |s: &str| query(s, s.len()).map(|(_, q)| q);
        for s in [
            "user@example",
            "@abc def",
            "@\"abc def\"",
            "@\"abc\n",
            "中@x",
        ] {
            assert_eq!(at_end(s), None);
        }
        for (s, q) in [
            ("@", ""),
            ("(@a", "a"),
            ("[@a\\", "a/"),
            ("字 @\"abc d", "abc d"),
        ] {
            assert_eq!(at_end(s).as_deref(), Some(q));
        }
        assert_eq!(count("a@b @bc (@b) [@b] @b. @b, @b", "@b"), 5);
    }
    fn entry(id: &str, token: &str) -> Value {
        json!({"Id":id,"Files":[{"Name":"path"}],"Selected":false,"EntryKind":"attachment",TOKEN:token})
    }
    #[::core::prelude::v1::test]
    fn restored_grants_keep_identity_order_and_selection() {
        let mut s = State::default();
        let mut h = json!({"Draft":"@a @b @a ","Entries":[entry("1","@a"),entry("2","@b"),entry("3","@a")]});
        let original = h.clone();
        s.reconcile(&mut h, "@a ");
        assert_eq!(h["Entries"], json!([entry("1", "@a")]));
        h["Draft"] = json!("@a ");
        s.replay = true;
        s.reconcile(&mut h, "@a @b @a ");
        assert_eq!(h["Entries"], original["Entries"]);
        let (sent, kept) = attachments::take_selected(&h, &[], None).unwrap();
        assert!(sent.is_empty() && kept.len() == 3 && kept.iter().all(|e| e[TOKEN].is_null()));
        assert!(h["Entries"][0][TOKEN].is_string());
        s.reconcile(&mut h, "");
        h["Draft"] = json!("");
        s.reconcile(&mut h, "@a ");
        h["Draft"] = json!("@a ");
        s.replay = true;
        s.reconcile(&mut h, "@a @a ");
        assert_eq!(h["Entries"], json!([]));
    }
}
