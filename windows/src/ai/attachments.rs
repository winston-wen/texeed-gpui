//! Uploaded files are immutable. A path reference grants read access to the
//! selected object or subtree, evaluated again on each tool call.
use super::*;
pub(super) mod compat;
mod inline;
use anyhow::{Context as _, ensure};
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Seek, Write},
    os::windows::fs::MetadataExt,
};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    Upload,
    File,
    Directory,
}

pub(super) fn waiting_entry(e: &Value, header: &Value, turns: &[Value]) -> bool {
    let o = &e[ORIGIN];
    !o.is_null()
        && o["ConversationId"] == header["Id"]
        && turns.iter().any(|t| {
            t["Id"] == o["TurnId"] && (t["EndReason"] == "input" || !o["InputSegmentId"].is_null())
        })
}

pub(super) fn matches_form(e: &Value, header: &Value, turn: &Value) -> bool {
    let o = &e[ORIGIN];
    if o.is_null() || o["ConversationId"] != header["Id"] || o["TurnId"] != turn["Id"] {
        return false;
    }
    if turn["EndReason"] != "input" {
        return o["InputSegmentId"].is_null();
    }
    if o["InputSegmentId"].is_null() {
        array(&turn["InputReplies"]).is_empty()
    } else {
        array(&turn["PendingInputSegmentIds"]).contains(&o["InputSegmentId"])
    }
}

pub(super) fn take_selected(
    header: &Value,
    turns: &[Value],
    confirm: Option<usize>,
) -> Result<(Vec<Value>, Vec<Value>)> {
    let mut sent = vec![];
    let mut kept = vec![];
    for e in array(&header["Entries"]) {
        let take = selected(e)
            && match confirm {
                Some(n) => matches_form(e, header, &turns[n]),
                None => !waiting_entry(e, header, turns),
            };
        if take {
            validate_entry(e)?;
            sent.push(e.clone())
        } else {
            let mut entry = e.clone();
            if confirm.is_none() {
                mention::detach(&mut entry);
            }
            kept.push(entry)
        }
    }
    ensure!(sent.len() <= 20, "一次最多提交 20 条附件。");
    Ok((sent, kept))
}

pub(super) fn validate_batch(prompt: &str, entries: &[Value], forms: &[Value]) -> Result<()> {
    let mut chars = prompt.encode_utf16().count();
    let mut images = 0;
    for e in entries {
        chars += text(&e["Question"]).encode_utf16().count()
            + text(&e["AnswerAnchor"]["Quote"]).encode_utf16().count();
        for source in array(&e["Sources"]) {
            chars += text(&source["Text"]).encode_utf16().count();
        }
        for b in array(&e["PdfBlocks"]) {
            images += text(&b["ImageBase64"]).len()
        }
    }
    for s in forms {
        chars += form::describe(s).encode_utf16().count() + 100
    }
    ensure!(
        entries.len() <= 20 && chars <= 80000 && images <= 24_000_000,
        "每批最多 20 个问题、8 万字符和约 18 MB 截图，请分批提交。"
    );
    Ok(())
}

pub(super) fn validate_entry(e: &Value) -> Result<()> {
    ensure!(
        e.get(compat::KEY).is_none(),
        "旧附件的来源无法核对，已保留原记录。请重新选择附件。"
    );
    paste::validate(e)?;
    // Legacy queue snapshots may hold a reference and a file together.
    // Keep the immutable snapshot intact while checking each selected part.
    let files = !array(&e["Files"]).is_empty();
    if files && context::reference(e) {
        ensure!(
            e["SentReferencePart"] != false && e["SentAttachmentPart"] != false,
            "待发记录与勾选部分不一致。"
        );
        let mut note = e.clone();
        note.as_object_mut().unwrap().remove("Files");
        return validate_entry(&note);
    }
    if document::is_note(e) {
        return document::validate(e);
    }
    if e["AnswerAnchor"].is_object() {
        return branch::validate(e);
    }
    if context::reference(e) {
        ensure!(
            array(&e["Files"]).is_empty()
                && (!text(&e["Question"]).trim().is_empty() || !array(&e["Images"]).is_empty()),
            "请填写批注或粘贴图片。"
        );
        return Ok(());
    }
    ensure!(
        (e["EntryKind"] == "attachment"
            || e["EntryKind"].is_null() && (files || e["Title"] == "粘贴的图片"))
            && (!array(&e["Files"]).is_empty() || !array(&e["Images"]).is_empty())
            && ["Sources", "PdfBlocks"]
                .iter()
                .all(|k| array(&e[*k]).is_empty())
            && e["AnswerAnchor"].is_null()
            && (text(&e["Question"]).trim().is_empty() || e[ORIGIN]["Version"] == 1),
        "暂不支持发送该批注或图片。原内容已保留。"
    );
    Ok(())
}
pub(super) fn root() -> PathBuf {
    storage::home().join("ai/attachments")
}

