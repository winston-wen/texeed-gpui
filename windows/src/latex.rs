//! Scan literal file references without expanding macros or executing TeX.
use crate::{encoding::Encoding, storage};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Component, Path, PathBuf},
};

pub mod catalog;
pub mod format;
pub mod title;

const LITERAL: &[&str] = &[
    "verbatim",
    "verbatim*",
    "Verbatim",
    "BVerbatim",
    "LVerbatim",
    "lstlisting",
    "minted",
    "comment",
    "filecontents",
    "filecontents*",
];
fn group<'a>(tail: &mut &'a str, open: char, close: char) -> Option<&'a str> {
    let inner = tail.trim_start().strip_prefix(open)?;
    let (mut depth, mut braces, mut escape) = (1, 0, false);
    for (i, c) in inner.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' {
            escape = true;
            continue;
        }
        if open == '[' {
            if c == '{' {
                braces += 1
            }
            if c == '}' && braces > 0 {
                braces -= 1
            }
            if braces > 0 {
                continue;
            }
        }
        if c == open {
            depth += 1
        }
        if c == close {
            depth -= 1
        }
        if depth == 0 {
            *tail = &inner[i + 1..];
            return Some(&inner[..i]);
        }
    }
    None
}

fn name<'a>(tail: &mut &'a str) -> &'a str {
    let len = tail
        .bytes()
        .take_while(|b| b.is_ascii_alphabetic() || *b == b'@')
        .count();
    let cmd = &tail[..len];
    *tail = &tail[len..];
    if len > 0 {
        *tail = tail.strip_prefix('*').unwrap_or(tail)
    } else if let Some(c) = tail.chars().next() {
        *tail = &tail[c.len_utf8()..]
    }
    cmd
}

/// Keep byte offsets and line breaks stable for diagnostics and navigation.
pub fn code(source: &str) -> String {
    mask(source, |_| {})
}

fn mask(source: &str, mut literal: impl FnMut(std::ops::Range<usize>)) -> String {
    scan(source, &mut literal, |_, _| {})
}
fn scan(
    source: &str,
    mut literal: impl FnMut(std::ops::Range<usize>),
    mut comment: impl FnMut(usize, &str),
) -> String {
    let mut bytes = source.as_bytes().to_vec();
    let mut tail = source;
    while let Some(i) = tail.find(['%', '\\']) {
        let start = source.len() - tail.len() + i;
        let mark = tail.as_bytes()[i];
        tail = &tail[i + 1..];
        if mark == b'%' {
            tail = &tail[tail.find('\n').unwrap_or(tail.len())..];
        } else {
            match name(&mut tail) {
                "verb" => {
                    let Some(c) = tail.chars().next().filter(|c| !c.is_whitespace()) else {
                        continue;
                    };
                    tail = &tail[c.len_utf8()..];
                    tail = &tail[tail.find([c, '\n', '\r']).unwrap_or(tail.len())..];
                    tail = tail.strip_prefix(c).unwrap_or(tail)
                }
                "begin" => {
                    let mut after = tail;
                    let Some(env) = group(&mut after, '{', '}').filter(|e| LITERAL.contains(e))
                    else {
                        continue;
                    };
                    tail = "";
                    while let Some((_, rest)) = after.split_once(r"\end") {
                        after = rest;
                        if group(&mut after, '{', '}') == Some(env) {
                            tail = after;
                            break;
                        }
                    }
                }
                _ => continue,
            }
        }
        if mark == b'%' {
            comment(start, &source[start + 1..source.len() - tail.len()]);
        } else {
            literal(start..source.len() - tail.len());
        }
        for b in &mut bytes[start..source.len() - tail.len()] {
            if !matches!(*b, b'\n' | b'\r') {
                *b = b' '
            }
        }
    }
    String::from_utf8(bytes).expect("masks end at character boundaries")
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Tex,
    Bib,
    Package,
    Class,
    Style,
    Graphic,
}
impl Kind {
    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Tex => &["", ".tex"],
            Self::Bib => &[".bib"],
            Self::Package => &[".sty"],
            Self::Class => &[".cls"],
            Self::Style => &[".bst"],
            Self::Graphic => &[
                ".pdf", ".png", ".jpg", ".jpeg", ".eps", ".svg", ".tif", ".tiff", ".bmp",
            ],
        }
    }
}
#[derive(Default)]
struct References<'a> {
    files: Vec<(String, Kind)>,
    graphics: Vec<&'a str>,
}
fn references(mut tail: &str) -> References<'_> {
    let mut refs = References::default();
    while let Some((_, rest)) = tail.split_once('\\') {
        tail = rest;
        let cmd = name(&mut tail);
        let kind = match cmd {
            "input" | "include" | "subfile" | "import" | "subimport" | "inputfrom"
            | "subinputfrom" | "includefrom" | "subincludefrom" => Kind::Tex,
            "bibliography" | "addbibresource" | "addglobalbib" | "addsectionbib" => Kind::Bib,
            "usepackage" | "RequirePackage" => Kind::Package,
            "documentclass" | "LoadClass" => Kind::Class,
            "bibliographystyle" => Kind::Style,
            "includegraphics" | "graphicspath" => Kind::Graphic,
            _ => continue,
        };
        let mut args = tail;
        while group(&mut args, '[', ']').is_some() {}
        let arg = match group(&mut args, '{', '}') {
            Some(s) => s,
            None if matches!(cmd, "input" | "include") => args
                .trim_start()
                .split(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '\\'))
                .next()
                .unwrap_or(""),
            None => continue,
        };
        match cmd {
            "graphicspath" => {
                let mut inner = arg;
                while let Some(dir) = group(&mut inner, '{', '}') {
                    refs.graphics.push(dir)
                }
            }
            "import" | "subimport" | "inputfrom" | "subinputfrom" | "includefrom"
            | "subincludefrom" => {
                if let Some(file) = group(&mut args, '{', '}') {
                    refs.files
                        .push((format!("{}/{file}", arg.trim_end_matches('/')), kind))
                }
            }
            "bibliography" | "usepackage" | "RequirePackage" => refs
                .files
                .extend(arg.split(',').map(|s| (s.to_owned(), kind))),
            _ => refs.files.push((arg.to_owned(), kind)),
        }
    }
    refs
}

