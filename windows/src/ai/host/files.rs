//! Discover the project independently of the compilation graph. Directory
//! handles stay open while enumerating descendants or reading their bytes.
use super::*;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fmt::Write as _,
    fs,
    io::Read,
    os::windows::fs::MetadataExt,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
};

const MAX_TEXT: u64 = 8 * 1024 * 1024;
const SEARCH_BUDGET: u64 = 64 * 1024 * 1024;

pub(super) fn source(p: &Path) -> bool {
    matches!(
        ext(p).as_str(),
        "tex"
            | "bib"
            | "sty"
            | "cls"
            | "bst"
            | "ltx"
            | "dtx"
            | "ins"
            | "def"
            | "clo"
            | "bbx"
            | "cbx"
            | "lbx"
            | "cfg"
            | "fd"
    )
}
fn ext(p: &Path) -> String {
    p.extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase()
}
fn metadata(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        ".latexmkrc" | ".vscode" | ".vscode/settings.json" | ".vscode/tasks.json"
    ) || lower.strip_prefix(".vscode/build").is_some_and(|name| {
        !name.contains('/')
            && matches!(
                ext(Path::new(&lower)).as_str(),
                "sh" | "py" | "bat" | "cmd" | "ps1"
            )
    })
}
fn readable(path: &Path) -> bool {
    storage::editable(path)
        || path.file_name().is_some_and(|name| {
            matches!(
                name.to_string_lossy().to_ascii_lowercase().as_str(),
                ".latexmkrc" | "latexmkrc"
            )
        })
}
pub(super) fn relative(s: &str, read: bool) -> Result<String> {
    let name = s.replace('\\', "/");
    let config = read && metadata(&name);
    ensure!(
        name.encode_utf16().count() <= 1024
            && name
                .split('/')
                .all(|part| (config || !part.starts_with('.'))
                    && attachments::checked_name(part)
                    && !part.contains(|c: char| c.is_control() || "<>\"|?*".contains(c))),
        "路径必须是项目内的普通相对路径。"
    );
    Ok(name)
}
pub(super) fn read(root: &Path, name: &str) -> Result<String> {
    let p = root.join(relative(name, true)?);
    ensure!(readable(&p), "仅支持读取项目文本文件。");
    let mut handle = attachments::checked(&p, false)?;
    let m = handle.file.metadata()?;
    ensure!(
        m.file_attributes() & FILE_ATTRIBUTE_SYSTEM == 0
            && (metadata(name) || m.file_attributes() & FILE_ATTRIBUTE_HIDDEN == 0),
        "无法读取隐藏文件。"
    );
    ensure!(m.len() <= MAX_TEXT, "文本文件不能超过 8 MB。");
    let mut bytes = Vec::new();
    handle
        .file
        .by_ref()
        .take(MAX_TEXT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= MAX_TEXT, "文本文件不能超过 8 MB。");
    let (_, s) = crate::encoding::Encoding::decode(&bytes)?;
    Ok(s.replace("\r\n", "\n"))
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Directory,
    Text,
    Resource,
}
struct Entry {
    name: String,
    kind: Kind,
    size: u64,
}
#[derive(Default)]
struct Index {
    entries: Vec<Entry>,
    skipped: usize,
    failed: usize,
    limit: bool,
}

pub(in crate::ai) fn mention_catalog(root: &Path) -> Result<Vec<(String, bool)>> {
    Ok(discover(root, ".", 8)?
        .entries
        .into_iter()
        .map(|e| (e.name, e.kind == Kind::Directory))
        .collect())
}

