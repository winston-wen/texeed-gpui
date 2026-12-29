//! Resolve destinations against the active buffer, including unsaved edits.
//! Hover only inspects the line under the pointer. Scan for a definition
//! after the pointer settles, never on every frame of a scroll.
use super::*;
use ::markdown::{ParseOptions, mdast::Node};
use regex::Regex;
use std::{path::Component, sync::LazyLock};
static FOOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\^([^\]]+)\]").unwrap());
static CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x60+[^\x60]*\x60+").unwrap());
pub(super) fn parse(text: &str) -> Option<Node> {
    let mut opts = ParseOptions::gfm();
    opts.constructs.math_flow = true;
    opts.constructs.math_text = true;
    ::markdown::to_mdast(text, &opts).ok()
}
// Strip paired underline tags from headings. Inline code and escaped
// angle brackets are text nodes and must retain the literal spelling.
pub(crate) fn heading_text(n: &Node) -> String {
    let mut text = String::new();
    let mut open = None;
    fn append(node: &Node, text: &mut String, open: &mut Option<usize>) {
        if let Some(kids) = node.children() {
            for k in kids {
                append(k, text, open)
            }
        } else if let Node::Html(tag) = node
            && tag.value == "<u>"
        {
            *open = Some(text.len());
            text.push_str("<u>");
        } else if let Node::Html(tag) = node
            && tag.value == "</u>"
            && let Some(at) = open.take()
        {
            text.replace_range(at..at + 3, "");
        } else {
            text.push_str(&node.to_string())
        }
    }
    append(n, &mut text, &mut open);
    text
}
fn heading(n: &Node, key: &str) -> Option<u32> {
    if let Node::Heading(h) = n {
        let title = heading_text(n)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if title.starts_with(key) || title.replace(' ', "-").starts_with(key) {
            return Some(h.position.as_ref()?.start.line as u32 - 1);
        }
    }
    n.children()?.iter().find_map(|n| heading(n, key))
}
fn anchor(text: &str, key: &str) -> Option<u32> {
    if key.is_empty() {
        return Some(0);
    }
    if let Some(tree) = parse(text)
        && let Some(line) = heading(&tree, &key.to_lowercase())
    {
        return Some(line);
    }
    let doc = Document::parse(text);
    doc.formulas
        .iter()
        .find(|f| {
            f.value.display
                && formula::META
                    .captures_iter(&text[f.body.clone()])
                    .any(|m| &m[2] == key)
        })
        .map(|f| doc.line_at(f.range.start) as u32)
}
fn dest(n: &Node, at: usize) -> Option<&str> {
    let p = n.position()?;
    if at < p.start.offset || at > p.end.offset {
        return None;
    }
    if let Node::Link(l) = n {
        let children = l.children.as_slice();
        if at <= children.last()?.position()?.end.offset || at == p.end.offset {
            return Some(&l.url);
        }
    }
    n.children()?.iter().find_map(|c| dest(c, at))
}
#[derive(Debug, PartialEq)]
enum Target {
    External(String),
    Document(PathBuf, Option<String>),
}
fn unescape(s: &str) -> Option<String> {
    percent_encoding::percent_decode_str(s)
        .decode_utf8()
        .ok()
        .map(|s| s.into_owned())
}
fn target(project: &Path, current: &Path, s: &str) -> Result<Option<Target>, &'static str> {
    if s.trim().is_empty() {
        return Ok(None);
    }
    if let Ok(url) = url::Url::parse(s) {
        return Ok(matches!(url.scheme(), "https" | "http" | "mailto")
            .then(|| Target::External(url.into())));
    }
    let (relative, fragment) = s
        .split_once('#')
        .map_or((s, None), |(l, r)| (l, unescape(r)));
    let Some(relative) = unescape(relative) else {
        return Ok(None);
    };
    if relative.is_empty() {
        return Ok(Some(Target::Document(current.to_owned(), fragment)));
    }
    let path = Path::new(&relative);
    if path.has_root() || relative.contains(':') || !storage::markdown(path) {
        return Ok(None);
    }
    let Some(parent) = current.parent() else {
        return Ok(None);
    };
    let mut out = parent.to_owned();
    for component in path.components() {
        match component {
            Component::Normal(name) => out.push(name),
            Component::CurDir => {}
            Component::ParentDir if out != project && out.starts_with(project) => {
                out.pop();
            }
            _ => return Err("链接指向项目外的文件"),
        }
    }
    if !out.starts_with(project) {
        return Err("链接指向项目外的文件");
    }
    Ok(Some(Target::Document(out, fragment)))
}
impl Document {
    fn note_at(&self, text: &str, at: usize) -> Option<Range<usize>> {
        let line = self.line_at(at);
        if !matches!(self.block(line), Some(Block::Line(_))) {
            return None;
        }
        let row = &self.lines[line];
        let s = &text[row.clone()];
        if !s.contains("[^") {
            return None;
        }
        let hit = FOOT
            .find_iter(s)
            .find(|m| row.start + m.start() <= at && at <= row.start + m.end())?;
        let offset = row.start + hit.start();
        if s[..hit.start()].ends_with('\\')
            || s[hit.end()..].starts_with(':')
            || CODE.find_iter(s).any(|m| m.range().contains(&hit.start()))
            || self.formulas.iter().any(|f| f.range.contains(&offset))
            || self.pictures.iter().any(|p| p.range.contains(&offset))
        {
            return None;
        }
        Some(offset..row.start + hit.end())
    }
    fn definition(&self, text: &str, range: Range<usize>) -> Option<String> {
        let key = format!("{}:", text[range].to_lowercase());
        for (i, row) in self.lines.iter().enumerate() {
            let s = text[row.clone()].trim_start_matches(' ');
            if !s.starts_with("[^")
                || !matches!(self.block(i), Some(Block::Line(_)))
                || !s.to_lowercase().starts_with(&key)
            {
                continue;
            }
            let mut body = s.split_once("]:")?.1.trim().to_owned();
            for next in &self.lines[i + 1..] {
                let t = &text[next.clone()];
                if t.is_empty() {
                    continue;
                }
                if !t.starts_with("    ") && !t.starts_with('\t') {
                    break;
                }
                body.push('\n');
                body.push_str(t.trim_start());
            }
            return (!body.is_empty()).then_some(body);
        }
        None
    }
}
pub(super) struct Note {
    at: Range<usize>,
    point: Point<Pixels>,
    body: Option<SharedString>,
    _task: Option<Task<()>>,
}
impl Note {
    pub(super) fn popup(&self, p: Palette, state: &ListState) -> Option<AnyElement> {
        let body = self.body.clone()?;
        let width = (state.viewport_bounds().size.width - px(32.)).clamp(px(180.), px(520.));
        Some(
            deferred(
                anchored()
                    .position(self.point + point(px(0.), px(20.)))
                    .snap_to_window_with_margin(px(12.))
                    .child(
                        div()
                            .border_1()
                            .border_color(p.line)
                            .rounded_md()
                            .bg(p.raised)
                            .shadow_md()
                            .text_size(px(18.))
                            .line_height(px(27.))
                            .text_color(p.ink)
                            .px(px(12.))
                            .py(px(8.))
                            .max_w(width)
                            .child(body),
                    ),
            )
            .into_any_element(),
        )
    }
}
impl Page {
    fn pointer_offset(&self, p: Point<Pixels>) -> Option<usize> {
        self.geometry.runs.borrow().iter().find_map(|l| {
            if !l.layout.bounds().contains(&p) {
                return None;
            }
            l.layout.index_for_position(p).ok()?;
            Some(l.offset(p))
        })
    }
}
impl Workspace {
    pub(super) fn hide_note(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(page) = self.tabs.get_mut(i).and_then(|t| t.markdown.as_mut())
            && page.note.take().is_some()
        {
            cx.notify()
        }
    }
    pub(super) fn hover_note(
        &mut self,
        i: usize,
        point: Point<Pixels>,
        immediate: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(page) = self.tabs[i].markdown.as_mut() else {
            return false;
        };
        let Some(at) = page
            .pointer_offset(point)
            .and_then(|at| page.doc.note_at(&page.text, at))
        else {
            self.hide_note(i, cx);
            return false;
        };
        if !immediate && page.note.as_ref().is_some_and(|n| n.at == at) {
            return true;
        }
        let mut note = Note {
            at: at.clone(),
            point,
            body: None,
            _task: None,
        };
        if immediate {
            note.body = page.doc.definition(&page.text, at).map(Into::into);
            if note.body.is_none() {
                return false;
            }
        } else {
            let epoch = page.epoch.clone();
            note._task = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(410))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if let Some(page) = this.tabs.get_mut(i).and_then(|t| t.markdown.as_mut())
                        && Arc::ptr_eq(&epoch, &page.epoch)
                        && let Some(n) = &mut page.note
                        && n.at == at
                    {
                        n.body = page.doc.definition(&page.text, at).map(Into::into);
                        cx.notify()
                    }
                });
            }));
        }
        page.note = Some(note);
        cx.notify();
        true
    }
    pub(super) fn open_markdown_link(
        &mut self,
        i: usize,
        p: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.hover_note(i, p, true, cx) {
            return true;
        }
        let tab = &self.tabs[i];
        let Some(page) = &tab.markdown else {
            return false;
        };
        let Some(at) = page.pointer_offset(p) else {
            return false;
        };
        let line = page.doc.line_at(at);
        if !matches!(page.doc.block(line), Some(Block::Line(_))) {
            return false;
        }
        let row = &page.doc.lines[line];
        let source = &page.text[row.clone()];
        if CODE
            .find_iter(source)
            .any(|m| m.range().contains(&(at - row.start)))
        {
            return false;
        }
        let raw = if let Some(cap) = formula::REF.captures_iter(source).find(|c| {
            let m = c.get(0).unwrap();
            row.start + m.start() <= at && at <= row.start + m.end()
        }) {
            format!("#{}", &cap[2])
        } else {
            let Some(tree) = parse(&page.text) else {
                return false;
            };
            let Some(raw) = dest(&tree, at) else {
                return false;
            };
            raw.to_owned()
        };
        match target(&self.project.root, &tab.doc.path, &raw) {
            Err(msg) => self.message = msg.to_string(),
            Ok(None) => return false,
            Ok(Some(Target::External(url))) => cx.open_url(&url),
            Ok(Some(Target::Document(path, fragment))) => {
                if storage::same(&path, &tab.doc.path) {
                    self.activate(Key::Source(i), w, cx)
                } else if let Err(e) = self.open_source(&path, w, cx) {
                    self.message = format!("无法打开 Markdown 链接：{e:#}");
                    return true;
                }
                if let Some(key) = fragment {
                    let text = self.tabs[self.active].editor.read(cx).value();
                    if let Some(line) = anchor(&text, &key) {
                        if let Some(page) = self.tabs[self.active]
                            .markdown
                            .as_mut()
                            .filter(|p| p.instant)
                        {
                            page.focused = true;
                            page.drag = None;
                            page.cell = None;
                        }
                        self.run(Cmd::Jump(line), w, cx);
                        self.markdown_caret(self.active, w, cx)
                    } else {
                        self.message = format!("未找到标题或公式：{key}")
                    }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn heading_before_equation_first_prefix_and_setext() {
        let text = "$$v=2\\label{xy}\\tag{17}$$\n\n\x60\x60\x60\n# Xy code\n\x60\x60\x60\n\n## XY   **first** title\n\n# xy second\n\n章节名称\n====\n";
        let heading = "# <u>示例**标题**</u> 和 \x60<u>代码</u>\x60";
        assert_eq!(
            heading_text(&parse(heading).unwrap()),
            "示例标题 和 <u>代码</u>"
        );
        assert_eq!(anchor(heading, "示例标题"), Some(0));
        assert_eq!(anchor(text, "xy"), Some(6));
        assert_eq!(anchor(text, "XY-fir"), Some(6));
        assert_eq!(anchor(text, "章节"), Some(10));
        assert_eq!(anchor(text, "17"), Some(0));
        assert_eq!(anchor(text, "missing"), None)
    }
    #[::core::prelude::v1::test]
    fn project_paths_and_uri_schemes() {
        let root = Path::new(r"C:\work");
        let source = root.join(r"sub\a.md");
        assert_eq!(
            target(root, &source, "../题%20目.markdown#第%20三").unwrap(),
            Some(Target::Document(
                root.join("题 目.markdown"),
                Some("第 三".into())
            ))
        );
        assert!(target(root, &source, "%2E%2E/../private.md").is_err());
        for s in [
            "file:///C:/read.md",
            "C:/read.md",
            "//example.com/file.md",
            "script:alert",
            "assets/a.tex",
            "%2Fremote.md",
        ] {
            assert_eq!(target(root, &source, s), Ok(None))
        }
        assert!(matches!(
            target(root, &source, "https://example.org/#ok"),
            Ok(Some(Target::External(_)))
        ));
        let doc = parse("中文[下一处](#词)和\x60[下一处](#词)\x60").unwrap();
        assert_eq!(dest(&doc, 7), Some("#词"));
        assert_eq!(dest(&doc, 32), None)
    }
    #[::core::prelude::v1::test]
    fn notes_ignore_examples_and_collect_continuations() {
        let source = "x[^a] \\[^a] \x60[^a]\x60 $x[^a]$\n\n\x60\x60\x60\n[^a]: code\n\x60\x60\x60\n\n[^A]: 一行\n\n    二行\n\t三行\n\n结束";
        let doc = Document::parse(source);
        let refs = source
            .match_indices("[^a]")
            .map(|(a, _)| doc.note_at(source, a + 2))
            .collect::<Vec<_>>();
        assert_eq!(refs, [Some(1..5), None, None, None, None]);
        assert_eq!(
            doc.definition(source, 1..5).as_deref(),
            Some("一行\n二行\n三行")
        )
    }
}
