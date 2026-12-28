use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet},
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Settings {
    pub theme_id: String,
    pub word_wrap: bool,
    pub invert_pdf_colors: bool,
    pub auto_crop_pdf: bool,
    pub follow_mode: usize,
    pub compress_pdf_whitespace: bool,
    pub live_preview: bool,
    pub engine: usize,
    pub engine_path: String,
    pub synctex_path: String,
    pub debounce_ms: u64,
    pub auto_width_maximum_cm: f32,
    pub font_size: f32,
    pub editor_font_family: String,
    pub replace_currency_symbols: bool,
    pub recent_projects: Vec<PathBuf>,
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            theme_id: "ristretto".into(),
            word_wrap: true,
            invert_pdf_colors: true,
            auto_crop_pdf: true,
            follow_mode: 2,
            compress_pdf_whitespace: true,
            live_preview: true,
            engine: 0,
            engine_path: String::new(),
            synctex_path: String::new(),
            debounce_ms: 1000,
            auto_width_maximum_cm: 30.,
            font_size: 15.,
            editor_font_family: "Sarasa Mono SC, Cascadia Code, Consolas, Microsoft YaHei".into(),
            replace_currency_symbols: false,
            recent_projects: vec![],
            extra: BTreeMap::new(),
        }
    }
}

pub fn home() -> PathBuf {
    env::var_os("TEXEED_GPUI_HOME")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env::var_os("LOCALAPPDATA").expect("LocalAppData")).join("TeXeed-GPUI")
        })
}