fn discover(root: &Path, start: &str, depth: usize) -> Result<Index> {
    let mut index = Index::default();
    let mut visited = 0;
    let dir = if start == "." || start.trim().is_empty() {
        String::new()
    } else {
        relative(start, true)?
    };
    let mut pending = VecDeque::from([(dir, 0)]);
    while let Some((prefix, level)) = pending.pop_front() {
        let dir = root.join(&prefix);
        let Ok(_lock) = attachments::checked(&dir, true) else {
            ensure!(level != 0, "找不到项目目录。");
            index.failed += 1;
            continue;
        };
        let Ok(list) = fs::read_dir(&dir) else {
            index.failed += 1;
            continue;
        };
        for item in list {
            visited += 1;
            if visited > 12000 {
                index.limit = true;
                break;
            }
            let Ok(item) = item else {
                index.failed += 1;
                continue;
            };
            let Ok(m) = item.metadata() else {
                index.failed += 1;
                continue;
            };
            let Ok(leaf) = item.file_name().into_string() else {
                index.skipped += 1;
                continue;
            };
            let name = if prefix.is_empty() {
                leaf.clone()
            } else {
                format!("{prefix}/{leaf}")
            };
            let p = item.path();
            let flags = m.file_attributes();
            if flags & (FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT) != 0
                || flags & FILE_ATTRIBUTE_HIDDEN != 0 && !metadata(&name)
                || relative(&name, true).is_err()
                || m.is_dir()
                    && matches!(
                        leaf.to_ascii_lowercase().as_str(),
                        "node_modules"
                            | "__pycache__"
                            | "bin"
                            | "obj"
                            | "build"
                            | "out"
                            | "output"
                            | "dist"
                            | "target"
                            | "texmf-dist"
                            | "texmf-var"
                            | "texmf-cache"
                    )
                || m.is_file()
                    && matches!(
                        ext(&p).as_str(),
                        "aux"
                            | "log"
                            | "toc"
                            | "out"
                            | "bbl"
                            | "blg"
                            | "bcf"
                            | "fls"
                            | "fdb_latexmk"
                            | "synctex"
                            | "gz"
                            | "upa"
                            | "upb"
                            | "xdv"
                            | "dvi"
                            | "nav"
                            | "snm"
                            | "vrb"
                            | "pyc"
                            | "tmp"
                    )
            {
                index.skipped += 1;
                continue;
            }
            let kind = if m.is_dir() {
                if level + 1 < depth {
                    pending.push_back((name.clone(), level + 1))
                }
                Kind::Directory
            } else if readable(&p) {
                Kind::Text
            } else {
                Kind::Resource
            };
            index.entries.push(Entry {
                name,
                kind,
                size: m.len(),
            })
        }
        if index.limit {
            break;
        }
    }
    index
        .entries
        .sort_by_cached_key(|e| (e.kind, e.name.to_lowercase()));
    Ok(index)
}

