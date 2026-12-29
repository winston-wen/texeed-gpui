//! Index static dependencies without executing TeX. Open buffers override disk
//! contents even when their source tabs are hidden. Keep include events in
//! source order so relative PDF bookmarks work across chapter boundaries.
use super::*;
use crate::input::Rope;
use regex::{Regex, RegexBuilder};
use std::sync::{Arc, LazyLock};

const SECTIONS: [&str; 7] = [
    "part",
    "chapter",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "subparagraph",
];
#[derive(Default, Debug)]
struct Level {
    value: i32,
    relative: bool,
    keep: bool,
}
fn level(s: &str) -> i32 {
    s.trim()
        .parse::<i32>()
        .map(|n| n.clamp(-32, 32))
        .unwrap_or_else(|_| {
            SECTIONS
                .iter()
                .position(|&n| n == s.trim())
                .map_or(0, |n| n as i32 - 1)
        })
}
fn option_pairs(text: &str) -> impl Iterator<Item = (&str, &str)> {
    let (mut braces, mut escape) = (0_i32, false);
    text.split(move |c| {
        if escape {
            escape = false;
            return false;
        }
        match c {
            '\\' => escape = true,
            '{' => braces += 1,
            '}' => braces -= 1,
            ',' if braces == 0 => return true,
            _ => {}
        }
        false
    })
    .map(|item| {
        let (k, v) = item.split_once('=').unwrap_or((item, "true"));
        (k.trim(), v.trim().trim_matches(['{', '}']))
    })
}
fn bookmark(cmd: &str, args: &[&str], mut rest: &str) -> (Level, String) {
    let mut level_info = Level::default();
    if cmd == "bookmark" {
        let options: HashMap<_, _> = args.iter().flat_map(|s| option_pairs(s)).collect();
        level_info.relative = !options.contains_key("level") || options.contains_key("rellevel");
        level_info.value = options
            .get("rellevel")
            .or_else(|| options.get("level"))
            .map_or(0, |s| level(s));
        level_info.keep = options.get("keeplevel") == Some(&"true");
        return (
            level_info,
            options.get("dest").copied().unwrap_or("").into(),
        );
    }
    if cmd == "pdfbookmark" {
        level_info.value = args.first().map_or(0, |s| level(s))
    } else {
        level_info.relative = true;
        level_info.value = i32::from(cmd != "currentpdfbookmark");
        level_info.keep = cmd == "belowpdfbookmark";
    }
    (
        level_info,
        group(&mut rest, '{', '}').unwrap_or("").trim().into(),
    )
}
fn readable(t: &str) -> String {
    static CONTROL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\(?:[a-zA-Z@]+\*?\s*|([%&_#$]))|[{}]").unwrap());
    CONTROL
        .replace_all(t, "$1")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
#[derive(Debug, Clone)]
pub struct Row {
    pub path: Arc<PathBuf>,
    pub line: u32,
    pub title: Arc<str>,
    pub rich: Option<Arc<[super::title::Span]>>,
    pub detail: Arc<str>,
    pub level: i32,
}
impl Row {
    fn heading(path: &Arc<PathBuf>, line: u32, source: &str, detail: &str) -> Self {
        let (plain, rich) = super::title::Title::parse(source);
        Self {
            rich,
            ..Self::new(path, line, &plain, detail)
        }
    }
    fn new(path: &Arc<PathBuf>, line: u32, title: &str, detail: &str) -> Self {
        Self {
            path: path.clone(),
            line,
            title: title.trim().into(),
            rich: None,
            detail: detail.into(),
            level: 0,
        }
    }
}
enum Event {
    Input(String),
    Mark(Row, Level),
}
#[derive(Default)]
struct Parsed {
    headings: Vec<Row>,
    labels: Vec<Row>,
    citations: Vec<Row>,
    todos: Vec<Row>,
    events: Vec<Event>,
    inputs: Vec<(String, Kind)>,
}
fn parse(file: &Arc<PathBuf>, relative: &str, text: &str) -> Parsed {
    static TODO: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(TODO|FIXME)\b\s*:?\s*(.*)").unwrap());
    let mut out = Parsed::default();
    let breaks: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    let line = |at| breaks.partition_point(|&b| b < at) as u32;
    let mut comments = vec![];
    let code = scan(
        text,
        |_| {},
        |at, comment| {
            if let Some(m) = TODO.captures(comment) {
                let label = m[2].trim();
                comments.push(Row::new(
                    file,
                    line(at),
                    if label.is_empty() { &m[1] } else { label },
                    &m[1].to_uppercase(),
                ))
            }
        },
    );
    out.inputs = references(&code).files;
    let mut heading = String::new();
    let mut tail = code.as_str();
    while let Some((_, rest)) = tail.split_once('\\') {
        let n = line(code.len() - rest.len() - 1);
        tail = rest;
        let cmd = name(&mut tail);
        let mut args = tail;
        let mut options = vec![];
        while let Some(v) = group(&mut args, '[', ']') {
            options.push(v)
        }
        let Some(arg) = group(&mut args, '{', '}') else {
            continue;
        };
        let value = arg.trim();
        match cmd {
            "bibitem" if !value.is_empty() => {
                out.citations.push(Row::new(file, n, value, "bibitem"))
            }
            "label" if !value.is_empty() => {
                let detail = if heading.is_empty() {
                    relative.to_string()
                } else {
                    format!("{heading} · {relative}")
                };
                out.labels.push(Row::new(file, n, value, &detail))
            }
            "todo" => out.todos.push(Row::new(file, n, &readable(value), "TODO")),
            "pdfbookmark" | "currentpdfbookmark" | "subpdfbookmark" | "belowpdfbookmark"
            | "bookmark" => {
                let (level, detail) = bookmark(cmd, &options, args);
                out.events
                    .push(Event::Mark(Row::heading(file, n, value, &detail), level))
            }
            "input" | "include" | "subfile" => out.events.push(Event::Input(value.into())),
            "import" | "subimport" | "inputfrom" | "subinputfrom" | "includefrom"
            | "subincludefrom" => {
                if let Some(sub) = group(&mut args, '{', '}') {
                    out.events.push(Event::Input(format!(
                        "{}/{sub}",
                        value.trim_end_matches('/')
                    )))
                }
            }
            _ => {
                if let Some(i) = SECTIONS.iter().position(|&k| k == cmd) {
                    let mut row = Row::heading(file, n, value, cmd);
                    heading = row.title.to_string();
                    row.level = i as i32;
                    out.headings.push(row)
                }
            }
        }
    }
    out.todos.extend(comments);
    if file
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("bib"))
    {
        bibliography(file, &code, line, &mut out.citations)
    }
    out
}

fn markdown_headings(file: &Arc<PathBuf>, source: &str) -> Parsed {
    use markdown::{ParseOptions, mdast::Node};
    let mut parsed = Parsed::default();
    let mut options = ParseOptions::gfm();
    options.constructs.math_flow = true;
    options.constructs.math_text = true;
    if let Ok(Node::Root(tree)) = markdown::to_mdast(source, &options) {
        for node in tree.children {
            if let Node::Heading(h) = &node
                && let Some(at) = &h.position
            {
                let mut row = Row::new(
                    file,
                    (at.start.line - 1) as u32,
                    &crate::markdown::heading_text(&node),
                    "",
                );
                row.level = h.depth.into();
                parsed.headings.push(row)
            }
        }
    }
    parsed
}
struct File {
    path: Arc<PathBuf>,
    text: String,
    relative: String,
    parsed: Parsed,
}

#[derive(Default)]
pub struct Catalog {
    files: Vec<Arc<File>>,
    marks: Vec<Row>,
}
type Buffers = Vec<(PathBuf, Rope)>;
fn path_key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}
impl Catalog {
    pub fn update(&self, root: &Path, buffers: Buffers) -> Self {
        let mut queue: VecDeque<_> = buffers.iter().map(|(p, _)| p.clone()).collect();
        let mut open: HashMap<_, _> = buffers
            .into_iter()
            .map(|(p, text)| (path_key(&p), text))
            .collect();
        let mut seen = HashSet::new();
        let mut bytes = 0;
        let mut files = vec![];
        let old: HashMap<_, _> = self.files.iter().map(|f| (f.path.as_ref(), f)).collect();
        while let Some(path) = queue.pop_front() {
            let key = path_key(&path);
            if !seen.insert(key.clone()) {
                continue;
            }
            let text = if let Some(buffer) = open.remove(&key) {
                buffer.to_string()
            } else {
                if seen.len() > 512 || !storage::editable(&path) || !safe(root, &path) {
                    continue;
                }
                let Ok(info) = path.metadata() else { continue };
                if info.len() > 8 * 1024 * 1024 || bytes + info.len() > 32 * 1024 * 1024 {
                    continue;
                }
                let Ok(data) = fs::read(&path) else { continue };
                bytes += data.len() as u64;
                let Ok((_, source)) = Encoding::decode(&data) else {
                    continue;
                };
                source
            };
            let file = if let Some(prev) = old.get(&path).filter(|f| f.text == text) {
                Arc::clone(prev)
            } else {
                let relative = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                let path = Arc::new(path);
                let parsed = if storage::markdown(&path) {
                    markdown_headings(&path, &text)
                } else {
                    parse(&path, &relative, &text)
                };
                Arc::new(File {
                    path,
                    text,
                    relative,
                    parsed,
                })
            };
            for (name, kind) in &file.parsed.inputs {
                if *kind != Kind::Graphic
                    && let Some(dep) =
                        resolve(root, file.path.parent().unwrap_or(root), name, *kind, &[])
                    && !seen.contains(&path_key(&dep))
                {
                    queue.push_back(dep)
                }
            }
            files.push(file)
        }
        let marks = bookmarks(root, &files);
        Self { files, marks }
    }
    pub fn references(&self, path: &Path, live: &str, cite: bool) -> Vec<Row> {
        let mut rows = vec![];
        let mut current = false;
        let extend = |rows: &mut Vec<Row>, data: &Parsed| {
            rows.extend_from_slice(if cite { &data.citations } else { &data.labels })
        };
        for f in &self.files {
            if storage::same(path, &f.path) {
                current = true;
                if f.text != live {
                    extend(&mut rows, &parse(&f.path, &f.relative, live));
                    continue;
                }
            }
            extend(&mut rows, &f.parsed)
        }
        if !current {
            extend(
                &mut rows,
                &parse(&Arc::new(path.to_owned()), &path.to_string_lossy(), live),
            )
        }
        rows
    }
    pub fn rows(&self, side: usize, active: &Path, query: &str) -> Vec<Row> {
        let mut results = vec![];
        let md = storage::markdown(active);
        if side == 3 {
            return self.marks.clone();
        }
        if side == 2 && query.trim().is_empty() {
            return results;
        }
        let re = if matches!(side, 2 | 4) && !query.is_empty() {
            let Ok(re) = RegexBuilder::new(&regex::escape(query))
                .case_insensitive(true)
                .build()
            else {
                return results;
            };
            Some(re)
        } else {
            None
        };
        for f in &self.files {
            match side {
                0 if if md {
                    storage::same(&f.path, active)
                } else {
                    !storage::markdown(&f.path)
                } =>
                {
                    results.extend_from_slice(&f.parsed.headings)
                }
                2 => {
                    if let Some(filter) = &re {
                        for (n, line) in f.text.lines().enumerate() {
                            if filter.is_match(line) {
                                results.push(Row::new(&f.path, n as u32, line, &f.relative))
                            }
                        }
                    }
                }
                4 => results.extend(
                    f.parsed
                        .labels
                        .iter()
                        .filter(|row| {
                            re.as_ref()
                                .is_none_or(|r| r.is_match(&row.title) || r.is_match(&row.detail))
                        })
                        .cloned(),
                ),
                5 => results.extend_from_slice(&f.parsed.todos),
                _ => {}
            }
        }
        results
    }
}

// Traverse only resolved files that were loaded by the catalog. Use a stack
// instead of recursive calls, even for cyclic or deeply nested projects.
fn bookmarks(root: &Path, files: &[Arc<File>]) -> Vec<Row> {
    let ids: HashMap<_, _> = files
        .iter()
        .enumerate()
        .map(|(i, f)| (path_key(&f.path), i))
        .collect();
    let mut visited = HashSet::new();
    let mut results = vec![];
    let mut current = 0;
    for first in 0..files.len() {
        let mut stack = vec![(first, 0)];
        while let Some((id, pos)) = stack.pop() {
            if pos == 0 && !visited.insert(id) {
                continue;
            }
            let file = &files[id];
            let Some(event) = file.parsed.events.get(pos) else {
                continue;
            };
            stack.push((id, pos + 1));
            match event {
                Event::Mark(row, level) => {
                    let mut item = row.clone();
                    item.level =
                        (level.value + if level.relative { current } else { 0 }).clamp(-32, 32);
                    if !level.keep {
                        current = item.level
                    }
                    results.push(item)
                }
                Event::Input(raw) => {
                    let name = raw.trim().trim_matches('"');
                    if !literal(name) {
                        continue;
                    }
                    let dep = [file.path.parent().unwrap_or(root), root]
                        .iter()
                        .find_map(|d| {
                            ["", ".tex"].iter().find_map(|suffix| {
                                let path =
                                    std::path::absolute(d.join(format!("{name}{suffix}"))).ok()?;
                                ids.get(&path_key(&path)).copied()
                            })
                        });
                    if let Some(dep) = dep {
                        stack.push((dep, 0))
                    }
                }
            }
        }
    }
    results
}

// Advance over a whole entry before looking for the next '@'. Addresses and
// brace-protected text inside a field are not additional bibliography keys.
fn bibliography(file: &Arc<PathBuf>, code: &str, line: impl Fn(usize) -> u32, out: &mut Vec<Row>) {
    static ENTRY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"@([a-zA-Z]+)\s*([\{\(])").unwrap());
    static TITLE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?i)\btitle\s*=\s*[\{"]([^}"\r\n]+)"#).unwrap());
    let mut pos = 0;
    while let Some(c) = ENTRY.captures_at(code, pos) {
        let name = &c[1];
        let start = c.get(0).unwrap();
        let outer = i32::from(&c[2] == "{");
        let mut depth = outer;
        let (mut escape, mut quote) = (false, false);
        let mut end = code.len();
        for (n, ch) in code[start.end()..].char_indices() {
            if escape {
                escape = false;
                continue;
            }
            match ch {
                '\\' => escape = true,
                '"' => {
                    if depth == outer {
                        quote = !quote
                    }
                }
                '{' => depth += 1,
                '}' => depth -= 1,
                ')' if outer == 0 && !quote && depth == 0 => depth = -1,
                _ => {}
            }
            if depth < outer {
                end = start.end() + n;
                break;
            }
        }
        pos = (end + 1).min(code.len());
        if matches!(
            name.to_ascii_lowercase().as_str(),
            "string" | "comment" | "preamble"
        ) {
            continue;
        }
        let Some((key, fields)) = code[start.end()..end].split_once(',') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || key.contains(char::is_whitespace) || key.contains(['{', '}', '=']) {
            continue;
        }
        let detail = TITLE
            .captures(fields)
            .map_or_else(|| name.into(), |m| readable(&m[1]));
        out.push(Row::new(file, line(start.start()), key, &detail))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dependencies_drafts_and_bookmark_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let main = root.join("main.tex");
        let chapter = root.join("chapter.tex");
        let bib = root.join("refs.bib");
        let source = r"\section[短名]{主体 \textbf{甲}}
\label{one}
\pdfbookmark[chapter]{A}{doc}
\input{chapter}
\belowpdfbookmark{C}{c}
\bookmark[dest={section,2},rellevel=1]{D}
\input{chapter}
\currentpdfbookmark{E}{e}
\bibliography{refs}
\verb|\label{not-real}| \% % fixme: 第一
\begin{minted}{tex}
% TODO: 忽略
\end{minted}";
        fs::write(&main, source).unwrap();
        fs::write(
            &chapter,
            r"\subpdfbookmark{B}{child}\input{main}\label{two}\todo{检查}",
        )
        .unwrap();
        fs::write(bib, "@article{One,title={Hello}}").unwrap();
        let data = Catalog::default().update(root, vec![(main.clone(), Rope::from(source))]);
        assert_eq!(data.files.len(), 3);
        assert_eq!(
            data.marks
                .iter()
                .map(|r| (&*r.title, r.level))
                .collect::<Vec<_>>(),
            [("A", 0), ("B", 1), ("C", 2), ("D", 2), ("E", 2)]
        );
        assert_eq!(&*data.marks[3].detail, "section,2");
        assert_eq!(data.rows(4, &main, "").len(), 2);
        assert_eq!(data.rows(4, &main, "主体 甲")[0].line, 1);
        assert_eq!(data.rows(5, &main, "").len(), 2);
        assert_eq!(data.rows(2, &main, "oNe").len(), 2);
        let updated = data.update(
            root,
            vec![
                (main.clone(), Rope::from(source)),
                (chapter.clone(), Rope::from("draft\nDRAFT")),
            ],
        );
        assert_eq!(updated.rows(2, &main, "Draft").len(), 2);
        assert!(updated.rows(4, &main, "two").is_empty());
        assert!(Arc::ptr_eq(&updated.files[0], &data.files[0]));
    }
    #[test]
    fn markdown_outline_tracks_active_document() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let md = root.join("notes.md");
        let tex = root.join("main.tex");
        let data = Catalog::default().update(
            root,
            vec![
                (tex.clone(), Rope::from(r"\section{LaTeX}")),
                (
                    md.clone(),
                    Rope::from("# 一级\n~~~md\n## 忽略\n~~~\n\n二级\n----\n\n$$\n# 忽略\n$$"),
                ),
            ],
        );
        assert_eq!(
            data.rows(0, &md, "")
                .iter()
                .map(|r| (&*r.title, r.line, r.level))
                .collect::<Vec<_>>(),
            [("一级", 0, 1), ("二级", 5, 2)]
        );
        assert_eq!(&*data.rows(0, &tex, "")[0].title, "LaTeX");
        assert!(data.rows(2, &tex, " ").is_empty())
    }
}
