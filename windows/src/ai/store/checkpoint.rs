//! Stream snapshots have their own write path so a long reply never rewrites
//! a conversation or advances its optimistic revision every half second.
use super::*;
use std::{sync::Mutex, time::Duration};

pub(crate) fn interrupted(t: &Value) -> bool {
    t["EndReason"] == "input-resuming"
        || (t["EndReason"].is_null() && t["Incomplete"] == true && t["AnsweredAt"].is_null())
}

fn key(t: &Value) -> Option<(&str, &str)> {
    let turn = text(&t["Id"]);
    let response = text(&t["gpuiResponseId"]);
    (!response.is_empty() && !turn.is_empty() && interrupted(t)).then_some((turn, response))
}

pub(super) fn clear(db: &Connection, id: &str) -> Result<()> {
    if db.table_exists(None, "gpui_stream")? {
        db.execute("DELETE FROM gpui_stream WHERE id=?", [id])?;
    }
    Ok(())
}

// Only the transaction which starts or ends an attempt can create or retire a slot.
pub(super) fn sync(db: &Connection, id: &str, turns: &[Value]) -> Result<()> {
    let Some((turn, response)) = turns.iter().rev().find_map(key) else {
        return clear(db, id);
    };
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS gpui_stream(
        id TEXT PRIMARY KEY, turn TEXT NOT NULL, response TEXT NOT NULL, body TEXT NOT NULL)",
    )?;
    db.execute(
        "INSERT INTO gpui_stream VALUES(?,?,?,'')
        ON CONFLICT(id) DO UPDATE SET turn=excluded.turn,response=excluded.response,body=''
        WHERE turn<>excluded.turn OR response<>excluded.response",
        [id, turn, response],
    )?;
    Ok(())
}

pub(super) fn restore(db: &Connection, id: &str, body: &mut Value) -> Result<()> {
    let Some(t) = body["Turns"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .rev()
        .find(|t| key(t).is_some())
    else {
        return Ok(());
    };
    if !db.table_exists(None, "gpui_stream")? {
        return Ok(());
    }
    let (turn, response) = key(t).unwrap();
    let saved: Option<String> = db
        .query_row(
            "SELECT body FROM gpui_stream WHERE id=? AND turn=? AND response=?",
            [id, turn, response],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(s) = saved
        && !s.is_empty()
    {
        t["gpuiInterruptedText"] = Value::String(s)
    }
    Ok(())
}

#[derive(Clone)]
struct Slot {
    path: PathBuf,
    id: String,
    turn: String,
    response: String,
}

impl Slot {
    fn publish(&self, body: &str) -> Result<bool> {
        let db =
            Connection::open_with_flags(&self.path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_millis(90))?;
        Ok(db.execute(
            "UPDATE gpui_stream SET body=? WHERE id=? AND turn=? AND response=?",
            [body, &self.id, &self.turn, &self.response],
        )? == 1)
    }
}

pub(crate) struct Journal {
    slot: Slot,
    pending: Mutex<(String, bool)>,
}

impl Book {
    pub(crate) fn journal(&self, i: usize, n: usize) -> Option<Journal> {
        let (turn, response) = key(&self.turns(i)[n])?;
        Some(Journal {
            slot: Slot {
                path: self.path.clone(),
                id: self.id(i).into(),
                turn: turn.into(),
                response: response.into(),
            },
            pending: Mutex::new((String::new(), false)),
        })
    }
}
impl Journal {
    pub(crate) fn record(&self, delta: Option<&str>) {
        let mut buf = self.pending.lock().unwrap();
        if let Some(s) = delta {
            buf.0.push_str(s)
        } else {
            buf.0.clear()
        }
        buf.1 = true;
    }
    pub(crate) async fn save_changes(&self) {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let body = {
                let mut buf = self.pending.lock().unwrap();
                if !std::mem::take(&mut buf.1) {
                    continue;
                }
                buf.0.clone()
            };
            let slot = self.slot.clone();
            match tokio::task::spawn_blocking(move || slot.publish(&body)).await {
                Ok(Ok(true)) => (),
                Ok(Ok(false)) => return,
                _ => self.pending.lock().unwrap().1 = true,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checkpoint_retains_confirmations_and_rejects_late_updates() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("book.db");
        let mut b = Book::open(path.clone())?;
        let i = b.create()?;
        let j = b.create()?;
        b.edit_turns(i).push(
            json!({"Id":"a","gpuiResponseId":"r","EndReason":"input-resuming",
            "Answer":"原题","InputReplies":[{"Values":{"n":"42"}}]}),
        );
        b.edit_turns(j)
            .push(json!({"Id":"b","gpuiResponseId":"s","Incomplete":true}));
        b.save()?;
        let a = b.journal(i, 0).unwrap().slot;
        let other = b.journal(j, 0).unwrap().slot;
        assert!(a.publish("续答🧭")? && other.publish("第二条")?);
        b.edit_turns(i)[0]["Extra"] = json!(42);
        b.save()?;
        let mut reopened = Book::open(path.clone())?;
        reopened.load(i)?;
        assert!(!reopened.loaded.contains_key(&j));
        let t = &reopened.turns(i)[0];
        assert_eq!(t["gpuiInterruptedText"], "续答🧭");
        assert_eq!(t["Answer"], "原题");
        assert_eq!(t["InputReplies"][0]["Values"]["n"], "42");
        b.edit_turns(i)[0]["gpuiResponseId"] = json!("new");
        b.save()?;
        assert!(!a.publish("stale")?);
        let new = b.journal(i, 0).unwrap().slot;
        assert!(new.publish("new")?);
        b.edit_turns(i)[0]["EndReason"] = json!("user");
        b.save()?;
        assert!(!new.publish("late")?);
        let mut reopened = Book::open(path.clone())?;
        reopened.load(j)?;
        assert_eq!(reopened.turns(j)[0]["gpuiInterruptedText"], "第二条");
        reopened.delete_closed(&HashSet::from([j]))?;
        assert!(!other.publish("deleted")?);
        Ok(())
    }
}
