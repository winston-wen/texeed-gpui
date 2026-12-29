//! Old writers retained an entry's extension fields but sometimes stripped
//! identifiers from files. Match the original projection, never list position.
use super::*;
use std::collections::HashMap;
pub(in crate::ai) const KEY: &str = "__texeed_attachment_metadata_v1";
const FIELDS: [&str; 3] = ["BlobId", "ReferenceKind", "ReferencePath"];

fn fingerprint(file: &Value) -> String {
    let mut hash = Sha256::new();
    for key in ["Name", "MimeType", "Base64", "FolderPath"] {
        if let Some(s) = file[key].as_str() {
            hash.update((s.encode_utf16().count() as i32).to_le_bytes());
            hash.update(s.as_bytes());
        } else {
            hash.update((-1_i32).to_le_bytes());
        }
    }
    hex(hash).to_ascii_uppercase()
}

fn same(a: &Value, b: &Value) -> bool {
    FIELDS.iter().all(|&k| a[k] == b[k])
}

fn compatible(file: &Value, record: &Value) -> bool {
    if file["Base64"] != "" {
        return false;
    }
    if let Some(id) = record["BlobId"].as_str() {
        return id.len() == 64
            && id.bytes().all(|c| c.is_ascii_hexdigit())
            && record["ReferenceKind"].is_null()
            && record["ReferencePath"].is_null();
    }
    let kind = text(&record["ReferenceKind"]);
    let path = text(&record["ReferencePath"]);
    // A compatibility record must never silently grant access to another path.
    matches!(kind, "file" | "directory")
        && Path::new(path).is_absolute()
        && file["Name"] == path
        && record["BlobId"].is_null()
        && file["MimeType"] == format!("application/vnd.texeed.{kind}-reference")
        && (kind != "directory" || file["FolderPath"] == path)
}

fn restore(entry: &mut Value) {
    let envelope = &entry[KEY];
    let Some(records) = envelope["Files"].as_array() else {
        return;
    };
    if envelope["Version"] != 1 || records.iter().any(|r| text(&r["Fingerprint"]).is_empty()) {
        return;
    }
    // Future record shapes stay opaque, including any unrecognized fields.
    if envelope
        .as_object()
        .unwrap()
        .keys()
        .any(|k| !matches!(k.as_str(), "Version" | "Files"))
        || records.iter().any(|r| {
            r.as_object()
                .unwrap()
                .keys()
                .any(|k| k != "Fingerprint" && !FIELDS.contains(&k.as_str()))
        })
    {
        return;
    }
    let mut pending = HashMap::<String, Vec<usize>>::new();
    for (i, r) in records.iter().enumerate() {
        pending
            .entry(text(&r["Fingerprint"]).into())
            .or_default()
            .push(i);
    }
    let mut unresolved = vec![true; records.len()];
    let mut candidates = HashMap::<String, Vec<usize>>::new();
    for (i, f) in array(&entry["Files"]).iter().enumerate() {
        let key = fingerprint(f);
        let Some(group) = pending.get_mut(&key) else {
            continue;
        };
        if FIELDS.iter().any(|&k| !f[k].is_null()) {
            if let Some(ix) = group
                .iter()
                .position(|&r| same(f, &records[r]) && compatible(f, &records[r]))
            {
                unresolved[group.swap_remove(ix)] = false;
            }
        } else {
            candidates.entry(key).or_default().push(i);
        }
    }
    let mut changes = Vec::new();
    for (key, indices) in candidates {
        let group = &pending[&key];
        if group.len() != indices.len() {
            continue;
        }
        let first = &records[group[0]];
        if !group.iter().all(|&ix| same(first, &records[ix]))
            || !indices
                .iter()
                .all(|&ix| compatible(&entry["Files"][ix], first))
        {
            continue;
        }
        for (ix, &r) in indices.into_iter().zip(group) {
            changes.push((ix, r));
            unresolved[r] = false;
        }
    }
    for (ix, r) in changes {
        for key in FIELDS {
            if !entry[KEY]["Files"][r][key].is_null() {
                entry["Files"][ix][key] = entry[KEY]["Files"][r][key].clone();
            }
        }
    }
    if unresolved.iter().any(|v| *v) {
        let mut it = unresolved.into_iter();
        entry[KEY]["Files"]
            .as_array_mut()
            .unwrap()
            .retain(|_| it.next().unwrap());
    } else {
        entry.as_object_mut().unwrap().remove(KEY);
    }
}