pub(super) use crate::safe_path::{Checked, checked, checked_name};
fn mime(path: &Path) -> Result<&'static str> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    Ok(
        match name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "pdf" => "application/pdf",
            ext if include_str!("attachment-text-types.txt")
                .split_whitespace()
                .any(|s| ext == s) =>
            {
                "text/plain"
            }
            _ => anyhow::bail!("不支持的文件 {name}"),
        },
    )
}
fn hex(hash: Sha256) -> String {
    use std::fmt::Write as _;
    hash.finalize()
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        })
}
fn copy_hash(file: &mut File, mut out: impl Write) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = vec![0_u8; 131072];
    let mut len = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        len += n as u64;
        hash.update(&buf[..n]);
        out.write_all(&buf[..n])?;
    }
    ensure!(
        len > 0 && len == file.metadata()?.len(),
        "快照为空或文件大小发生变化"
    );
    Ok(hex(hash).to_ascii_uppercase())
}
fn blob(dir: &Path, id: &str) -> Result<Checked> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid_snapshot"
    );
    let mut opened = checked(&dir.join(id.to_ascii_uppercase()), false)?;
    ensure!(
        copy_hash(&mut opened.file, std::io::sink())?.eq_ignore_ascii_case(id),
        "invalid_snapshot"
    );
    opened.file.rewind()?;
    Ok(opened)
}

pub(super) fn prepare(dir: &Path, path: &Path, kind: Kind) -> Result<Value> {
    let folder = kind == Kind::Directory;
    let mut source = checked(path, folder)?;
    if kind == Kind::Upload {
        let mime = mime(path)?;
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let id = copy_hash(&mut source.file, &mut tmp)?;
        tmp.as_file().sync_all()?;
        if let Err(e) = tmp.persist_noclobber(dir.join(&id)) {
            if e.error.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(e.error.into());
            }
            blob(dir, &id)?;
        }
        return Ok(
            json!({"Name":path.file_name().unwrap().to_string_lossy(),"MimeType":mime,"Base64":"","BlobId":id}),
        );
    }
    let mut name = path.to_str().context("路径包含不支持的字符")?.to_owned();
    if folder && !name.ends_with('\\') {
        name.push('\\')
    }
    let ty = if folder { "directory" } else { "file" };
    let mut f = json!({"Name":name,"ReferencePath":name,"ReferenceKind":ty,"MimeType":format!("application/vnd.texeed.{ty}-reference"),"Base64":""});
    if folder {
        f["FolderPath"] = json!(name)
    }
    Ok(f)
}

struct Item {
    handle: String,
    file: Value,
    origin: Value,
}
impl Item {
    fn new(entry: &Value, i: usize, f: &Value) -> Self {
        let mut hash = Sha256::new();
        let index = i.to_string();
        let mut part = |s: &str| {
            hash.update(s.as_bytes());
            hash.update([0])
        };
        for s in [
            text(&entry["Id"]),
            &index,
            text(&f["Name"]),
            text(&f["MimeType"]),
            text(&f["FolderPath"]),
            text(&f["Base64"]),
        ] {
            part(s)
        }
        if let Some(kind) = f["ReferenceKind"].as_str() {
            part(kind);
            part(text(&f["ReferencePath"]))
        }
        if let Some(id) = f["BlobId"].as_str() {
            part(id)
        }
        let o = &entry[ORIGIN];
        let origin = if o["Version"] == 1 {
            json!({"method":"answer_form","conversation_id":o["ConversationId"],"conversation_title":o["ConversationTitle"],"turn_id":o["TurnId"],"turn_number":o["TurnNumber"],"field_id":o["FieldId"],"purpose":o["Purpose"]})
        } else {
            Value::Null
        };
        Self {
            handle: format!("attachment_{}", hex(hash)),
            file: f.clone(),
            origin,
        }
    }
    fn summary(&self) -> Value {
        let f = &self.file;
        json!({"handle":self.handle,"name":f["Name"],"mime_type":f["MimeType"],"folder":f["FolderPath"],
            "reference_kind":f["ReferenceKind"],"source_form":self.origin,
            "text_readable":f["ReferenceKind"]=="file"||f["MimeType"]=="text/plain","encoding_verified":false})
    }
    fn path(&self) -> &Path {
        Path::new(text(&self.file["ReferencePath"]))
    }
    fn child(&self, path: &Path) -> Result<String> {
        let relative = path
            .strip_prefix(self.path())?
            .to_str()
            .context("invalid_path")?;
        Ok(format!(
            "{}.{}",
            self.handle,
            URL_SAFE_NO_PAD.encode(relative)
        ))
    }
}