pub fn safe(root: &Path, file: &Path) -> bool {
    let Ok(relative) = file.strip_prefix(root) else {
        return false;
    };
    let mut p = root.to_owned();
    for part in relative.components() {
        let Component::Normal(item) = part else {
            return false;
        };
        p.push(item);
        let Ok(meta) = p.symlink_metadata() else {
            return false;
        };
        if reparse(&meta) {
            return false;
        }
    }
    true
}
pub fn title(text: &str) -> Option<String> {
    let masked = code(text);
    let mut tail = masked.as_str();
    while let Some((_, rest)) = tail.split_once('\\') {
        tail = rest;
        if name(&mut tail) == "title" {
            while group(&mut tail, '[', ']').is_some() {}
            return group(&mut tail, '{', '}')
                .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|s| !s.is_empty());
        }
    }
    None
}

pub fn reparse(meta: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_attributes() & 0x400 != 0
}
fn literal(s: &str) -> bool {
    !s.is_empty() && !s.contains(['\\', '$', '#', '{', '}', '\0', ':'])
}
fn resolve(root: &Path, dir: &Path, name: &str, kind: Kind, graphics: &[&str]) -> Option<PathBuf> {
    let name = name.trim().trim_matches('"');
    if !literal(name) {
        return None;
    }
    let dirs = [dir, root].into_iter().map(Path::to_owned).chain(
        graphics
            .iter()
            .filter(|s| kind == Kind::Graphic && literal(s))
            .flat_map(|s| [dir.join(s), root.join(s)]),
    );
    for folder in dirs {
        let suffixes = if Path::new(name).extension().is_some() {
            &[""][..]
        } else {
            kind.extensions()
        };
        for ext in suffixes {
            let Ok(p) = std::path::absolute(folder.join(format!("{name}{ext}"))) else {
                continue;
            };
            if safe(root, &p) && p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[derive(Default)]
pub struct Inputs {
    pub snapshot: Option<std::sync::Arc<crate::typeset::InputSnapshot>>,
    pub unresolved_bibliography: bool,
    paths: HashMap<PathBuf, PathBuf>,
    pub sources: std::sync::Arc<HashMap<PathBuf, [u8; 32]>>,
}
impl Inputs {
    pub fn contains(&self, path: &Path) -> bool {
        self.paths
            .contains_key(Path::new(&path.to_string_lossy().to_lowercase()))
    }
    pub fn files(&self) -> impl Iterator<Item = &PathBuf> {
        self.paths.values()
    }
    pub fn record(&mut self, path: PathBuf) {
        let key = PathBuf::from(path.to_string_lossy().to_lowercase());
        self.paths.entry(key).or_insert(path);
    }
    pub fn scan(root: &Path, entry: &Path, source: &str) -> Self {
        let mut queue = VecDeque::from([(entry.to_owned(), Kind::Tex)]);
        let mut total = 0;
        use sha2::Digest;
        let mut versions = HashMap::new();
        let mut paths = HashMap::new();
        while let Some((file, kind)) = queue.pop_front() {
            if paths.len() >= 512 {
                break;
            }
            if paths
                .insert(
                    PathBuf::from(file.to_string_lossy().to_lowercase()),
                    file.clone(),
                )
                .is_some()
                || matches!(kind, Kind::Bib | Kind::Graphic)
            {
                continue;
            }
            let contents;
            let text = if storage::same(&file, entry) {
                source
            } else {
                let Ok(info) = file.metadata() else { continue };
                if info.len() > 8 * 1024 * 1024 || total + info.len() > 32 * 1024 * 1024 {
                    continue;
                }
                let Ok(bytes) = fs::read(&file) else { continue };
                let Ok((_, decoded)) = Encoding::decode(&bytes) else {
                    continue;
                };
                contents = decoded;
                &contents
            };
            total += text.len() as u64;
            let digest = if text.contains("\r\n") {
                sha2::Sha256::digest(text.replace("\r\n", "\n").as_bytes())
            } else {
                sha2::Sha256::digest(text.as_bytes())
            };
            versions.insert(file.clone(), digest.into());
            let masked = code(text);
            let refs = references(&masked);
            for (name, kind) in refs.files {
                if let Some(found) = resolve(
                    root,
                    file.parent().unwrap_or(root),
                    &name,
                    kind,
                    &refs.graphics,
                ) {
                    queue.push_back((found, kind))
                }
            }
        }
        Self {
            paths,
            sources: versions.into(),
            snapshot: None,
            unresolved_bibliography: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skip_comments_literals_and_escape_sequences() {
        let source = r"\% \input{real} % \include{ignored}
\verb*|\input{no}|
\begin{minted}{tex}
\input{ignore}
\end {minted}
\\input{ignore}
\input plain
\includegraphics[width={2[pt]}]{图}
\subimport{chap/}{sub}
\usepackage{x,y}";
        let masked = code(source);
        assert_eq!(masked.len(), source.len());
        let refs = references(&masked);
        assert_eq!(
            refs.files.into_iter().map(|(s, _)| s).collect::<Vec<_>>(),
            ["real", "plain", "图", "chap/sub", "x", "y"]
        )
    }
    #[test]
    fn load_transitive_dependencies_without_escaping_project() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("project");
        fs::create_dir_all(root.join("chap")).unwrap();
        fs::create_dir_all(root.join("images")).unwrap();
        for (s, text) in [
            ("main.tex", ""),
            ("chap/one.tex", r"\input{two} \include{main}"),
            ("chap/two.tex", r"\addbibresource{sample}"),
            ("sample.bib", ""),
            ("images/sample.pdf", ""),
            ("local.sty", ""),
            ("local.cls", ""),
            ("style.bst", ""),
            ("../outside.tex", ""),
        ] {
            fs::write(root.join(s), text).unwrap()
        }
        let inputs = Inputs::scan(
            &root,
            &root.join("main.tex"),
            r"\documentclass{local}
\input{chap/one}
\input{../outside}
\graphicspath{{images/}}
\includegraphics{sample}
\bibliographystyle{style}
\usepackage{local}",
        );
        assert_eq!(inputs.paths.len(), 8, "{:?}", inputs.paths);
        assert!(inputs.contains(&root.join("chap/TWO.tex")));
        assert!(inputs.contains(&root.join("images/sample.pdf")));
        assert!(!inputs.contains(&tmp.path().join("outside.tex")));
    }
}
