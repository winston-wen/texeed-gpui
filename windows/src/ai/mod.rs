mod activity;
mod annotation;
mod attachments;
mod branch;
mod branch_links;
mod budget;
mod composer;
mod context;
mod decision;
mod document;
mod equations;
mod find;
mod folding;
mod form;
mod grading;
mod graph;
mod host;
mod json_text;
mod library;
mod live;
mod marks;
mod mention;
mod models;
mod oauth;
mod paste;
mod profiles;
mod proofread;
mod queue;
mod reading;
mod revision;
mod sections;
mod send;
mod store;
mod transport;
mod turn;
mod typography;
mod unlock;
mod view;

use super::*;
use form::{DRAFT, Schema, array, text};
use input::InputState;
use serde_json::{Value, json};
use std::collections::HashMap;
use store::{Book, now, uid};
use unicode_segmentation::UnicodeSegmentation;

const ORIGIN: &str = "__texeed_form_attachment_origin_v1";
#[derive(Default)]
pub struct Session {
    pub(crate) shell: Option<(String, std::sync::Arc<std::sync::atomic::AtomicBool>)>,
    preview: Option<math::Preview>,
    jump: Option<math::Location>,
    fold_press: Option<folding::Press>,
    graph: graph::Selection,
    notes: annotation::Notes,
    pasted: paste::Thumbnails,
    source: Option<usize>,
    pub(crate) tray: Option<context::Tray>,
    book: Option<Book>,
    library: Option<library::Library>,
    popup: Option<view::Menu>,
    manager: Option<Entity<profiles::Manager>>,
    connection: Option<send::Connection>,
    models: models::Models,
    chats: HashMap<usize, Chat>,
    timer: Option<Task<()>>,
}
struct Chat {
    panel_focus: FocusHandle,
    mentions: mention::State,
    search: Option<find::Search>,
    snapshot: Option<(usize, usize)>,
    details: HashMap<(usize, usize), activity::Details>,
    grants: std::collections::HashSet<String>,
    writing: Option<Entity<EditorState>>,