pub(super) struct Catalog {
    current: HashSet<String>,
    items: Vec<Item>,
    dir: PathBuf,
}
impl Catalog {
    #[cfg(test)]
    pub fn new(turns: &[Value]) -> Self {
        Self::with_guidance(turns, &Value::Null)
    }
    #[cfg(test)]
    pub fn with_guidance(turns: &[Value], q: &Value) -> Self {
        Self::from_history(turns.iter(), q)
    }
    pub fn from_history<'a>(turns: impl Iterator<Item = &'a Value>, q: &Value) -> Self {
        let mut seen = HashSet::new();
        let mut items = vec![];
        let mut current = HashSet::new();
        let mut turns = turns.peekable();
        while let Some(turn) = turns.next() {
            let last = turns.peek().is_none();
            let replies = array(&turn["InputReplies"]);
            let entries = array(&turn["SentAnnotations"])
                .iter()
                .map(|entry| (entry, replies.is_empty()))
                .chain(replies.iter().enumerate().flat_map(|(n, r)| {
                    array(&r["Files"])
                        .iter()
                        .map(move |entry| (entry, n + 1 == replies.len()))
                }))
                .chain(
                    array(&q["Items"])
                        .iter()
                        .filter(|m| {
                            m["Kind"] == "steer"
                                && matches!(text(&m["State"]), "accepted" | "dispatching")
                                && m["TargetTurnId"] == turn["Id"]
                        })
                        .flat_map(|m| array(&m["Entries"]).iter().map(|e| (e, true))),
                );
            for (entry, active) in entries {
                if entry.get(compat::KEY).is_some() || entry["SentAttachmentPart"] == false {
                    continue;
                }
                for (i, f) in array(&entry["Files"]).iter().enumerate() {
                    let item = Item::new(entry, i, f);
                    if last && active && f["ReferenceKind"] == "file" {
                        current.insert(item.handle.clone());
                    }
                    if seen.insert(item.handle.clone()) {
                        items.push(item)
                    }
                }
            }
        }
        Self {
            current,
            items,
            dir: root(),
        }
    }
    pub fn enabled(&self) -> bool {
        !self.items.is_empty()
    }
    pub fn tools() -> Vec<Value> {
        let mut tools = vec![];
        for (name, desc, args) in [
            (
                "list_attachments",
                "List sent snapshots and live references, with source form and purpose.",
                "offset limit",
            ),
            (
                "list_attachment_directory",
                "Page through the current contents of a directory handle.",
                "handle offset limit",
            ),
            (
                "read_attachment",
                "Read UTF-8 text. Offset and max_chars are UTF-16 units. Follow next_offset.",
                "handle offset max_chars",
            ),
            (
                "read_attachment_media",
                "View a PNG, JPEG, GIF, WebP or PDF using its handle.",
                "handle",
            ),
            (
                "search_attachments",
                "Find literal text across sent attachments. Check reported coverage.",
                "query offset limit",
            ),
        ] {
            let fields = args.split_whitespace().collect::<Vec<_>>();
            let mut props = json!({});
            for k in &fields {
                props[*k] =
                    json!({"type":if matches!(*k,"handle"|"query"){"string"}else{"integer"}})
            }
            tools.push(json!({"type":"function","name":name,"description":desc,"parameters":{"type":"object","properties":props,"required":fields,"additionalProperties":false},"strict":true}));
        }
        tools
    }
    fn resolve(&self, handle: &str) -> Result<(&Item, Option<PathBuf>)> {
        let (root, child) = handle
            .split_once('.')
            .map_or((handle, None), |(a, b)| (a, Some(b)));
        let item = self
            .items
            .iter()
            .find(|i| i.handle == root)
            .context("unknown_handle")?;
        let path = if let Some(s) = child {
            ensure!(
                item.file["ReferenceKind"] == "directory" && s.len() <= 131072,
                "unknown_handle"
            );
            let rel = String::from_utf8(URL_SAFE_NO_PAD.decode(s).context("unknown_handle")?)
                .context("unknown_handle")?;
            ensure!(rel.split(['\\', '/']).all(checked_name), "unknown_handle");
            Some(item.path().join(rel))
        } else if matches!(text(&item.file["ReferenceKind"]), "directory" | "file") {
            Some(item.path().to_owned())
        } else {
            None
        };
        Ok((item, path))
    }
    fn list(
        &self,
        item: &Item,
        path: &Path,
        handle: &str,
        offset: usize,
        limit: usize,
    ) -> Result<Value> {
        ensure!(item.file["ReferenceKind"] == "directory", "not_directory");
        let _guard = checked(path, true)?;
        let mut entries = vec![];
        let mut more = false;
        for child in fs::read_dir(path)?.skip(offset).take(limit + 1) {
            if entries.len() == limit {
                more = true;
                break;
            }
            let child = child?;
            let name = child.file_name();
            let info = fs::symlink_metadata(child.path())?;
            let blocked = info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
                || !name.to_str().is_some_and(checked_name);
            entries.push(json!({"name":name.to_string_lossy(),"kind":if info.is_dir(){"directory"}else{"file"},
                "handle":if blocked{None}else{Some(item.child(&child.path())?)},"error":blocked.then_some("reparse_point")}));
        }
        Ok(
            json!({"handle":handle,"offset":offset,"entries":entries,"returned":entries.len(),"listing_complete":!more,"next_offset":more.then_some(offset+entries.len())}),
        )
    }
    fn bytes(&self, item: &Item, path: Option<&Path>, cap: usize) -> Result<Vec<u8>> {
        let mut opened = if let Some(p) = path {
            checked(p, false)?
        } else if let Some(id) = item.file["BlobId"].as_str() {
            blob(&self.dir, id)?
        } else {
            let encoded = text(&item.file["Base64"]);
            ensure!(encoded.len() <= cap.div_ceil(3) * 4, "too_large");
            let decoded = STANDARD.decode(encoded).context("invalid_snapshot")?;
            ensure!(decoded.len() <= cap, "too_large");
            return Ok(decoded);
        };
        ensure!(opened.file.metadata()?.len() <= cap as u64, "too_large");
        let mut bytes = vec![];
        Read::by_ref(&mut opened.file)
            .take(cap as u64 + 1)
            .read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= cap, "too_large");
        Ok(bytes)
    }
    pub fn call(&self, name: &str, args: &str) -> Value {
        self.run(name, args)
            .unwrap_or_else(|e| json!({"error":e.to_string()}))
    }
    fn run(&self, name: &str, args: &str) -> Result<Value> {
        let a: Value = serde_json::from_str(args).context("invalid_arguments")?;
        let n = |k: &str| {
            a[k].as_i64()
                .map(|n| n.max(0) as usize)
                .context("invalid_arguments")
        };
        let page = || -> Result<_> { Ok((n("offset")?, n("limit")?.clamp(1, 30))) };
        if name == "list_attachments" {
            let (offset, limit) = page()?;
            let offset = offset.min(self.items.len());
            let next = (offset + limit).min(self.items.len());
            return Ok(
                json!({"total":self.items.len(),"offset":offset,"returned":next-offset,"next_offset":(next<self.items.len()).then_some(next),"items":self.items[offset..next].iter().map(Item::summary).collect::<Vec<_>>()}),
            );
        }
        if name == "search_attachments" {
            let (offset, limit) = page()?;
            return self.search(text(&a["query"]), offset, limit);
        }
        let handle = text(&a["handle"]);
        let (item, path) = self.resolve(handle)?;
        if name == "list_attachment_directory" {
            let (offset, limit) = page()?;
            return self.list(
                item,
                path.as_deref().context("not_directory")?,
                handle,
                offset,
                limit,
            );
        }
        let label = path
            .as_deref()
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or(text(&item.file["Name"]));
        if name == "read_attachment_media" {
            let bytes = self.bytes(item, path.as_deref(), 32 << 20)?;
            let media = match &bytes[..] {
                [0x89, b'P', b'N', b'G', 13, 10, 26, 10, ..] => "image/png",
                [0xff, 0xd8, 0xff, ..] => "image/jpeg",
                [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => "image/gif",
                [
                    b'R',
                    b'I',
                    b'F',
                    b'F',
                    _,
                    _,
                    _,
                    _,
                    b'W',
                    b'E',
                    b'B',
                    b'P',
                    ..,
                ] => "image/webp",
                [b'%', b'P', b'D', b'F', b'-', ..] => "application/pdf",
                _ => anyhow::bail!("unsupported_media"),
            };
            ensure!(
                path.is_some() || item.file["MimeType"] == media,
                "media_type_mismatch"
            );
            let url = format!("data:{media};base64,{}", STANDARD.encode(bytes));
            return Ok(if media == "application/pdf" {
                json!({"type":"input_file","filename":label,"file_data":url})
            } else {
                json!({"type":"input_image","image_url":url})
            });
        }
        ensure!(
            name == "read_attachment" && (path.is_some() || item.file["MimeType"] == "text/plain"),
            "unsupported_media"
        );
        let bytes = self.bytes(item, path.as_deref(), 64 << 20)?;
        let body = as_text(&bytes)?;
        ensure!(
            a["offset"].as_i64().is_some_and(|v| v >= 0),
            "invalid_offset"
        );
        let offset = n("offset")?;
        let mut count = n("max_chars")?.clamp(2, 24000);
        let total = body.encode_utf16().count();
        let mut from = 0;
        let mut skipped = 0;
        for c in body.chars() {
            if skipped >= offset {
                break;
            }
            from += c.len_utf8();
            skipped += c.len_utf16()
        }
        ensure!(skipped == offset, "invalid_offset");
        loop {
            let mut used = 0;
            let mut end = from;
            for c in body[from..].chars() {
                if used + c.len_utf16() > count {
                    break;
                }
                used += c.len_utf16();
                end += c.len_utf8()
            }
            let next = offset + used;
            let result = json!({"handle":handle,"name":label,"offset":offset,"total_chars":total,"returned_chars":used,"next_offset":(next<total).then_some(next),"content":&body[from..end]});
            if count <= 2 || result.to_string().encode_utf16().count() <= 26000 {
                return Ok(result);
            }
            count = (count / 2).max(2)
        }
    }
}
fn as_text(bytes: &[u8]) -> Result<&str> {
    ensure!(!bytes.contains(&0), "unsupported_encoding");
    Ok(std::str::from_utf8(bytes)
        .context("unsupported_encoding")?
        .trim_start_matches('\u{feff}'))
}

