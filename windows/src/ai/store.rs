//! Retain the original notebook schema. Header changes never materialize closed transcripts.
mod checkpoint;
use super::form::{array, text};
use anyhow::{Context, Result, ensure};
pub(crate) use checkpoint::{Journal, interrupted};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::PathBuf,
};

pub fn uid() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}
pub fn instant(raw: &str) -> Option<time::OffsetDateTime> {
    time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339).ok()
}
pub fn now() -> String {
    time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap()
}
fn revision(db: &Connection) -> Result<Option<String>> {
    Ok(db
        .query_row("SELECT value FROM catalog WHERE id=3", [], |row| row.get(0))
        .optional()?)
}

pub struct Book {
    path: PathBuf,
    revision: Option<String>,
    catalog: Value,
    loaded: BTreeMap<usize, Value>,
    changed: HashSet<usize>,
    dirty: bool,
    existing: bool,
}
impl Book {
    pub fn open(path: PathBuf) -> Result<Self> {
        let existing = path.try_exists()?;
        let mut b = Book {
            path,
            revision: None,
            catalog: json!({"ActiveConversationId":"","Conversations":[]}),
            loaded: BTreeMap::new(),
            changed: HashSet::new(),
            dirty: false,
            existing,
        };
        if existing {
            let mut conn = Connection::open(&b.path)?;
            let db = conn.transaction()?;
            let raw: String =
                db.query_row("SELECT value FROM catalog WHERE id=1", [], |r| r.get(0))?;
            b.catalog = serde_json::from_str(&raw)?;
            b.revision = revision(&db)?;
            db.commit()?;
        } else {
            let legacy = b.path.with_extension("json");
            if legacy.try_exists()? {
                let mut v: Value = serde_json::from_slice(&fs::read(legacy)?)?;
                let items = v["Conversations"]
                    .as_array_mut()
                    .context("无效的旧会话目录")?;
                b.catalog["ActiveConversationId"] = json!("");
                for mut header in items.drain(..) {
                    let mut body = json!({});
                    for k in ["Turns", "InheritedTurns"] {
                        body[k] = header
                            .as_object_mut()
                            .context("无效的旧会话")?
                            .remove(k)
                            .unwrap_or(json!([]));
                        ensure!(body[k].is_array(), "旧会话正文格式有误");
                    }
                    super::attachments::compat::body(&mut body);
                    b.add(header, body)?;
                }
                for (k, val) in v.as_object().unwrap() {
                    match k.as_str() {
                        "ActiveConversationId" => b.catalog[k] = val.clone(),
                        "Conversations" => (),
                        _ => b.catalog["AdditionalData"][k] = val.clone(),
                    }
                }
            }
        }
        let mut ids = HashSet::new();
        ensure!(
            b.catalog["Conversations"].is_array()
                && b.rows().iter().all(|r| {
                    let id = text(&r["Header"]["Id"]);
                    !id.is_empty() && ids.insert(id) && r["Body"].is_object()
                }),
            "会话索引缺失或重复"
        );
        for row in b.catalog["Conversations"].as_array_mut().unwrap() {
            super::attachments::compat::header(&mut row["Header"]);
            super::context::separate_pending(&mut row["Header"]);
        }
        Ok(b)
    }
    pub fn active(&self, i: usize) -> bool {
        self.catalog["ActiveConversationId"] == self.id(i)
    }
    pub fn sorted(&self) -> Vec<usize> {
        let mut indices = (0..self.rows().len())
            .filter(|&i| !self.rows()[i].is_null())
            .collect::<Vec<_>>();
        indices.sort_by_cached_key(|&i| {
            std::cmp::Reverse((
                instant(text(&self.rows()[i]["Body"]["LastSend"])),
                instant(text(&self.header(i)["UpdatedAt"])),
            ))
        });
        indices
    }
    /// Return only a plan. A nonempty search scans closed transcripts in a read
    /// transaction on the background executor, without installing their editors.
    pub fn search(&self, query: &str) -> impl FnOnce() -> Result<Vec<usize>> + Send + use<> {
        let path = self.path.clone();
        let query = query.trim().to_lowercase();
        let revision_token = self.revision.clone();
        let list = self
            .sorted()
            .into_iter()
            .map(|i| {
                (
                    i,
                    self.id(i).to_owned(),
                    text(&self.header(i)["Title"]).to_lowercase(),
                )
            })
            .collect::<Vec<_>>();
        move || {
            if query.is_empty() || list.is_empty() {
                return Ok(list.into_iter().map(|(i, _, _)| i).collect());
            }
            let mut db =
                Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            let tx = db.transaction()?;
            ensure!(revision(&tx)? == revision_token, "会话已更新，请刷新历史。");
            let mut stmt = tx.prepare("SELECT body FROM transcripts WHERE id=?")?;
            let mut found = vec![];
            for (i, id, title) in list {
                if title.contains(&query) {
                    found.push(i);
                    continue;
                }
                let raw: String = stmt.query_row([id], |r| r.get(0))?;
                let body: Value = serde_json::from_str(&raw)?;
                if array(&body["Turns"]).iter().any(|t| {
                    ["Question", "Answer"]
                        .iter()
                        .any(|&key| text(&t[key]).to_lowercase().contains(&query))
                }) {
                    found.push(i)
                }
            }
            Ok(found)
        }
    }
    fn encoded(catalog: &Value) -> String {
        if !array(&catalog["Conversations"]).iter().any(Value::is_null) {
            return catalog.to_string();
        }
        let mut next = catalog.clone();
        next["Conversations"]
            .as_array_mut()
            .unwrap()
            .retain(|row| !row.is_null());
        next.to_string()
    }
    pub fn rename(&mut self, i: usize, name: &str) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.encode_utf16().count() <= 200,
            "标题需为 1 至 200 个字符。"
        );
        let old = self.header(i)["Title"].clone();
        self.edit_header(i)["Title"] = json!(name);
        if let Err(e) = self.save() {
            self.edit_header(i)["Title"] = old;
            return Err(e);
        }
        Ok(())
    }
    pub fn delete_closed(&mut self, indices: &HashSet<usize>) -> Result<()> {
        if indices.is_empty() {
            return Ok(());
        }
        self.save()?;
        let mut db =
            Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        ensure!(
            revision(&tx)? == self.revision,
            "其他窗口已更新会话，未删除任何内容。"
        );
        // Open tab keys contain slot numbers. Keep holes in memory, never on disk.
        let mut next = self.catalog.clone();
        for &idx in indices {
            ensure!(
                self.rows().get(idx).is_some_and(Value::is_object),
                "会话已不存在。"
            );
            let id = self.id(idx);
            checkpoint::clear(&tx, id)?;
            tx.execute("DELETE FROM transcripts WHERE id=?", [id])?;
            tx.execute(
                "DELETE FROM changed_quotes WHERE owner=? OR citing=?",
                [id, id],
            )?;
            next["Conversations"][idx] = Value::Null;
            if self.active(idx) {
                next["ActiveConversationId"] = json!("")
            }
        }
        if next["ActiveConversationId"] == "" {
            next["ActiveConversationId"] = self
                .sorted()
                .into_iter()
                .find(|i| !indices.contains(i))
                .map_or(json!(""), |i| json!(self.id(i)))
        }
        let rev = uid();
        tx.execute(
            "INSERT OR REPLACE INTO catalog VALUES(1,?),(3,?)",
            [Self::encoded(&next), rev.clone()],
        )?;
        tx.commit()?;
        self.catalog = next;
        self.revision = Some(rev);
        self.loaded.retain(|i, _| !indices.contains(i));
        Ok(())
    }
    pub fn rows(&self) -> &[Value] {
        array(&self.catalog["Conversations"])
    }
    pub fn position_path(&self, i: usize) -> PathBuf {
        use std::fmt::Write;
        let mut suffix = String::from(".");
        for byte in Sha256::digest(self.id(i).as_bytes()) {
            write!(&mut suffix, "{byte:02X}").unwrap();
        }
        suffix.push_str(".position");
        let mut file = self.path.as_os_str().to_owned();
        file.push(suffix);
        PathBuf::from(file)
    }
    pub fn id(&self, i: usize) -> &str {
        text(&self.rows()[i]["Header"]["Id"])
    }
    pub fn header(&self, i: usize) -> &Value {
        &self.rows()[i]["Header"]
    }
    pub fn edit_header(&mut self, i: usize) -> &mut Value {
        self.dirty = true;
        &mut self.catalog["Conversations"][i]["Header"]
    }
    pub fn load(&mut self, i: usize) -> Result<()> {
        if self.loaded.contains_key(&i) {
            return Ok(());
        }
        let mut conn = Connection::open(&self.path)?;
        let db = conn.transaction()?;
        ensure!(
            revision(&db)? == self.revision,
            "其他窗口已更新会话，请重新打开项目。"
        );
        let raw: String = db.query_row(
            "SELECT body FROM transcripts WHERE id=?",
            [self.id(i)],
            |r| r.get(0),
        )?;
        let mut body: Value = serde_json::from_str(&raw)?;
        ensure!(
            body["Turns"]
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_object)),
            "会话正文损坏"
        );
        checkpoint::restore(&db, self.id(i), &mut body)?;
        super::attachments::compat::body(&mut body);
        self.loaded.insert(i, body);
        Ok(())
    }
    pub fn turns(&self, i: usize) -> &[Value] {
        array(&self.loaded[&i]["Turns"])
    }
    pub fn edit_turns(&mut self, i: usize) -> &mut Vec<Value> {
        self.changed.insert(i);
        self.dirty = true;
        self.loaded.get_mut(&i).unwrap()["Turns"]
            .as_array_mut()
            .unwrap()
    }
    fn add(&mut self, header: Value, body: Value) -> Result<usize> {
        let i = self.rows().len();
        self.catalog["Conversations"]
            .as_array_mut()
            .context("会话目录损坏")?
            .push(json!({"Header":header,"Body":{}}));
        self.loaded.insert(i, body);
        self.edit_turns(i);
        self.summarize(i);
        Ok(i)
    }
    fn summarize(&mut self, i: usize) {
        let turns = self.turns(i);
        let last = turns
            .iter()
            .filter_map(|t| t["SentAt"].as_str().or(t["CreatedAt"].as_str()))
            .chain(self.header(i)["LastSentAt"].as_str())
            .max_by_key(|s| instant(s));
        let ids = turns.iter().map(|t| &t["Id"]).collect::<Vec<_>>();
        let revised = turns
            .iter()
            .filter(|t| array(&t["RevisionHistory"]).len() > 1)
            .map(|t| &t["Id"])
            .collect::<Vec<_>>();
        let bytes: usize = turns
            .iter()
            .flat_map(|t| array(&t["SentAnnotations"]))
            .flat_map(|a| array(&a["PdfBlocks"]))
            .map(|b| text(&b["ImageBase64"]).len())
            .sum();
        let summary = json!({"TurnIds":ids,"RevisedTurnIds":revised,"InheritedCount":array(&self.loaded[&i]["InheritedTurns"]).len(),"LastSend":last,"SentPdfBytes":bytes});
        self.catalog["Conversations"][i]["Body"]
            .as_object_mut()
            .unwrap()
            .extend(summary.as_object().unwrap().clone());
    }
    pub fn inherited(&self, i: usize) -> &[Value] {
        array(&self.loaded[&i]["InheritedTurns"])
    }
    // Persist both the branch origin and the ancestor snapshot before exposing its tab.
    pub(super) fn add_branch(&mut self, header: Value, inherited: Vec<Value>) -> Result<usize> {
        self.save()?;
        let i = self.add(header, json!({"Turns":[],"InheritedTurns":inherited}))?;
        if let Err(error) = self.save() {
            self.catalog["Conversations"].as_array_mut().unwrap().pop();
            self.loaded.remove(&i);
            self.changed.remove(&i);
            self.dirty = false;
            return Err(error);
        }
        Ok(i)
    }
    pub fn create(&mut self) -> Result<usize> {
        self.add(
            json!({"Id":uid(),"Title":"新对话","UpdatedAt":now(),"Entries":[],"Draft":""}),
            json!({"Turns":[],"InheritedTurns":[]}),
        )
    }
    pub fn select(&mut self, i: usize) {
        if self.catalog["ActiveConversationId"] != self.id(i) {
            self.catalog["ActiveConversationId"] = json!(self.id(i));
            self.dirty = true
        }
    }
    pub fn save(&mut self) -> Result<()> {
        if !self.dirty {
            return Ok(());
        }
        fs::create_dir_all(self.path.parent().unwrap())?;
        let tmp = if !self.existing {
            Some(tempfile::NamedTempFile::new_in(
                self.path.parent().unwrap(),
            )?)
        } else {
            None
        };
        let target = tmp.as_ref().map_or(self.path.as_path(), |f| f.path());
        ensure!(target.try_exists()?, "会话存储已被移动");
        let mut conn = Connection::open(target)?;
        let db = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !self.existing {
            db.execute_batch("CREATE TABLE catalog(id INTEGER PRIMARY KEY,value TEXT NOT NULL);
            CREATE TABLE changed_quotes(owner TEXT,citing TEXT,entry TEXT,PRIMARY KEY(owner,citing,entry));
            CREATE TABLE transcripts(id TEXT PRIMARY KEY,digest TEXT NOT NULL,body TEXT NOT NULL);")?;
        }
        ensure!(
            revision(&db)? == self.revision,
            "其他窗口已更新此目录的 AI 会话。当前草稿仍在本窗口，未覆盖磁盘数据。"
        );
        for i in self.changed.clone() {
            self.summarize(i);
            checkpoint::sync(&db, self.id(i), self.turns(i))?;
            let raw = serde_json::to_string(&self.loaded[&i])?;
            use std::fmt::Write;
            let mut digest = String::with_capacity(64);
            for byte in Sha256::digest(raw.as_bytes()) {
                write!(&mut digest, "{byte:02X}").unwrap();
            }
            db.execute(
                "INSERT OR REPLACE INTO transcripts VALUES(?,?,?)",
                params![self.id(i), digest, raw],
            )?;
        }
        let rev = uid();
        db.execute(
            "INSERT OR REPLACE INTO catalog VALUES(1,?),(3,?)",
            [&Self::encoded(&self.catalog), &rev],
        )?;
        db.commit()?;
        drop(conn);
        if let Some(tmp) = tmp {
            tmp.persist_noclobber(&self.path)?;
        }
        self.revision = Some(rev);
        self.changed.clear();
        self.existing = true;
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_search_and_delete_keep_live_keys_and_closed_bodies_separate() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("history.db");
        let mut b = Book::open(path.clone())?;
        let a = b.create()?;
        let second = b.create()?;
        b.edit_turns(second)
            .push(json!({"Id":"b","Question":"origin","Answer":"答案 Alpha"}));
        b.select(a);
        b.save()?;
        let mut other = Book::open(path.clone())?;
        assert_eq!(other.search("ALPHA")()?, vec![second]);
        assert_eq!(other.search("ORIGIN")()?, vec![second]);
        assert!(other.loaded.is_empty());
        other.delete_closed(&HashSet::from([a]))?;
        assert!(other.active(second));
        assert!(b.delete_closed(&HashSet::from([second])).is_err());
        other.edit_header(second)["Draft"] = json!("still here");
        other.save()?;
        let mut reopened = Book::open(path)?;
        assert_eq!(reopened.rows().len(), 1);
        assert_eq!(reopened.id(0), b.id(second));
        assert_eq!(reopened.header(0)["Draft"], "still here");
        reopened.load(0)?;
        assert_eq!(reopened.turns(0)[0]["Id"], "b");
        Ok(())
    }
    #[test]
    fn rebuilding_a_two_tab_layout_does_not_load_a_third_transcript() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("project.db");
        let mut b = Book::open(path.clone())?;
        for idx in 0..3 {
            let i = b.create()?;
            b.edit_header(i)["Draft"] = json!(format!("draft {idx}"));
            if idx == 0 {
                b.edit_header(i)["Id"] = json!("abc");
            }
            b.edit_turns(i).extend((0..100).map(|n| {
                json!({
                    "Id":format!("{idx}-{n}"), "Answer":"长".repeat(1000)
                })
            }));
        }
        b.save()?;
        drop(b);
        let mut opened = Book::open(path)?;
        assert!(opened.loaded.is_empty());
        for i in [0, 1] {
            opened.load(i)?;
            assert_eq!(opened.turns(i).len(), 100);
        }
        assert_eq!(opened.header(2)["Draft"], "draft 2");
        assert!(!opened.loaded.contains_key(&2));
        let position = opened.position_path(0);
        assert_ne!(position, opened.position_path(1));
        assert_eq!(
            position.file_name().unwrap(),
            "project.db.BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD.position"
        );
        Ok(())
    }
    #[test]
    fn legacy_migration_is_lossless_and_stale_writers_keep_drafts() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("test.db");
        let legacy = json!({"ActiveConversationId":"a","future":"ok","Conversations":[
        {"Id":"a","Draft":"未发","more":[1],"Turns":[{"Id":"t","future":2,"Answer":"题目"}]},
        {"Id":"b","Draft":"二","Turns":[]}]});
        fs::write(path.with_extension("json"), legacy.to_string())?;
        let mut b = Book::open(path.clone())?;
        b.save()?;
        let mut other = Book::open(path.clone())?;
        assert!(other.loaded.is_empty());
        other.load(0)?;
        assert_eq!(other.loaded.len(), 1);
        assert_eq!(other.turns(0)[0]["future"], 2);
        assert_eq!(other.header(0)["more"], json!([1]));
        assert_eq!(other.catalog["AdditionalData"]["future"], "ok");
        b.edit_header(0)["Draft"] = json!("新");
        b.save()?;
        other.edit_header(0)["Draft"] = json!("冲突");
        assert!(other.save().is_err());
        assert_eq!(other.header(0)["Draft"], "冲突");
        assert_eq!(Book::open(path.clone())?.header(0)["Draft"], "新");
        assert_eq!(
            fs::read_to_string(path.with_extension("json"))?,
            legacy.to_string()
        );
        Ok(())
    }
}