    exclude_source: bool,
    revisions: HashMap<usize, revision::Editing>,
    marks: marks::Shelf,
    links: Option<std::sync::Arc<branch_links::Links>>,
    panel_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    height: composer::Height,
    composer: Entity<EditorState>,
    _subscription: Subscription,
    rows: Vec<Row>,
    traversal: view::Traversal,
    viewport: reading::Reading,
    lock_focus: Option<(usize, (usize, usize))>,
    unlock: Option<unlock::Prompt>,
    pending: Option<(usize, String)>,
    status: String,
    reading: usize,
    form_reads: attachments::FormReads,
    abort: Option<futures_channel::oneshot::Sender<()>>,
    live: String,
    edit_queue: Option<(String, Entity<input::TextareaState>)>,
}
struct Row {
    grids: view::Grids,
    live: live::Preview,
    math: Option<math::Equations>,
    form: Schema,
    retry: Option<FocusHandle>,
    fold: [FocusHandle; 3],
    locks: HashMap<(usize, usize), unlock::Gate>,
    fields: HashMap<(usize, usize), (Field, Subscription)>,
}
enum Field {
    Single(Entity<InputState>),
    Multi(Entity<EditorState>),
}
impl Session {
    pub fn open(dir: &Path) -> Result<Self> {
        let path = storage::home()
            .join("ai/projects")
            .join(format!("{}.db", history::id(dir)));
        Ok(Self {
            connection: send::Connection::read().ok().flatten(),
            book: Some(Book::open(path)?),
            ..Self::default()
        })
    }
    pub fn flush(&mut self) -> Result<()> {
        self.timer = None;
        if let Some(b) = &mut self.book {
            b.save()?
        }
        Ok(())
    }
    pub fn active_id(&self) -> Option<&str> {
        let book = self.book.as_ref()?;
        (0..book.rows().len())
            .find(|&i| book.active(i))
            .map(|i| book.id(i))
    }
    pub fn ids(&self) -> Vec<String> {
        self.book
            .as_ref()
            .map(|b| (0..b.rows().len()).map(|i| b.id(i).into()).collect())
            .unwrap_or_default()
    }
    pub fn find(&self, id: &str) -> Option<usize> {
        let b = self.book.as_ref()?;
        if id.is_empty() {
            return None;
        }
        (0..b.rows().len()).find(|&i| b.id(i) == id)
    }
    pub fn recent(&self) -> Vec<usize> {
        let Some(b) = &self.book else { return vec![] };
        let mut indices = (0..b.rows().len())
            .filter(|&i| b.rows()[i]["Body"]["LastSend"].is_string())
            .collect::<Vec<_>>();
        indices.sort_by_cached_key(|&i| {
            std::cmp::Reverse(store::instant(text(&b.rows()[i]["Body"]["LastSend"])))
        });
        indices
    }
    pub(crate) fn tab_indicator(&self, k: Key, cx: &App) -> Option<AnyElement> {
        let Key::Chat(i) = k else { return None };
        let chat = self.chats.get(&i)?;
        (chat.pending.is_some() || chat.rows.iter().rev().any(|r| r.form.waiting)).then(|| {
            live::Lamp(
                cx.global::<palette::themes::Definition>().colors["ChatThinking"],
                10.,
            )
            .into_any_element()
        })
    }
    pub(crate) fn tab_title(&self, i: usize) -> Option<String> {
        let row = self.book.as_ref()?.rows().get(i)?;
        let title = text(&row["Header"]["Title"]);
        Some(if title.is_empty() {
            "新对话".to_owned()
        } else {
            title.to_owned()
        })
    }
    pub fn recent_hint(&self, i: usize) -> Option<String> {
        let row = self.book.as_ref()?.rows().get(i)?;
        Some(format!(
            "{}\n最后发送：{}",
            text(&row["Header"]["Title"]),
            folding::stamp(&row["Body"]["LastSend"])
        ))
    }
    pub fn title(&self, i: usize) -> String {
        let title = text(&self.book.as_ref().unwrap().header(i)["Title"]);
        let mut parts = title.graphemes(true);
        let mut label = parts.by_ref().take(15).collect::<String>();
        if parts.next().is_some() {
            label.push('…')
        }
        if label.is_empty() {
            "新对话".into()
        } else {
            label
        }
    }
    pub fn focused_chat(&self, w: &Window, cx: &App) -> Option<usize> {
        self.chats
            .iter()
            .find_map(|(&i, chat)| chat.panel_focus.contains_focused(w, cx).then_some(i))
    }
    pub fn composer_focused(&self, i: usize, w: &Window, cx: &App) -> bool {
        self.chats
            .get(&i)
            .is_some_and(|chat| chat.composer.read(cx).focus_handle(cx).is_focused(w))
    }
    pub fn select(&mut self, i: usize) {
        self.book.as_mut().unwrap().select(i);
    }
    pub fn focus(&mut self, i: usize, w: &mut Window, cx: &mut App) {
        self.select(i);
        self.chats[&i]
            .composer
            .read(cx)
            .focus_handle(cx)
            .focus(w, cx)
    }
    pub fn close(&mut self, i: usize) {
        self.notes.close(i);
        if self.tray.as_ref().is_some_and(|v| v.chat == i) {
            self.tray = None
        }
        if self.chats[&i].pending.is_none() {
            self.chats.remove(&i);
        }
    }
}
fn selected(entry: &Value) -> bool {
    let key = if context::reference(entry) {
        "ReferenceSelection"
    } else {
        "AttachmentSelection"
    };
    entry[key]
        .as_bool()
        .or(entry["Selected"].as_bool())
        .unwrap_or(true)
}
fn paths(entry: &Value) -> impl Iterator<Item = &str> {
    array(&entry["Files"])
        .iter()
        .filter_map(|f| f["FolderPath"].as_str().or(f["Name"].as_str()))
}
fn refresh_files(form: &mut Schema, header: &Value, turn: &Value) {
    if form.locked {
        return;
    }
    for (id, files) in &mut form.files {
        files.clear();
        for entry in array(&header["Entries"]) {
            let origin = &entry[ORIGIN];
            if selected(entry)
                && attachments::matches_form(entry, header, turn)
                && origin["FieldId"] == id.as_str()
            {
                files.extend(paths(entry).map(String::from));
            }
        }
    }
}
impl Row {
    fn new(i: usize, n: usize, b: &Book, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let turns = b.turns(i);
        let turn = &turns[n];
        let mut form = Schema::read(turn, turns);
        refresh_files(&mut form, b.header(i), turn);
        let mut fields = HashMap::new();
        for (s, segment) in form.segments.iter().enumerate() {
            if segment.frozen.is_some() {
                continue;
            }
            for c in &segment.controls {
                if !matches!(c.kind(), "text" | "textarea") {
                    continue;
                }
                let key = c.key.clone();
                let initial = form.values[&key].clone();
                let slot = (s, c.range.start);
                let pair = if c.kind() == "textarea" && c.block {
                    let e = cx.new(|cx| {
                        EditorState::new(w, cx)
                            .line_number(true)
                            .reserve_gutter_rows(3)
                            .scroll_beyond_last_line(Some(0))
                            .soft_wrap(true)
                            .default_value(initial)
                    });
                    let sub =
                        cx.subscribe_in(&e, w, move |this, e, event: &input::InputEvent, w, cx| {
                            if matches!(event, input::InputEvent::Change) {
                                this.form_change(i, n, &key, e.read(cx).value().to_string(), w, cx)
                            }
                        });
                    (Field::Multi(e), sub)
                } else {
                    let e = cx.new(|cx| InputState::new(w, cx).default_value(initial));
                    let sub =
                        cx.subscribe_in(&e, w, move |this, e, event: &input::InputEvent, w, cx| {
                            if matches!(event, input::InputEvent::Change) {
                                this.form_change(i, n, &key, e.read(cx).value().to_string(), w, cx)
                            }
                        });
                    (Field::Single(e), sub)
                };
                fields.insert(slot, pair);
            }
        }
        let locks = unlock::gates(&form, &fields, i, n, w, cx);
        let retry = send::can_retry(turns, n).then(|| cx.focus_handle());
        Self {
            grids: Default::default(),
            live: live::Preview::default(),
            math: math::Equations::new(
                cx.weak_entity(),
                i,
                n,
                form.segments.iter().map(|s| s.text.as_str()),
            ),
            form,
            fields,
            locks,
            fold: std::array::from_fn(|_| cx.focus_handle()),
            retry,
        }
    }
}
impl Workspace {
    pub(crate) fn math_ready(
        &mut self,
        i: usize,
        n: usize,
        identity: &std::sync::Arc<()>,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get(&i) else {
            return;
        };
        if chat.revisions.get(&n).is_some_and(|d| d.owns(identity))
            || chat.rows.get(n).is_some_and(|r| r.live.owns(identity))
            || chat
                .rows
                .get(n)
                .and_then(|row| row.math.as_ref())
                .is_some_and(|e| e.owns(identity))
        {
            if let Some(row) = chat.rows.get(n) {
                row.grids.invalidate();
            }
            let item = folding::visible(&chat.viewport.items, n);
            chat.viewport.list.remeasure_items(item..item + 1);
            self.resume_unlock(i, n, cx);
            cx.notify()
        }
    }
    pub fn new_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let Some(book) = &mut self.ai.book else {
            anyhow::bail!("请先打开项目。")
        };
        let group = self.layout.focused.and_then(|k| self.layout.owner(k));
        let reusable = group.and_then(|(_, g)| {
            g.keys.iter().find_map(|&k| {
                let Key::Chat(i) = k else { return None };
                let h = book.header(i);
                (book.turns(i).is_empty()
                    && text(&h["Draft"]).trim().is_empty()
                    && array(&h["Entries"]).is_empty()
                    && queue::visible(&h[queue::KEY]).next().is_none()
                    && h["ParentConversationId"].is_null())
                .then_some(i)
            })
        });
        let i = match reusable {
            Some(i) => i,
            None => book.create()?,
        };
        self.open_chat(i, w, cx)
    }
    pub fn open_chat(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        self.load_chat(i, w, cx)?;
        self.activate(Key::Chat(i), w, cx);
        self.ai.flush()?;
        self.refresh_history(false, w, cx);
        Ok(())
    }
    pub fn load_chat(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        typography::ensure(w, cx);
        if self.ai.chats.contains_key(&i) {
            return Ok(());
        }
        let b = self.ai.book.as_mut().unwrap();
        b.load(i)?;
        models::Models::initialize(b, i, self.ai.connection.as_ref());
        let interrupted = b
            .turns(i)
            .iter()
            .enumerate()
            .filter(|(_, t)| store::interrupted(t))
            .map(|(n, _)| n)
            .collect::<Vec<_>>();
        for n in interrupted {
            let t = &mut b.edit_turns(i)[n];
            activity::interrupt(t);
            t["EndReason"] = json!("program");
            t["InputAttemptId"] = Value::Null;
            t["EndedAt"] = array(&t["InputReplies"])
                .last()
                .map_or_else(|| t["SentAt"].clone(), |r| r["At"].clone());
        }
        queue::restore(b, i);
        let composer = cx.new(|cx| {
            EditorState::new(w, cx)
                .minimum_editor_rows(1)
                .auto_close(false)
                .line_number(true)
                .reserve_gutter_rows(3)
                .scroll_beyond_last_line(Some(0))
                .soft_wrap(true)
                .default_value(text(&b.header(i)["Draft"]).to_string())
        });
        let sub = cx.subscribe_in(
            &composer,
            w,
            move |this, e, event: &input::InputEvent, w, cx| {
                if this
                    .ai
                    .chats
                    .get(&i)
                    .is_some_and(|chat| &chat.composer == e)
                {
                    this.composer_event(i, event, w, cx);
                }
            },
        );
        let rows: Vec<_> = (0..b.turns(i).len())
            .map(|n| Row::new(i, n, b, w, cx))
            .collect();

        let status = if rows.iter().any(|r| !r.form.ambiguous.is_empty()) {
            "旧表单有不同类型共用同一字段标识，旧值已保留但无法自动归属。请检查并重新填写。"
                .to_owned()
        } else {
            String::new()
        };
        self.ai.chats.insert(
            i,
            Chat {
                panel_focus: cx.focus_handle(),
                mentions: Default::default(),
                search: None,
                snapshot: None,
                details: Default::default(),
                grants: Default::default(),
                writing: None,
                exclude_source: false,
                revisions: HashMap::new(),
                marks: marks::Shelf::new(b, i, &rows),
                links: branch_links::Links::build(b, i, &rows),
                composer,
                panel_bounds: Default::default(),
                height: Default::default(),
                _subscription: sub,
                traversal: Default::default(),
                viewport: reading::Reading::new(b, i, &rows, cx)?,
                rows,
                lock_focus: None,
                unlock: None,
                pending: None,
                status,
                reading: 0,
                form_reads: Default::default(),
                abort: None,
                live: String::new(),
                edit_queue: None,
            },
        );
        self.load_models(cx);
        Ok(())
    }
    fn save_chat_later(&mut self, cx: &mut Context<Self>) {
        let delay = cx
            .background_executor()
            .timer(std::time::Duration::from_millis(260));
        self.ai.timer = Some(cx.spawn(async move |this, cx| {
            delay.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(book) = &mut this.ai.book
                    && let Err(e) = book.save()
                {
                    this.message = format!("保存 AI 草稿失败。{e:#}");
                    cx.notify()
                }
            });
        }));
        cx.notify()
    }
    fn form_change(
        &mut self,
        i: usize,
        n: usize,
        key: &str,
        value: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let row = &mut self.ai.chats.get_mut(&i).unwrap().rows[n];
        if row.form.locked || row.form.values.get(key) == Some(&value) {
            return;
        }
        row.form.assigned(key);
        row.form.values.insert(key.into(), value.clone());
        let turn = &mut self.ai.book.as_mut().unwrap().edit_turns(i)[n];
        turn[DRAFT][key] = json!(value);
        row.form.feedback.remove(key);
        grading::invalidate(turn, key);
        for (&(s, at), (field, _)) in &row.fields {
            if !row.form.segments[s]
                .controls
                .iter()
                .any(|c| c.range.start == at && c.key == key)
            {
                continue;
            }
            match field {
                Field::Single(e) if e.read(cx).value().as_ref() != value => {
                    e.update(cx, |e, cx| e.set_value(value.clone(), w, cx))
                }
                Field::Multi(e) if e.read(cx).value().as_ref() != value => {
                    e.update(cx, |e, cx| e.set_value(value.clone(), w, cx))
                }
                _ => (),
            }
        }
        self.save_chat_later(cx)
    }
    fn rebuild_row(&mut self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let chat = self.ai.chats.get_mut(&i).unwrap();
        if chat.unlock.as_ref().is_some_and(|u| u.turn == n) {
            chat.unlock = None;
        }
        let mut row = Row::new(i, n, self.ai.book.as_ref().unwrap(), w, cx);
        if n == chat.rows.len() {
            let count = chat.viewport.items.len();
            std::rc::Rc::make_mut(&mut chat.viewport.items).push(folding::Item::single(n));
            chat.viewport.list.splice(count..count, 1);
            chat.rows.push(row)
        } else {
            let ix = folding::visible(&chat.viewport.items, n);
            chat.viewport.list.remeasure_items(ix..ix + 1);
            // Form submissions and manual unlocks rebuild the controls. Reuse
            // offsets only while the same source tables occupy those slots.
            let previous = &mut chat.rows[n];
            if row.form.segments.len() == previous.form.segments.len()
                && row
                    .form
                    .segments
                    .iter()
                    .zip(&previous.form.segments)
                    .all(|(a, b)| a.id == b.id && a.text == b.text)
            {
                row.grids = std::mem::take(&mut previous.grids);
                row.grids.invalidate();
            }
            *previous = row
        }
        if let Some(s) = &mut chat.search {
            s.refresh(self.ai.book.as_ref().unwrap().turns(i), cx)
        }
        cx.notify()
    }
    fn toggle_attachment(&mut self, i: usize, idx: usize, on: bool, cx: &mut Context<Self>) {
        let b = self.ai.book.as_mut().unwrap();
        let e = &mut b.edit_header(i)["Entries"][idx];
        let key = if context::reference(e) {
            "ReferenceSelection"
        } else {
            "AttachmentSelection"
        };
        e[key] = json!(on);
        self.update_files(i, cx)
    }
    fn update_files(&mut self, i: usize, cx: &mut Context<Self>) {
        let b = self.ai.book.as_mut().unwrap();
        for (n, row) in self
            .ai
            .chats
            .get_mut(&i)
            .unwrap()
            .rows
            .iter_mut()
            .enumerate()
        {
            let marked = row
                .form
                .feedback
                .keys()
                .filter_map(|k| k.strip_prefix("file:"))
                .map(|id| (id.to_owned(), row.form.files.get(id).cloned()))
                .collect::<Vec<_>>();
            refresh_files(&mut row.form, b.header(i), &b.turns(i)[n]);
            for (id, prev) in marked {
                if prev.as_ref() != row.form.files.get(&id) {
                    let k = format!("file:{id}");
                    grading::invalidate(&mut b.edit_turns(i)[n], &k);
                    row.form.feedback.remove(&k);
                }
            }
        }
        self.save_chat_later(cx)
    }
}

impl Session {
    pub(crate) fn cancel_read_jump(&mut self, i: usize) {
        if let Some(chat) = self.chats.get_mut(&i) {
            chat.marks.jump = None;
            chat.viewport.line.clear();
        }
    }
    pub fn read_scroll(&self, i: usize) -> Option<&ListState> {
        self.chats.get(&i).map(|c| &c.viewport.list)
    }
}