impl Catalog {
    fn search(&self, q: &str, offset: usize, limit: usize) -> Result<Value> {
        ensure!(
            (1..=500).contains(&q.encode_utf16().count()),
            "invalid_query"
        );
        let re = regex::RegexBuilder::new(&regex::escape(q))
            .case_insensitive(true)
            .build()?;
        let (
            mut failed,
            mut unsupported,
            mut limited,
            mut scanned,
            mut total,
            mut seen,
            mut reparse,
        ) = (0, 0, 0, 0, 0, 0, 0);
        let mut matches = vec![];
        let mut remaining = 64 << 20;
        let mut pending: Vec<_> = self
            .items
            .iter()
            .rev()
            .map(|i| {
                (
                    i,
                    i.file["ReferenceKind"]
                        .is_string()
                        .then(|| i.path().to_owned()),
                )
            })
            .collect();
        while let Some((item, path)) = pending.pop() {
            if seen >= 10000 || scanned + failed + unsupported >= 5000 || remaining == 0 {
                limited += pending.len() + 1;
                break;
            }
            seen += 1;
            if let Some(p) = path.as_ref() {
                let Ok(info) = fs::symlink_metadata(p) else {
                    failed += 1;
                    continue;
                };
                if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    reparse += 1;
                    continue;
                }
                if info.is_dir() {
                    if item.file["ReferenceKind"] != "directory" {
                        failed += 1;
                        continue;
                    }
                    let Ok(_guard) = checked(p, true) else {
                        failed += 1;
                        continue;
                    };
                    let Ok(children) = fs::read_dir(p) else {
                        failed += 1;
                        continue;
                    };
                    for child in children {
                        if seen + pending.len() >= 10000 {
                            limited += 1;
                            break;
                        }
                        match child {
                            Ok(c) => pending.push((item, Some(c.path()))),
                            Err(_) => failed += 1,
                        }
                    }
                    continue;
                }
            } else if item.file["MimeType"] != "text/plain" {
                unsupported += 1;
                continue;
            }
            let handle = if let Some(p) = path.as_ref().filter(|p| p.as_path() != item.path()) {
                let Ok(h) = item.child(p) else {
                    failed += 1;
                    continue;
                };
                h
            } else {
                item.handle.clone()
            };
            let name = path
                .as_ref()
                .and_then(|p| p.file_name()?.to_str())
                .unwrap_or(text(&item.file["Name"]));
            let bytes = match self.bytes(item, path.as_deref(), remaining.min(8 << 20)) {
                Ok(bytes) => bytes,
                Err(e) => {
                    if e.to_string() == "too_large" {
                        limited += 1
                    } else {
                        failed += 1
                    }
                    continue;
                }
            };
            remaining -= bytes.len();
            let Ok(body) = as_text(&bytes) else {
                unsupported += 1;
                continue;
            };
            scanned += 1;
            for hit in re.find_iter(body) {
                if total >= offset && matches.len() < limit {
                    let start = body[..hit.start()]
                        .char_indices()
                        .rev()
                        .nth(79)
                        .map_or(0, |(n, _)| n);
                    let end = body[hit.end()..]
                        .char_indices()
                        .nth(80)
                        .map_or(body.len(), |(n, _)| hit.end() + n);
                    matches.push(json!({"handle":handle,"name":name,"char_offset":body[..hit.start()].encode_utf16().count(),"excerpt":&body[start..end]}));
                }
                total += 1;
            }
        }
        let next = offset + matches.len();
        Ok(
            json!({"query":q,"total_attachments":self.items.len(),"total_matches":total,"scanned_text_files":scanned,"unsupported_files":unsupported,"failed_files":failed,"limited_paths":limited,"reparse_paths":reparse,"search_complete":limited+failed+unsupported+reparse==0,"offset":offset,"returned":matches.len(),"next_offset":(next<total).then_some(next),"matches":matches}),
        )
    }
}