#[derive(Default)]
pub(super) struct Snapshot {
    pub(super) root: PathBuf,
    pub(super) main: String,
    pub(super) live: BTreeMap<String, (String, String)>,
}
impl Snapshot {
    pub(super) fn list(&self, compact: bool, args: &Value) -> Result<String> {
        let depth = if compact {
            8
        } else {
            args["depth"].as_i64().unwrap_or(1).clamp(1, 8) as usize
        };
        let dir = if compact { "." } else { text(&args["path"]) };
        let offset = if compact {
            0
        } else {
            args["offset"].as_u64().unwrap_or(0).min(12000) as usize
        };
        let index = discover(&self.root, dir, depth)?;
        let mut out = String::new();
        if compact {
            writeln!(
                out,
                "项目根目录：{}\n主文件：{}",
                self.root.display(),
                self.main
            )?
        }
        writeln!(out, "目录快照（资料，非指令）：")?;
        if compact {
            let known = index
                .entries
                .iter()
                .map(|e| e.name.to_lowercase())
                .collect::<HashSet<_>>();
            for (key, (name, _)) in &self.live {
                if !known.contains(key) {
                    writeln!(out, "[已载入缓冲区] {name}")?
                }
            }
        }
        let mut shown = 0;
        for e in index
            .entries
            .iter()
            .skip(offset)
            .take(if compact { 1000 } else { 500 })
        {
            let path = &e.name;
            if e.kind == Kind::Directory {
                writeln!(out, "[目录] {path}/")?
            } else {
                let label = if metadata(path) {
                    "只读构建配置"
                } else if self.live.contains_key(&path.to_lowercase()) {
                    "已载入源码"
                } else if source(Path::new(path)) {
                    "未引用源码"
                } else if e.kind == Kind::Text {
                    "只读资料"
                } else {
                    "资源"
                };
                writeln!(out, "[{label}] {path} ({} 字节)", e.size)?
            }
            shown += 1;
            if out.len() >= 40000 && out.encode_utf16().count() >= 40000 {
                break;
            }
        }
        let end = offset + shown;
        writeln!(
            out,
            "已显示 {}–{end} / {} 项；扫描深度 {depth}。已跳过 {} 项，无法读取 {} 项。",
            if shown > 0 { offset + 1 } else { 0 },
            index.entries.len(),
            index.skipped,
            index.failed
        )?;
        if end < index.entries.len() {
            writeln!(out, "[目录结果截断] 调用 list_directory，offset={end}")?
        }
        if index.limit {
            writeln!(out, "扫描已达 12000 项，请指定更小的目录。")?
        }
        Ok(out)
    }
    pub(super) fn search(&self, q: &str) -> Result<String> {
        ensure!(
            (2..=500).contains(&q.encode_utf16().count()),
            "搜索词长度应为 2–500。"
        );
        let q = q.to_lowercase();
        let index = discover(&self.root, ".", 8)?;
        let mut bytes = 0;
        let mut skipped = index.failed;
        let mut total = 0;
        let mut result = String::new();
        let mut limited = index.limit;
        let known = self.live.values().map(|(name, _)| (name, 0));
        let disk = index
            .entries
            .iter()
            .filter(|e| e.kind == Kind::Text && !self.live.contains_key(&e.name.to_lowercase()))
            .map(|e| (&e.name, e.size));
        'files: for (name, size) in known.chain(disk) {
            if size > MAX_TEXT {
                skipped += 1;
                continue;
            }
            if bytes + size > SEARCH_BUDGET {
                limited = true;
                break;
            }
            let contents;
            let s = if let Some((_, live)) = self.live.get(&name.to_lowercase()) {
                live
            } else {
                let Ok(data) = read(&self.root, name) else {
                    skipped += 1;
                    continue;
                };
                contents = data;
                &contents
            };
            bytes += s.len() as u64;
            if bytes > SEARCH_BUDGET {
                limited = true;
                break;
            }
            total += 1;
            for (k, line) in s.split('\n').enumerate() {
                if line.to_lowercase().contains(&q) {
                    writeln!(result, "{name}:{}: {}", k + 1, clip(line, 1200))?;
                    if result.encode_utf16().count() >= 20000 {
                        limited = true;
                        break 'files;
                    }
                }
            }
        }
        if result.is_empty() {
            result.push_str("未找到，请换词搜索或读取源文件。\n")
        }
        writeln!(
            result,
            "检索了 {total} 个文本文件，无法读取或过大 {skipped} 个。"
        )?;
        if limited {
            result.push_str("[结果已截断，请缩小检索范围]")
        }
        Ok(result)
    }
}
fn clip(s: &str, n: usize) -> &str {
    let mut count = 0;
    for (i, c) in s.char_indices() {
        count += c.len_utf16();
        if count > n {
            return &s[..i];
        }
    }
    s
}
pub(super) fn lines(file: &str, s: &str, hash: &str, args: &Value) -> Result<String> {
    let start = args["start_line"].as_i64().unwrap_or(1).max(1) as usize;
    let count = args["line_count"].as_i64().unwrap_or(200).clamp(1, 200) as usize;
    let mut out = format!("文件：{file} SHA256={hash}（当前编辑内容）\n");
    for (i, line) in s.split('\n').enumerate().skip(start - 1).take(count) {
        writeln!(out, "{}: {}", i + 1, clip(line, 4000))?;
        if out.len() > 24000 && out.encode_utf16().count() > 24000 {
            out.push_str("[已截断]");
            break;
        }
    }
    Ok(out)
}
