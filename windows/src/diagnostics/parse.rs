//! Parse untrusted compiler output on the build worker. Diagnostics can only
//! link to local files inside the project, even if a log names an absolute path.
use crate::{latex, safe_path};
use regex::Regex;
use std::{
    collections::HashSet,
    path::{Component, Path, PathBuf},
    sync::LazyLock,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub path: PathBuf,
    pub line: u32,
    pub message: String,
    pub warning: bool,
}
fn within(root: &Path, entry: &Path, name: &str) -> Option<PathBuf> {
    let name = Path::new(name);
    let mut path = if name.is_absolute() {
        root.to_owned()
    } else {
        entry.parent()?.to_owned()
    };
    let relative = if name.is_absolute() {
        name.strip_prefix(root).ok()?
    } else {
        name
    };
    for part in relative.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(s) if s.to_str().is_some_and(safe_path::checked_name) => path.push(s),
            Component::ParentDir if path != root => {
                path.pop();
            }
            _ => return None,
        }
    }
    if !path.starts_with(root) {
        return None;
    }
    if path.extension().is_none() && !latex::safe(root, &path) {
        path.set_extension("tex");
    }
    (latex::safe(root, &path) && path.is_file()).then_some(path)
}
fn wrapped(
    lines: &[&str],
    index: usize,
    root: &Path,
    entry: &Path,
    name: &str,
) -> Option<(PathBuf, usize)> {
    let mut path = name.to_owned();
    for before in lines[..index].iter().rev() {
        let previous = before.trim();
        if previous.is_empty() || previous.len() + path.len() > 4096 {
            break;
        }
        path.insert_str(0, previous);
        if let Some(file) = within(root, entry, &path) {
            return Some((file, before.encode_utf16().count()));
        }
    }
    None
}
fn continuation(lines: &[&str], line: u32, width: usize) -> String {
    let mark = format!("l.{line}");
    let mut tail = String::new();
    for pair in lines.windows(2).take(7) {
        if pair[1]
            .strip_prefix(&mark)
            .is_some_and(|s| s.is_empty() || s.starts_with(' '))
        {
            return tail;
        }
        if pair[0].encode_utf16().count() != width
            || pair[1].trim().is_empty()
            || pair[1].starts_with('!')
        {
            break;
        }
        if tail.is_empty() {
            tail.push_str(&pair[0][pair[0].trim_end().len()..]);
        }
        tail.push_str(pair[1]);
    }
    String::new()
}
fn number(source: &str) -> u32 {
    source.parse::<i32>().unwrap_or(1).max(1) as u32
}
fn parse_at(lines: &[&str], i: usize, root: &Path, entry: &Path) -> Option<Problem> {
    static MISSING: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^No file (.+\.tex)\.$").unwrap());
    static LOCATED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:error:\s*(.+?)|(.+?\.(?:tex|sty|cls|bib))):([0-9]+):\s*(.+)$").unwrap()
    });
    static CONTEXT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^l\.([0-9]+)").unwrap());
    static WARNING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?:LaTeX|Package\s+\S+|Class\s+\S+|pdfTeX)\s+Warning:|(?:Over|Under)full \\[hv]box|warning:)").unwrap()
    });
    static HAS_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"lines?\s+\d+").unwrap());
    static AT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:input line|at lines?|on line)\s+([0-9]+)").unwrap());
    let s = lines[i].trim();
    let mut path = None;
    let mut line = 1;
    let mut warning = false;
    let message = if let Some(m) = MISSING.captures(s) {
        format!("缺少正文输入文件：{}。请检查相对入口的引用路径。", &m[1])
    } else if let Some(m) = LOCATED.captures(s) {
        let name = m
            .get(1)
            .or_else(|| m.get(2))?
            .as_str()
            .trim_matches(['"', ' ', '(']);
        path = within(root, entry, name);
        line = number(&m[3]);
        let mut text = m[4].to_string();
        if path.is_none()
            && let Some((file, width)) = wrapped(lines, i, root, entry, name)
        {
            path = Some(file);
            text.push_str(&continuation(&lines[i..], line, width));
        }
        warning = text.to_ascii_lowercase().contains("warning");
        text
    } else if s.starts_with('!') {
        line = lines[i + 1..]
            .iter()
            .take(7)
            .find_map(|l| CONTEXT.captures(l).map(|m| number(&m[1])))
            .unwrap_or(1);
        s.trim_start_matches(['!', ' ']).into()
    } else if WARNING.is_match(s) {
        warning = true;
        let mut text = s.to_owned();
        for following in lines[i + 1..].iter().take(2) {
            if HAS_LINE.is_match(&text)
                || following.trim().is_empty()
                || following.starts_with(['!', '('])
                || following.contains("Warning:")
            {
                break;
            }
            text.push(' ');
            text.push_str(following.trim());
        }
        if let Some(m) = AT.captures(&text) {
            line = number(&m[1]);
        }
        text
    } else {
        return None;
    };
    Some(Problem {
        message,
        path: path.unwrap_or_else(|| entry.to_owned()),
        line,
        warning,
    })
}
pub fn problems(root: &Path, entry: &Path, log: &str, failed: bool) -> Vec<Problem> {
    let lines = log.lines().collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let mut result = (0..lines.len())
        .filter_map(|i| parse_at(&lines, i, root, entry))
        .filter(|p| {
            seen.insert((
                p.path.to_string_lossy().to_uppercase(),
                p.line,
                p.message.clone(),
                p.warning,
            ))
        })
        .take(200)
        .collect::<Vec<_>>();
    if failed && result.iter().all(|p| p.warning) {
        result.push(Problem {
            path: entry.to_owned(),
            line: 1,
            message: lines
                .iter()
                .rev()
                .map(|l| l.trim())
                .find(|s| !s.is_empty())
                .unwrap_or("编译失败。")
                .into(),
            warning: false,
        });
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn diagnostics_resolve_wrap_repeat_and_limit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let main = root.join("main.tex");
        let child = root.join("chapters/chapter.tex");
        std::fs::create_dir(child.parent().unwrap()).unwrap();
        std::fs::write(&child, "Body").unwrap();
        let log = "error: chapters/chapter:4: Broken\r\n./chapters/chapter.tex:4: Broken\n! Undefined\nxxx\nl.33 nn\nLaTeX Warning: Something\non input line 41.\nOverfull \\hbox at lines 3--5\nNo file part.tex.\n../else.tex:2: Never leave\nchapters/cha\npter.tex:5:X\nYZ\nl.5 aa";
        let items = problems(root, &main, log, true);
        assert_eq!(items.len(), 7, "{items:?}");
        assert_eq!(items[0].path, child);
        assert_eq!(items[1].line, 33);
        assert!(items[2].warning && items[2].line == 41 && items[3].line == 3);
        assert!(items[4].message.contains("part.tex"));
        assert_eq!(items[5].path, main);
        assert_eq!(items[6].path, child);
        assert_eq!(items[6].message, "XYZ");
        let output = (0..300).map(|i| format!("! {i}\n")).collect::<String>();
        assert_eq!(problems(root, &main, &output, true).len(), 200);
        assert_eq!(
            problems(root, &main, "only a failure", true)[0].message,
            "only a failure"
        );
    }
}