impl Workspace {
    pub(super) fn remove_file(
        &mut self,
        i: usize,
        idx: usize,
        file: usize,
        cx: &mut Context<Self>,
    ) {
        let b = self.ai.book.as_mut().unwrap();
        let Some(entries) = b.edit_header(i)["Entries"].as_array_mut() else {
            return;
        };
        let Some(e) = entries.get_mut(idx) else {
            return;
        };
        if e["EntryKind"] != "attachment" || e["State"] == "提交中" {
            return;
        }
        let Some(files) = e["Files"].as_array_mut() else {
            return;
        };
        if file >= files.len() {
            return;
        }
        let folder = text(&files[file]["FolderPath"]).to_lowercase();
        if folder.is_empty() {
            files.remove(file);
        } else {
            files.retain(|f| text(&f["FolderPath"]).to_lowercase() != folder);
        }
        if files.is_empty()
            && text(&e["Question"]).trim().is_empty()
            && e["AnswerAnchor"].is_null()
            && ["Images", "Sources", "PdfBlocks"]
                .iter()
                .all(|key| array(&e[*key]).is_empty())
        {
            entries.remove(idx);
        }
        self.update_files(i, cx)
    }
    pub(super) fn pick(
        &mut self,
        i: usize,
        origin: Option<(usize, String, String, String)>,
        kind: Kind,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dialog = FileDialog::new()
            .set_parent(w)
            .set_directory(&self.project.root);
        let b = self.ai.book.as_ref().unwrap();
        let mut entry = json!({"Id":uid(),"EntryKind":"attachment","Title":"附件","Question":"","Selected":true,"Files":[]});
        if let Some((n, id, label, seg)) = origin {
            let t = &b.turns(i)[n];
            let input = if t["EndReason"] == "input" {
                Some(seg)
            } else {
                None
            };
            entry[ORIGIN] = json!({"Version":1,"ConversationId":b.id(i),"ConversationTitle":b.header(i)["Title"],"TurnId":t["Id"],"TurnNumber":n+1,"FieldId":id,"Purpose":label,"InputSegmentId":input})
        }
        let chat = self.ai.chats.get_mut(&i).unwrap();
        chat.reading += 1;
        let owner = chat.composer.entity_id();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let chosen = match kind {
                Kind::Upload => dialog.set_title("选择要上传的文件").pick_files().await,
                Kind::File => dialog.set_title("选择要引用的文件").pick_files().await,
                Kind::Directory => dialog
                    .set_title("选择要引用的文件夹")
                    .pick_folder()
                    .await
                    .map(|p| vec![p]),
            }
            .unwrap_or_default();
            // Canceling the picker starts no upload. Only a form upload
            // changes what a queued answer can include.
            let tracked = kind == Kind::Upload && !entry[ORIGIN].is_null() && !chosen.is_empty();
            if tracked
                && !this
                    .update(cx, |ws, _| {
                        let Some(chat) = ws
                            .ai
                            .chats
                            .get_mut(&i)
                            .filter(|c| c.composer.entity_id() == owner)
                        else {
                            return false;
                        };
                        chat.form_reads.begin();
                        true
                    })
                    .unwrap_or(false)
            {
                return;
            }
            let (files, errors) = cx
                .background_spawn(async move {
                    let mut files = vec![];
                    let mut errors = vec![];
                    for handle in chosen {
                        let path = handle.path().to_owned();
                        match prepare(&root(), &path, kind) {
                            Ok(f) => files.push(f),
                            Err(e) => errors.push(format!("无法添加 {}。{e:#}", path.display())),
                        }
                    }
                    (files, errors)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(chat) = this
                    .ai
                    .chats
                    .get_mut(&i)
                    .filter(|c| c.composer.entity_id() == owner)
                else {
                    return;
                };
                chat.reading -= 1;
                cx.notify();
                if !errors.is_empty() {
                    this.message = errors.join(" ")
                }
                let b = this.ai.book.as_mut().unwrap();
                let added = if files.is_empty() {
                    false
                } else if !entry[ORIGIN].is_null()
                    && (!b.active(i)
                        || !b.turns(i).iter().enumerate().any(|(n, t)| {
                            matches_form(&entry, b.header(i), t)
                                && !chat.rows[n].form.locked
                                && chat.rows[n]
                                    .form
                                    .files
                                    .contains_key(text(&entry[ORIGIN]["FieldId"]))
                        }))
                {
                    this.message = "会话已切换或表单已提交，请在目标会话中重新添加附件。".into();
                    false
                } else {
                    entry["Files"] = Value::Array(files);
                    let entries = &mut b.edit_header(i)["Entries"];
                    if entries.is_null() {
                        *entries = json!([])
                    }
                    if let Some(list) = entries.as_array_mut() {
                        list.push(entry);
                        true
                    } else {
                        this.message = "附件列表损坏".into();
                        false
                    }
                };
                let mut paused = false;
                if tracked && let Some(complete) = chat.form_reads.finish(added) {
                    if chat.status == FORM_READING {
                        chat.status.clear();
                    }
                    if b.active(i) && queue::visible(&b.header(i)[queue::KEY]).any(queue::pending) {
                        match queue::pause_for_upload(&mut b.edit_header(i)[queue::KEY], complete) {
                            Ok(Some(reason)) => {
                                chat.status = reason.into();
                                paused = true;
                            }
                            Ok(None) => {}
                            Err(e) => this.message = format!("{e:#}"),
                        }
                    }
                }
                if added {
                    this.update_files(i, cx)
                }
                // Include any invalidated grades in the same save as the new files.
                if paused && let Err(error) = this.ai.book.as_mut().unwrap().save() {
                    this.message = format!("保存附件和队列失败。{error:#}")
                }
            });
        })
        .detach()
    }
}