pub fn same(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

impl Settings {
    pub fn read(dir: &Path) -> Result<Self> {
        let file = dir.join("settings.json");
        if !file.try_exists()? {
            return Ok(Self::default());
        }
        let data = fs::read_to_string(file)?;
        Ok(serde_json::from_str(data.trim_start_matches('\u{feff}'))?)
    }
    pub fn save(&self, dir: &Path) -> Result<()> {
        fs::create_dir_all(dir)?;
        replace(
            &dir.join("settings.json"),
            &serde_json::to_vec_pretty(self)?,
        )
    }
    pub fn visit(&mut self, path: &Path) {
        let root = path.parent().unwrap();
        self.recent_projects
            .retain(|p| !p.parent().is_some_and(|d| same(d, root)));
        self.recent_projects.insert(0, path.to_owned());
        self.recent_projects.truncate(10);
    }
    pub fn remove(&mut self, selection: &HashSet<PathBuf>) {
        self.recent_projects
            .retain(|p| !selection.iter().any(|s| same(s, p)));
    }
}
pub fn replace(path: &Path, data: &[u8]) -> Result<()> {
    let mut temp = NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(data)?;
    temp.as_file().sync_all()?;
    persist(temp, path)
}
pub(crate) fn persist(temp: NamedTempFile, path: &Path) -> Result<()> {
    // MoveFileExW also needs the extended path when the parent is short
    // but the final filename (e.g. a reading position) crosses MAX_PATH.
    #[cfg(windows)]
    let extended = if path.as_os_str().len() >= 248 {
        Some(
            path.parent()
                .unwrap()
                .canonicalize()?
                .join(path.file_name().unwrap()),
        )
    } else {
        None
    };
    #[cfg(windows)]
    let path = extended.as_deref().unwrap_or(path);
    // PersistError owns the temporary file. Release it before returning the error.
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub fn markdown(p: &Path) -> bool {
    matches!(ext(p).as_str(), "md" | "markdown")
}
pub fn editable(p: &Path) -> bool {
    supported(p)
        || matches!(
            ext(p).as_str(),
            "ltx"
                | "bib"
                | "sty"
                | "cls"
                | "bst"
                | "dtx"
                | "ins"
                | "def"
                | "clo"
                | "bbx"
                | "cbx"
                | "lbx"
                | "cfg"
                | "fd"
                | "txt"
                | "rst"
                | "adoc"
                | "csv"
                | "json"
                | "yaml"
                | "yml"
                | "toml"
                | "xml"
                | "sh"
                | "ps1"
                | "cmd"
                | "bat"
                | "py"
                | "lua"
        )
        || p.file_name().is_some_and(|n| {
            matches!(
                n.to_string_lossy().to_ascii_uppercase().as_str(),
                "MAKEFILE" | "README" | "LICENSE"
            )
        })
}
pub fn tex(p: &Path) -> bool {
    ext(p) == "tex"
}
pub fn supported(p: &Path) -> bool {
    markdown(p) || ext(p) == "tex"
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}

pub fn create(path: &Path) -> Result<()> {
    ensure!(supported(path), "仅支持 .tex、.md 和 .markdown 文档");
    let mut file = fs::File::create_new(path)?;
    if !markdown(path) {
        file.write_all(include_bytes!("../assets/new.tex"))?
    }
    file.sync_all()?;
    Ok(())
}

// Retain original bytes for external change detection and untouched line endings.
pub struct Document {
    pub writes: u64,
    pub path: PathBuf,
    disk: Vec<u8>,
    encoding: crate::encoding::Encoding,
    pub(crate) crlf: bool,
    pub text: String,
}
impl Document {
    pub fn identical(&self, other: &Self) -> bool {
        self.disk == other.disk
    }
    pub fn load(path: &Path) -> Result<Self> {
        let path = std::path::absolute(path)?;
        ensure!(editable(&path), "文件类型不支持");
        ensure!(!path.is_symlink(), "无法打开符号链接");
        ensure!(
            fs::metadata(&path)?.len() <= 8 * 1024 * 1024,
            "文本文件不能超过 8 MB"
        );
        let disk = fs::read(&path).with_context(|| format!("无法打开 {}", path.display()))?;
        let (encoding, source) = crate::encoding::Encoding::decode(&disk)?;
        let crlf = source.contains("\r\n");
        let text = source.replace("\r\n", "\n");
        Ok(Self {
            path,
            writes: 0,
            disk,
            text,
            encoding,
            crlf,
        })
    }
    fn unchanged(&self, root: &Path, expected: &[u8]) -> Result<()> {
        ensure!(
            crate::latex::safe(root, &self.path),
            "保存路径不在项目中或包含链接。"
        );
        ensure!(
            self.path.metadata()?.len() == expected.len() as u64
                && fs::read(&self.path)? == expected,
            "文件已在外部修改，保留当前编辑内容，未覆盖磁盘文件。{}",
            self.path.display()
        );
        Ok(())
    }
}

struct Staged<'a> {
    doc: &'a mut Document,
    text: String,
    bytes: Vec<u8>,
    file: Option<NamedTempFile>,
}
impl Staged<'_> {
    fn install(&mut self, root: &Path) -> Result<()> {
        self.doc.unchanged(root, &self.doc.disk)?;
        persist(self.file.take().unwrap(), &self.doc.path)
            .with_context(|| format!("无法替换 {}", self.doc.path.display()))?;
        Ok(())
    }
    fn rollback(&self, root: &Path) -> Result<()> {
        self.doc.unchanged(root, &self.bytes)?;
        replace(&self.doc.path, &self.doc.disk)
    }
}

