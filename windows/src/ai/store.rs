//! Retain the original notebook schema. Header changes never materialize closed transcripts.
use super::form::{array, text};
use anyhow::{Context, Result, ensure};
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
pub fn now() -> String {
    time::OffsetDateTime::now_utc()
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
        Ok(b)
    }
    pub fn rows(&self) -> &[Value] {
        array(&self.catalog["Conversations"])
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
        let body: Value = serde_json::from_str(&raw)?;
        ensure!(
            body["Turns"]
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_object)),
            "会话正文损坏"
        );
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
            .max();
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
            [&self.catalog.to_string(), &rev],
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