// The final callback must still report a failure in an earlier parallel
// read. Form field identifiers are scoped to one chat, as is this batch.
#[derive(Default)]
pub(super) struct FormReads {
    pending: usize,
    failed: bool,
}
pub(super) const FORM_READING: &str = "正在读取表单附件，请等待读取完成后再发送或排队。";
impl FormReads {
    fn begin(&mut self) {
        self.pending += 1;
    }
    pub(super) fn ready(&self) -> Result<()> {
        ensure!(self.pending == 0, FORM_READING);
        Ok(())
    }
    fn finish(&mut self, added: bool) -> Option<bool> {
        self.failed |= !added;
        self.pending -= 1;
        if self.pending != 0 {
            return None;
        }
        Some(!std::mem::take(&mut self.failed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn form_read_batch_keeps_failure_and_existing_message_snapshot() {
        let mut batch = FormReads::default();
        let other = FormReads::default();
        let item = json!({"Id":"old","Kind":"queue","Prompt":"待发","State":"pending","Entries":[{"Id":"kept"}]});
        let mut q = json!({"Version":1,"Items":[item.clone()],"Paused":false});
        batch.begin();
        batch.begin();
        assert!(batch.ready().is_err() && other.ready().is_ok());
        assert_eq!(batch.finish(false), None);
        assert!(batch.ready().is_err());
        let success = batch.finish(true).unwrap();
        assert!(!success);
        assert!(batch.ready().is_ok());
        assert!(
            queue::pause_for_upload(&mut q, success)
                .unwrap()
                .unwrap()
                .contains("未能添加")
        );
        assert!(queue::next(&q).is_none());
        assert_eq!(q["Items"][0], item);
        batch.begin();
        let success = batch.finish(true).unwrap();
        assert!(success);
        assert!(
            queue::pause_for_upload(&mut q, success)
                .unwrap()
                .unwrap()
                .contains("不包含新附件")
        );
        assert_eq!(q["Items"][0], item);
        q["Items"][0]["Kind"] = json!("steer");
        let old = q.clone();
        assert_eq!(queue::pause_for_upload(&mut q, false).unwrap(), None);
        assert_eq!(q, old);
    }
    #[::core::prelude::v1::test]
    fn batch_limit_counts_source_anchor_and_serialized_exercises() {
        let entries =
            [json!({"Question":"问","Sources":[{"Text":"文"}],"AnswerAnchor":{"Quote":"😀"}})];
        let forms = [json!({"TurnId":"a","Values":{"text:q":"是"},"AmbiguousLegacy":{"a":"b"}})];
        let form = form::describe(&forms[0]);
        assert!(form.contains("\\u662F") && form.contains("请先向用户核对"));
        let mut s = "x".repeat(80000 - 4 - form.encode_utf16().count() - 100);
        validate_batch(&s, &entries, &forms).unwrap();
        s.push('字');
        assert!(validate_batch(&s, &entries, &forms).is_err());
    }

    fn entry(id: &str, files: Vec<Value>) -> Value {
        json!({"Id":id,"EntryKind":"attachment","Files":files})
    }
    #[::core::prelude::v1::test]
    fn snapshot_live_directory_pagination_and_integrity() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let blobs = dir.path().join("attachments");
        let base = dir.path().join("目录");
        fs::create_dir(&base)?;
        let path = base.join("测试.md");
        fs::write(&path, "中🧭文")?;
        let file = prepare(&blobs, &path, Kind::Upload)?;
        assert_eq!(file, prepare(&blobs, &path, Kind::Upload)?);
        let live = prepare(&blobs, &path, Kind::File)?;
        let folder = prepare(&blobs, &base, Kind::Directory)?;
        assert!(text(&folder["Name"]).ends_with('\\'));
        let sent = entry("sent", vec![file.clone(), live, folder]);
        let mut catalog = Catalog::new(&[json!({"SentAnnotations":[sent]})]);
        catalog.dir = blobs.clone();
        fs::write(&path, "Changed")?;
        let run = |tool, args: Value| catalog.call(tool, &args.to_string());
        let list = run("list_attachments", json!({"offset":0,"limit":2}));
        assert_eq!(list["total"], 3);
        assert_eq!(list["next_offset"], 2);
        let read = |handle: &str, offset, limit| {
            run(
                "read_attachment",
                json!({"handle":handle,"offset":offset,"max_chars":limit}),
            )
        };
        let id = &catalog.items[0].handle;
        assert_eq!(read(id, 0, 2)["content"], "中");
        assert_eq!(read(id, 1, 2)["content"], "🧭");
        assert_eq!(read(id, 2, 2)["error"], "invalid_offset");
        assert_eq!(read(id, 3, 2)["content"], "文");
        assert_eq!(read(&catalog.items[1].handle, 0, 50)["content"], "Changed");
        let root = &catalog.items[2].handle;
        let page = run(
            "list_attachment_directory",
            json!({"handle":root,"offset":0,"limit":1}),
        );
        assert_eq!(
            read(text(&page["entries"][0]["handle"]), 0, 50)["content"],
            "Changed"
        );
        for escape in [
            r"..\secret.txt",
            r"C:\secret.txt",
            r"\\server\share",
            r"x:stream",
            r"sub/../secret.txt",
            "LPT1",
            "CON.txt",
            ".",
            "",
        ] {
            assert_eq!(
                read(&format!("{root}.{}", URL_SAFE_NO_PAD.encode(escape)), 0, 5)["error"],
                "unknown_handle"
            )
        }
        let hits = run(
            "search_attachments",
            json!({"query":"CHANGE","offset":0,"limit":1}),
        );
        assert_eq!(hits["total_matches"], 2);
        assert_eq!(hits["next_offset"], 1);
        fs::write(blobs.join(text(&file["BlobId"])), "damaged")?;
        assert_eq!(read(id, 0, 10)["error"], "invalid_snapshot");
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn media_requires_matching_content() {
        let mut f = json!({"Name":"sheet.pdf","MimeType":"application/pdf","Base64":STANDARD.encode(b"%PDF-1.7")});
        let check = |f: Value| {
            let c = Catalog::new(&[json!({"SentAnnotations":[entry("file",vec![f])]})]);
            c.call(
                "read_attachment_media",
                &json!({"handle":c.items[0].handle}).to_string(),
            )
        };
        assert_eq!(check(f.clone())["type"], "input_file");
        f["MimeType"] = json!("image/png");
        assert_eq!(check(f.clone())["error"], "media_type_mismatch");
        f["Base64"] = json!(STANDARD.encode(b"plain text"));
        assert_eq!(check(f)["error"], "unsupported_media");
    }
    #[::core::prelude::v1::test]
    fn confirming_only_consumes_the_current_question() -> Result<()> {
        let turn = json!({"Id":"t","EndReason":"input","PendingInputSegmentIds":["b"],"InputReplies":[{"SegmentIds":["a"]}]});
        let turns = vec![turn];
        let mut e = entry("b", vec![json!({"Name":"test.md"})]);
        e[ORIGIN] =
            json!({"ConversationId":"c","TurnId":"t","InputSegmentId":"b","FieldId":"data"});
        let mut prev = e.clone();
        prev[ORIGIN]["InputSegmentId"] = json!("a");
        let mut off = e.clone();
        off["AttachmentSelection"] = json!(false);
        let other = entry("general", vec![json!({"Name":"other.txt"})]);
        let h = json!({"Id":"c","Entries":[prev,other,e,off]});
        let (sent, kept) = take_selected(&h, &turns, Some(0))?;
        assert_eq!(sent, vec![e.clone()]);
        assert_eq!(kept, vec![prev.clone(), other.clone(), off.clone()]);
        let (sent, kept) = take_selected(&h, &turns, None)?;
        assert_eq!(sent, vec![other]);
        assert_eq!(kept, vec![prev, e, off]);
        Ok(())
    }
}