// The filesystem has no cross-file atomic rename. Validate the complete
// batch first, then recheck each destination immediately before replacing it.
// On error, undo our own writes only where no later writer intervened.
pub fn save_batch<'a>(
    root: &Path,
    edits: impl IntoIterator<Item = (&'a mut Document, String)>,
) -> Result<()> {
    let mut saves = vec![];
    let mut seen = HashSet::new();
    for (doc, text) in edits {
        if text == doc.text {
            continue;
        }
        ensure!(
            seen.insert(doc.path.to_string_lossy().to_lowercase()),
            "重复的保存路径。"
        );
        doc.unchanged(root, &doc.disk)?;
        let bytes = if doc.crlf {
            doc.encoding
                .encode(&text.replace("\r\n", "\n").replace('\n', "\r\n"))
        } else {
            doc.encoding.encode(&text)
        };
        ensure!(
            bytes.len() <= 8 * 1024 * 1024,
            "文本文件不能超过 8 MB。{}",
            doc.path.display()
        );
        let mut file = tempfile::Builder::new()
            .prefix(".texeed-")
            .suffix(".tmp")
            .tempfile_in(doc.path.parent().unwrap())?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        saves.push(Staged {
            doc,
            text,
            bytes,
            file: Some(file),
        });
    }
    for i in 0..saves.len() {
        if let Err(e) = saves[i].install(root) {
            let mut failed = vec![];
            for previous in saves[..i].iter().rev() {
                if let Err(reason) = previous.rollback(root) {
                    failed.push(format!("{} ({reason:#})", previous.doc.path.display()))
                }
            }
            ensure!(
                failed.is_empty(),
                "{e:#}。以下文件无法恢复，已保留编辑内容。{}",
                failed.join("、")
            );
            return Err(e);
        }
    }
    for s in saves {
        s.doc.writes += 1;
        s.doc.disk = s.bytes;
        s.doc.text = s.text;
    }
    Ok(())
}
pub fn project_file(root: &Path, name: &str) -> Result<PathBuf> {
    let dir = root.join(".texeed");
    let path = dir.join(name);
    for p in [&dir, &path] {
        match fs::symlink_metadata(p) {
            Ok(m) => anyhow::ensure!(
                !crate::latex::reparse(&m),
                "项目设置路径不能包含目录联接或符号链接。"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn recent_is_per_directory_and_never_deletes_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let a = dir.join("a.tex");
        let b = dir.join("B.MARKDOWN");
        create(&a)?;
        create(&b)?;
        assert!(create(&a).is_err());
        let mut s = Settings::default();
        for i in 0..12 {
            s.visit(&dir.join(i.to_string()).join("main.tex"))
        }
        s.visit(&a);
        s.visit(&b);
        assert_eq!(s.recent_projects.len(), 10);
        assert_eq!(s.recent_projects[0], b);
        assert!(!s.recent_projects.contains(&a));
        s.remove(&HashSet::from([b.clone()]));
        s.save(dir)?;
        assert_eq!(Settings::read(dir)?.recent_projects.len(), 9);
        assert!(a.exists() && b.exists());
        assert!(fs::read(b)?.is_empty());
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn settings_preserve_unknown_values() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        fs::write(
            dir.join("settings.json"),
            r#"{"ThemeId":"github-light-default","Future":{"a":8}}"#,
        )?;
        let mut s = Settings::read(dir)?;
        assert!(s.word_wrap);
        s.word_wrap = false;
        s.save(dir)?;
        let s = Settings::read(dir)?;
        assert!(!s.word_wrap);
        assert_eq!(s.extra["Future"]["a"], 8);
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn batch_conflict_and_locked_second_file_preserve_both_drafts() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let (a, b) = (root.join("main.tex"), root.join("child.tex"));
        fs::write(&a, "A")?;
        fs::write(&b, "B")?;
        let (mut first, mut second) = (Document::load(&a)?, Document::load(&b)?);
        let mut save = || {
            save_batch(
                root,
                [(&mut first, "一".into()), (&mut second, "二".into())],
            )
        };
        fs::write(&b, "外部")?;
        assert!(save().is_err());
        assert_eq!(fs::read_to_string(&a)?, "A");
        assert_eq!(fs::read_to_string(&b)?, "外部");
        fs::write(&b, "B")?;
        let lock = fs::OpenOptions::new().read(true).share_mode(1).open(&b)?;
        let err = save().unwrap_err();
        assert!(err.to_string().contains("无法替换"));
        assert_eq!(fs::read_to_string(&a)?, "A");
        assert_eq!(fs::read_to_string(&b)?, "B");
        assert_eq!(fs::read_dir(root)?.count(), 2);
        drop(lock);
        save()?;
        assert_eq!(fs::read_to_string(a)?, "一");
        assert_eq!(fs::read_to_string(b)?, "二");
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn original_encoding_and_conflict() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = tmp.path().join("测试.MD");
        fs::write(&p, "\u{feff}稿\r\n一")?;
        let mut d = Document::load(&p)?;
        assert_eq!(d.text, "稿\n一");
        save_batch(tmp.path(), [(&mut d, "稿\n二".into())])?;
        assert_eq!(fs::read_to_string(&p)?, "\u{feff}稿\r\n二");
        fs::write(&p, "三")?;
        assert!(save_batch(tmp.path(), [(&mut d, "四".into())]).is_err());
        assert_eq!(fs::read_to_string(&p)?, "三");
        Ok(())
    }
}
