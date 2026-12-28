//! The root directory identifies a project even when its name changes.
use super::*;
mod legacy;
mod placement;
pub(crate) use placement::Frame;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::Component};
#[cfg(windows)]
fn identity(root: &Path) -> Option<String> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, GetFileInformationByHandle,
    };
    let file = fs::OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(root)
        .ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The handle remains open for the call and info is writable for its entire size.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nFileIndexHigh | info.nFileIndexLow == 0
    {
        return None;
    }
    Some(format!(
        "directory:{:08X}{:08X}{:08X}{:08X}{:08X}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime
    ))
}
#[cfg(not(windows))]
fn identity(_root: &Path) -> Option<String> {
    None
}
pub(crate) fn id(root: &Path) -> String {
    let key =
        identity(root).unwrap_or_else(|| format!("path:{}", root.to_string_lossy().to_uppercase()));
    storage_id(&key)
}
fn storage_id(key: &str) -> String {
    use std::fmt::Write;
    let mut result = String::with_capacity(64);
    for b in Sha256::digest(key.as_bytes()) {
        write!(&mut result, "{b:02X}").unwrap()
    }
    result
}
// A project can carry this lookup hint when renamed. Never use an id
// supplied by project contents to select a notebook on this machine.
fn write_index(root: &Path) -> Result<()> {
    let Some(identity) = identity(root) else {
        return Ok(());
    };
    let file = storage::project_file(root, "workspace.json")?;
    let key = storage_id(&identity);
    let data = if file.try_exists()? {
        if file.metadata()?.len() > 4096 {
            return Ok(());
        }
        let mut data: serde_json::Value = serde_json::from_slice(&fs::read(&file)?)?;
        if data["Version"] != 1 || data["StorageId"] == key {
            return Ok(());
        }
        data["StorageId"] = serde_json::Value::String(key);
        data
    } else {
        serde_json::json!({"Version":1,"StorageId":key})
    };
    fs::create_dir_all(file.parent().unwrap())?;
    storage::replace(&file, &serde_json::to_vec(&data)?)
}
fn path(root: &Path) -> PathBuf {
    storage::home()
        .join("layouts")
        .join(format!("{}.json", id(root)))
}
#[derive(Serialize, Deserialize)]
struct Entry {
    file: PathBuf,
    page: usize,
    #[serde(default)]
    entry: bool,
    width: Option<f32>,
    manual_zoom: Option<f32>,
    paper: Option<zoom::Anchor>,
    #[serde(default)]
    caret: [u32; 2],
    #[serde(skip)]
    previous: Option<legacy::Selection>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    selections: Vec<(std::ops::Range<usize>, bool)>,
    #[serde(default)]
    offset: [f32; 2],
}
#[derive(Serialize, Deserialize)]
struct Snapshot {
    version: u32,
    #[serde(default)]
    window: Option<placement::Placement>,
    documents: Vec<Entry>,
    #[serde(default)]
    chats: Vec<String>,
    layout: dock::Layout,
    #[serde(default)]
    primary: Option<usize>,
    #[serde(default)]
    active_entry: Option<usize>,
    #[serde(default)]
    active_source: Option<usize>,
    #[serde(default)]
    priority: Vec<PathBuf>,
    sidebar: bool,
    #[serde(default)]
    sidebar_width: Option<f32>,
    side: usize,
}
fn resolve(root: &Path, file: &Path) -> Option<PathBuf> {
    if !storage::editable(file) || !file.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let p = root.join(file);
    if !latex::safe(root, &p) {
        return None;
    }
    if !p
        .canonicalize()
        .ok()?
        .starts_with(root.canonicalize().ok()?)
    {
        return None;
    }
    Some(p)
}
impl Workspace {
    pub fn save_layout(&self, cx: &App) -> Result<()> {
        if self.tabs.is_empty() || !self.history_writable {
            return Ok(());
        }
        let root = &self.project.root;
        let file = path(root);
        // Local history is also available when the project is read-only.
        let _ = write_index(root);
        let mut documents = vec![];
        for t in &self.tabs {
            let editor = t.editor.read(cx);
            let caret = editor.cursor_position();
            let offset = editor.scroll_offset();
            documents.push(Entry {
                caret: [caret.line, caret.character],
                previous: None,
                selections: {
                    let mut saved = editor.selections();
                    if saved.len() == 1 && saved[0].0.is_empty() {
                        saved.clear();
                    }
                    saved
                },
                offset: [f32::from(offset.x), f32::from(offset.y)],
                file: t
                    .doc
                    .path
                    .strip_prefix(root)
                    .map(Path::to_owned)
                    .unwrap_or_else(|_| t.doc.path.file_name().unwrap().into()),
                page: t.pages.current,
                entry: t.is_entry(),
                width: t.pages.retained_width.map(f32::from),
                manual_zoom: t.pages.zoom.manual,
                paper: t
                    .pdf
                    .as_ref()
                    .and_then(|pdf| t.pages.remember(&pdf.pages))
                    .or(t.pages.zoom.pending),
            })
        }
        let record = Snapshot {
            version: 1,
            window: self.frame.saved,
            documents,
            chats: self.ai.ids(),
            layout: self.layout.clone(),
            primary: self.project.primary,
            active_entry: self.project.active_entry,
            active_source: self.last_source(),
            priority: self.project.priority.clone(),
            side: self.side,
            sidebar: self.sidebar,
            sidebar_width: Some(self.project.sidebar_width),
        };
        fs::create_dir_all(file.parent().unwrap())?;
        storage::replace(&file, &serde_json::to_vec_pretty(&record)?)
    }
    pub fn restore_layout(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let root = self.project.root.clone();
        let file = path(&root);
        let mut record: Snapshot = if file.try_exists()? {
            anyhow::ensure!(file.metadata()?.len() <= 8 * 1024 * 1024, "布局文件过大");
            serde_json::from_slice(&fs::read(file)?)?
        } else if let Some(original) =
            legacy::load(&root, &self.tabs[0].doc.path, self.ai.active_id())?
        {
            original
        } else {
            return Ok(());
        };
        anyhow::ensure!(record.version == 1, "布局来自其他版本");
        let mut map = vec![None; record.documents.len()];
        for (old, entry) in record.documents.iter().enumerate() {
            if !entry.entry
                && record.layout.owner(Key::Source(old)).is_none()
                && record.layout.owner(Key::Preview(old)).is_none()
            {
                continue;
            }
            let Some(p) = resolve(&root, &entry.file) else {
                continue;
            };
            let i = if let Some(i) = self
                .tabs
                .iter()
                .position(|t| storage::same(&t.doc.path, &p))
            {
                i
            } else if let Ok(doc) = Document::load(&p) {
                self.attach(doc, w, cx)
            } else {
                continue;
            };
            if (entry.entry || record.layout.owner(Key::Preview(old)).is_some()) && storage::tex(&p)
            {
                self.promote(i)
            }
            let doc = &self.tabs[i].doc;
            self.tabs[i].editor.update(cx, |editor, cx| {
                let [line, col] = entry.caret;
                let [x, y] = entry.offset;
                if let Some(previous) = &entry.previous {
                    editor.set_selections(vec![previous.bytes(&doc.text, doc.crlf)], cx);
                } else if !entry.selections.is_empty() {
                    editor.set_selections(
                        entry
                            .selections
                            .iter()
                            .filter(|(r, _)| {
                                r.start <= r.end
                                    && doc.text.is_char_boundary(r.start)
                                    && doc.text.is_char_boundary(r.end)
                            })
                            .cloned()
                            .collect(),
                        cx,
                    );
                } else if line != 0 || col != 0 {
                    editor.set_cursor_position(Position::new(line, col), w, cx);
                }
                if x < 0. || y < 0. {
                    editor.set_scroll_offset(point(px(x.min(0.)), px(y.min(0.))), cx);
                }
            });
            self.tabs[i].pages.current = entry.page;
            self.tabs[i].pages.zoom.manual = entry
                .manual_zoom
                .filter(|z| (0.2..=if self.settings.auto_crop_pdf { 8. } else { 3. }).contains(z));
            self.tabs[i].pages.zoom.pending = entry.paper;
            self.tabs[i].pages.retained_width =
                entry.width.filter(|n| (32.0..=32768.0).contains(n)).map(px);
            map[old] = Some(i);
        }
        let mapped = |id: Option<usize>| {
            id.and_then(|idx| map.get(idx).copied().flatten())
                .filter(|&i| self.tabs[i].is_entry())
        };
        self.project.primary = mapped(record.primary).or(self.project.primary);
        self.project.active_entry = mapped(record.active_entry).or(self.project.primary);
        self.project.priority = record.priority;
        let mut chats = vec![None; record.chats.len()];
        for (old, id) in record.chats.iter().enumerate() {
            if record.layout.owner(Key::Chat(old)).is_some()
                && let Some(i) = self.ai.find(id)
            {
                self.load_chat(i, w, cx)?;
                chats[old] = Some(i);
            }
        }
        if record.layout.owner(Key::History).is_some() {
            self.load_library(w, cx)?
        }
        if record.layout.owner(Key::Settings).is_some() {
            self.load_profiles(cx)?
        }
        record.layout.remap(|k| {
            if matches!(k, Key::History | Key::Relations | Key::Settings) {
                return Some(k);
            }
            if let Key::Chat(old) = k {
                return (*chats.get(old)?).map(Key::Chat);
            }
            let i = (*map.get(k.index())?)?;
            if k.preview() {
                self.tabs[i].is_entry().then_some(Key::Preview(i))
            } else {
                Some(Key::Source(i))
            }
        });
        self.frame.restore(record.window, w, cx);
        self.layout = record.layout;
        // A Markdown launch path can be a background tab in a restored TeX
        // group. Preserve the editor that supplied the composer context.
        let source = record
            .active_source
            .and_then(|old| map.get(old).copied().flatten())
            .filter(|&i| self.layout.owner(Key::Source(i)).is_some())
            .or_else(|| {
                map.iter().flatten().copied().find(|&i| {
                    self.layout
                        .owner(Key::Source(i))
                        .is_some_and(|(_, g)| g.active == Key::Source(i))
                })
            });
        if let Some(i) = source {
            self.active = i
        }
        self.ai.source_changed(source);
        self.side = record.side.min(5);
        self.sidebar = record.sidebar;
        self.project.sidebar_width = record
            .sidebar_width
            .unwrap_or(sidebar::DEFAULT_WIDTH)
            .clamp(242., 1000.);
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[::core::prelude::v1::test]
    fn project_identity_survives_rename_but_not_copy() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::create_dir(&a).unwrap();
        let before = id(&a);
        fs::rename(&a, &b).unwrap();
        fs::create_dir(&a).unwrap();
        assert_eq!(before, id(&b));
        assert_ne!(before, id(&a))
    }
    #[::core::prelude::v1::test]
    fn history_does_not_open_files_outside_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        fs::create_dir(&root).unwrap();
        fs::write(dir.path().join("outside.tex"), "").unwrap();
        assert!(resolve(&root, Path::new("../outside.tex")).is_none());
        assert!(resolve(&root, &dir.path().join("outside.tex")).is_none())
    }
}
