mod decision;
mod form;
mod library;
mod profiles;
mod send;
mod store;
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
    book: Option<Book>,
    library: Option<library::Library>,
    manager: Option<Entity<profiles::Manager>>,
    connection: Option<send::Connection>,
    chats: HashMap<usize, Chat>,
    timer: Option<Task<()>>,
}
struct Chat {
    composer: Entity<EditorState>,
    _subscription: Subscription,
    rows: Vec<Row>,
    scroll: ScrollHandle,
    unlock: Option<usize>,
    pending: Option<(usize, String)>,
    status: String,
}
struct Row {
    form: Schema,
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
        indices.sort_by_key(|&i| std::cmp::Reverse(text(&b.rows()[i]["Body"]["LastSend"])));
        indices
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
        if self.chats[&i].pending.is_none() {
            self.chats.remove(&i);
        }
    }
}
fn selected(entry: &Value) -> bool {
    entry["AttachmentSelection"]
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
                && origin["TurnId"] == turn["Id"]
                && origin["FieldId"] == id.as_str()
                && (!form.waiting
                    || origin["InputSegmentId"].is_null()
                    || array(&turn["PendingInputSegmentIds"]).contains(&origin["InputSegmentId"]))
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
            if form.locked || segment.frozen.is_some() {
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
        Self { form, fields }
    }
}
impl Workspace {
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
        if self.ai.chats.contains_key(&i) {
            return Ok(());
        }
        let b = self.ai.book.as_mut().unwrap();
        b.load(i)?;
        let interrupted = b
            .turns(i)
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                t["EndReason"] == "input-resuming"
                    || (t["EndReason"].is_null()
                        && t["Incomplete"] == true
                        && t["AnsweredAt"].is_null())
            })
            .map(|(n, _)| n)
            .collect::<Vec<_>>();
        for n in interrupted {
            let t = &mut b.edit_turns(i)[n];
            t["EndReason"] = json!("program");
            t["InputAttemptId"] = Value::Null;
            t["EndedAt"] = array(&t["InputReplies"])
                .last()
                .map_or_else(|| t["SentAt"].clone(), |r| r["At"].clone());
        }
        let composer = cx.new(|cx| {
            EditorState::new(w, cx)
                .line_number(true)
                .soft_wrap(true)
                .default_value(text(&b.header(i)["Draft"]).to_string())
        });
        let sub = cx.subscribe_in(
            &composer,
            w,
            move |this, e, event: &input::InputEvent, _, cx| {
                if matches!(event, input::InputEvent::Change) {
                    let draft = e.read(cx).value().to_string();
                    let book = this.ai.book.as_mut().unwrap();
                    if text(&book.header(i)["Draft"]) != draft {
                        book.edit_header(i)["Draft"] = json!(draft);
                        this.save_chat_later(cx)
                    }
                }
            },
        );
        let rows = (0..b.turns(i).len())
            .map(|n| Row::new(i, n, b, w, cx))
            .collect();
        self.ai.chats.insert(
            i,
            Chat {
                composer,
                _subscription: sub,
                rows,
                scroll: ScrollHandle::new(),
                unlock: None,
                pending: None,
                status: String::new(),
            },
        );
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
        row.form.values.insert(key.into(), value.clone());
        let turn = &mut self.ai.book.as_mut().unwrap().edit_turns(i)[n];
        turn[DRAFT][key] = json!(value);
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
        chat.unlock = None;
        let row = Row::new(i, n, self.ai.book.as_ref().unwrap(), w, cx);
        if n == chat.rows.len() {
            chat.rows.push(row)
        } else {
            chat.rows[n] = row
        }
        cx.notify()
    }
    fn reopen_form(&mut self, i: usize, n: usize, w: &mut Window, cx: &mut Context<Self>) {
        let b = self.ai.book.as_mut().unwrap();
        let turns = b.turns(i);
        let marker =
            form::latest(turns, text(&turns[n]["Id"])).map_or(json!(""), |(t, _)| t["Id"].clone());
        let turn = &mut b.edit_turns(i)[n];
        turn[form::REOPEN] = marker;
        for (k, v) in &self.ai.chats[&i].rows[n].form.values {
            if turn[DRAFT][k].is_null() {
                turn[DRAFT][k] = json!(v)
            }
        }
        self.rebuild_row(i, n, w, cx);
        self.save_chat_later(cx);
    }
    fn toggle_attachment(&mut self, i: usize, idx: usize, on: bool, cx: &mut Context<Self>) {
        let b = self.ai.book.as_mut().unwrap();
        b.edit_header(i)["Entries"][idx]["AttachmentSelection"] = json!(on);
        for (n, row) in self
            .ai
            .chats
            .get_mut(&i)
            .unwrap()
            .rows
            .iter_mut()
            .enumerate()
        {
            refresh_files(&mut row.form, b.header(i), &b.turns(i)[n])
        }
        self.save_chat_later(cx)
    }
    fn add_path(
        &mut self,
        i: usize,
        origin: Option<(usize, String, String, String)>,
        folder: bool,
        cx: &mut Context<Self>,
    ) {
        let dialog = FileDialog::new().set_directory(&self.project.root);
        let Some(chosen) = (if folder {
            dialog.pick_folders()
        } else {
            dialog.pick_files()
        }) else {
            return;
        };
        let b = self.ai.book.as_mut().unwrap();
        let mut entry = json!({"Id":uid(),"EntryKind":"attachment","Title":"附件","Question":"","Selected":true,"Files":[]});
        if let Some((n, id, label, seg)) = origin {
            entry[ORIGIN] = json!({"Version":1,"ConversationId":b.id(i),"ConversationTitle":b.header(i)["Title"],"TurnId":b.turns(i)[n]["Id"],"TurnNumber":n+1,"FieldId":id,"Purpose":label,"InputSegmentId":seg})
        }
        for path in chosen {
            let mut name = path.to_string_lossy().into_owned();
            let kind = if folder { "directory" } else { "file" };
            if folder && !name.ends_with('\\') {
                name.push('\\')
            }
            let mut f = json!({"Name":name,"ReferencePath":name,"MimeType":format!("application/vnd.texeed.{kind}-reference"),"Base64":"","ReferenceKind":kind});
            if folder {
                f["FolderPath"] = json!(name)
            }
            entry["Files"].as_array_mut().unwrap().push(f)
        }
        let h = b.edit_header(i);
        if h["Entries"].is_null() {
            h["Entries"] = json!([])
        }
        let Some(list) = h["Entries"].as_array_mut() else {
            self.message = "附件列表损坏".into();
            cx.notify();
            return;
        };
        list.push(entry);
        let idx = list.len() - 1;
        self.toggle_attachment(i, idx, true, cx)
    }
}