fn entries(parent: &mut Value, field: &str) {
    if let Some(items) = parent.get_mut(field).and_then(Value::as_array_mut) {
        for entry in items {
            if entry.get(KEY).is_some() {
                restore(entry)
            }
        }
    }
}

pub(in crate::ai) fn header(h: &mut Value) {
    entries(h, "Entries");
    if let Some(messages) = h
        .get_mut(queue::KEY)
        .and_then(|q| q.get_mut("Items"))
        .and_then(Value::as_array_mut)
    {
        for m in messages {
            entries(m, "Entries");
        }
    }
}

pub(in crate::ai) fn body(b: &mut Value) {
    for field in ["Turns", "InheritedTurns"] {
        if let Some(turns) = b.get_mut(field).and_then(Value::as_array_mut) {
            for t in turns {
                entries(t, "SentAnnotations");
                if let Some(replies) = t.get_mut("InputReplies").and_then(Value::as_array_mut) {
                    for r in replies {
                        entries(r, "Files");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn upload() -> Value {
        json!({"Name":"论文🙂.tex","MimeType":"text/plain","Base64":""})
    }
    fn record(f: &Value, id: &str) -> Value {
        json!({"Fingerprint":fingerprint(f),"BlobId":id.repeat(64)})
    }
    fn snapshot(files: Vec<Value>, records: Vec<Value>) -> Value {
        json!({"Id":"old","Files":files,KEY:{"Version":1,"Files":records},"future":"keep"})
    }
    #[::core::prelude::v1::test]
    fn old_writer_reordering_and_modified_records() {
        let upload = upload();
        assert_eq!(
            fingerprint(&upload),
            "19466DF422351A5F8394C9CF5CDFD885A75EFFE17221743443C1048CD679D698"
        );
        let p = r"C:\work\论文.tex";
        let file = json!({"Name":p,"MimeType":"application/vnd.texeed.file-reference","Base64":""});
        let live =
            json!({"Fingerprint":fingerprint(&file),"ReferenceKind":"file","ReferencePath":p});
        let mut entry = snapshot(
            vec![file.clone(), upload.clone()],
            vec![record(&upload, "A"), live.clone()],
        );
        let mut edited = entry.clone();
        restore(&mut entry);
        assert!(entry.get(KEY).is_none());
        assert_eq!(entry["Files"][0]["ReferencePath"], p);
        assert_eq!(entry["Files"][1]["BlobId"], "A".repeat(64));
        assert_eq!(entry["future"], "keep");
        edited["Files"][1]["Name"] = json!("changed");
        restore(&mut edited);
        assert!(edited["Files"][1]["BlobId"].is_null());
        assert_eq!(edited["Files"][0]["ReferencePath"], p);
        let before = edited.clone();
        restore(&mut edited);
        assert_eq!(edited, before);
        assert!(validate_entry(&edited).is_err());
        assert!(!Catalog::new(&[json!({"SentAnnotations":[edited]})]).enabled());
        let mut redirect = snapshot(vec![file], vec![live]);
        redirect[KEY]["Files"][0]["ReferencePath"] = json!(r"C:\other\file");
        let before = redirect.clone();
        restore(&mut redirect);
        assert_eq!(redirect, before);
    }
    #[::core::prelude::v1::test]
    fn ambiguous_blobs_do_not_attach_to_the_wrong_file() {
        let f = upload();
        let mut modern = snapshot(
            vec![f.clone(), f.clone()],
            vec![record(&f, "A"), record(&f, "B")],
        );
        let mut ambiguous = modern.clone();
        for (n, id) in ["B", "A"].iter().enumerate() {
            modern["Files"][n]["BlobId"] = json!(id.repeat(64))
        }
        restore(&mut modern);
        assert!(modern.get(KEY).is_none());
        let before = ambiguous.clone();
        restore(&mut ambiguous);
        assert_eq!(ambiguous, before);
        ambiguous[KEY]["Files"][1]["BlobId"] = json!("A".repeat(64));
        restore(&mut ambiguous);
        assert!(ambiguous.get(KEY).is_none());
        assert_eq!(ambiguous["Files"][1]["BlobId"], "A".repeat(64));
    }
    #[::core::prelude::v1::test]
    fn old_queue_and_form_snapshot_survive_database_reopen() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("project.db");
        let first = upload();
        let mut second = upload();
        second["Name"] = json!("other.md");
        let mut item = snapshot(
            vec![second.clone(), first.clone()],
            vec![record(&first, "A"), record(&second, "B")],
        );
        item["Sources"] = json!([{"File":"paper.tex","StartLine":8,"Text":"摘录"}]);
        item["SentReferencePart"] = json!(true);
        item["SentAttachmentPart"] = json!(true);
        item["Question"] = json!("请对照");
        let queue = json!({"Version":1,"Items":[{"Id":"m","Kind":"queue","State":"pending","Prompt":"","Entries":[item]}]});
        let legacy = json!({"ActiveConversationId":"chat","Conversations":[
            {"Id":"chat","Draft":"未发送","Turns":[{"Id":"t","InputReplies":[{"Files":[item]}],"SentAnnotations":[item]}],
            "InheritedTurns":[{"Id":"ancestor","SentAnnotations":[item]}],queue::KEY:queue},
            {"Id":"closed","Turns":[{"Id":"other"}]}]});
        let original = serde_json::to_vec(&legacy)?;
        fs::write(path.with_extension("json"), &original)?;
        let mut b = Book::open(path.clone())?;
        b.save()?;
        drop(b);
        let mut b = Book::open(path.clone())?;
        b.load(0)?;
        let m = &b.header(0)[queue::KEY]["Items"][0];
        queue::validate(m)?;
        let t = &b.turns(0)[0];
        for restored in [
            &m["Entries"][0],
            &t["InputReplies"][0]["Files"][0],
            &t["SentAnnotations"][0],
            &b.inherited(0)[0]["SentAnnotations"][0],
        ] {
            assert_eq!(restored["Files"][0]["BlobId"], "B".repeat(64));
            assert_eq!(restored["Files"][1]["BlobId"], "A".repeat(64));
            assert_eq!(restored["future"], "keep");
            assert_eq!(restored["Sources"][0]["Text"], "摘录");
        }
        assert_eq!(b.header(0)["Draft"], "未发送");
        assert_eq!(fs::read(path.with_extension("json"))?, original);
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn mixed_draft_keeps_ambiguous_attachment_out_of_reference() {
        let f = upload();
        let mut e = snapshot(vec![f.clone()], vec![record(&f, "A"), record(&f, "B")]);
        e["ReferenceSelection"] = json!(true);
        e["AttachmentSelection"] = json!(false);
        e["AnswerAnchor"] = json!({"Quote":"引用","TurnId":"source"});
        let mut h = json!({"Entries":[e]});
        header(&mut h);
        context::separate_pending(&mut h);
        let (sent, kept) = take_selected(&h, &[], None).unwrap();
        assert_eq!(sent.len(), 1);
        assert_eq!(kept.len(), 1);
        assert!(sent[0].get(KEY).is_none() && sent[0]["Files"].is_null());
        assert!(kept[0].get(KEY).is_some());
        h["Entries"][1]["AttachmentSelection"] = json!(true);
        assert!(take_selected(&h, &[], None).is_err());
    }
}
