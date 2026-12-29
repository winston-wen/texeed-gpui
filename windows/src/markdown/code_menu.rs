//! Revalidate the editor and revision before applying delayed popup actions.
use super::*;
use gpui_component::menu::{PopupMenu, PopupMenuItem};

#[derive(Clone)]
pub(crate) struct CodeTarget {
    slot: usize,
    editor: EntityId,
    revision: u64,
    all: Range<usize>,
    body: Range<usize>,
    indent: bool,
    safe: bool,
    selected: bool,
}
#[derive(Clone, Copy)]
enum Operation {
    All,
    Copy,
    Indent(bool),
}

fn safe_to_indent(raw: &str) -> bool {
    !["\x60", "\"\"\"", "@\"", "@$\"", "R\"", "\\\n", "\\\r"]
        .iter()
        .any(|s| raw.contains(s))
}

impl CodeTarget {
    pub(crate) fn at(
        ws: &mut Workspace,
        slot: usize,
        pointer: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Self> {
        let tab = &mut ws.tabs[slot];
        let page = tab.markdown.as_mut().filter(|p| p.instant)?;
        let at = if let Some(pt) = pointer {
            let (at, false) = page.geometry.nearest(pt)? else {
                return None;
            };
            at
        } else {
            tab.editor.read(cx).cursor()
        };
        let Block::Code(lines) = page.doc.block(page.doc.line_at(at))? else {
            return None;
        };
        let all = page.doc.lines[lines.start].start..page.doc.lines[lines.end - 1].end;
        let body = page.doc.body(&page.text, at)?;
        let indent = matches!(
            body.language.to_ascii_lowercase().as_str(),
            "c" | "cpp"
                | "c++"
                | "cs"
                | "c#"
                | "csharp"
                | "java"
                | "js"
                | "javascript"
                | "ts"
                | "typescript"
        );
        let safe = indent
            && !body.bytes.is_empty()
            && tab.editor.read(cx).is_editable()
            && safe_to_indent(&page.text[body.bytes.clone()]);
        let range = body.bytes;
        let sel = tab.editor.read(cx).selected_range();
        let keep = sel.start <= at && at <= sel.end;
        if !keep {
            page.cell = None;
            page.select(&tab.editor, at, at, w, cx);
        }
        let selected = keep && !sel.is_empty() && sel.start < range.end && sel.end > range.start;
        Some(Self {
            slot,
            editor: tab.editor.entity_id(),
            revision: tab.revision,
            all,
            body: range,
            indent,
            safe,
            selected,
        })
    }
    pub(crate) fn empty(&self) -> bool {
        self.body.is_empty()
    }
    pub(crate) fn menu(&self, mut menu: PopupMenu, owner: WeakEntity<Workspace>) -> PopupMenu {
        let action = |label: &'static str, op, enabled: bool| {
            let target = self.clone();
            let owner = owner.clone();
            PopupMenuItem::new(label)
                .disabled(!enabled)
                .on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |ws, cx| target.run(ws, op, w, cx));
                })
        };
        menu = menu
            .item(action("全选（含定界符）", Operation::All, true))
            .separator()
            .item(action("复制代码块内容", Operation::Copy, !self.empty()));
        if self.indent {
            menu = menu
                .item(action(
                    "为选中内容调整缩进",
                    Operation::Indent(true),
                    self.safe && self.selected,
                ))
                .item(action(
                    "为整个代码块调整缩进",
                    Operation::Indent(false),
                    self.safe,
                ));
        }
        menu
    }
    fn run(&self, ws: &mut Workspace, op: Operation, w: &mut Window, cx: &mut Context<Workspace>) {
        if !ws.tabs.get(self.slot).is_some_and(|t| {
            t.editor.entity_id() == self.editor && t.revision == self.revision && t.instant()
        }) {
            return;
        }
        ws.activate(Key::Source(self.slot), w, cx);
        let tab = &mut ws.tabs[self.slot];
        let page = tab.markdown.as_mut().unwrap();
        tab.sequence.stop(&tab.editor, cx);
        page.focused = true;
        match op {
            Operation::All => page.select(&tab.editor, self.all.start, self.all.end, w, cx),
            Operation::Copy => cx.write_to_clipboard(ClipboardItem::new_string(
                page.text[self.body.clone()].replace('\n', "\r\n"),
            )),
            Operation::Indent(only) => {
                if !self.safe || !tab.editor.read(cx).is_editable() {
                    return;
                }
                let editor = tab.editor.read(cx);
                let sel = editor.selected_range();
                let reverse = editor.cursor() == sel.start;
                let (edits, new) = adjust(&page.text, self.body.clone(), sel, only);
                if edits.is_empty() {
                    return;
                }
                tab.editor.update(cx, |e, cx| {
                    e.begin_undo_group();
                    e.replace_ranges(edits, w, cx);
                    e.set_selected_range_with_direction(new, reverse, cx);
                    e.end_undo_group();
                })
            }
        }
        cx.notify();
    }
}

// Formatting never rewrites tokens or blank lines. The entire operation is
// linear in the body size, including a partial selection near the end.
type Changes = Vec<(Range<usize>, String)>;
fn adjust(
    text: &str,
    body: Range<usize>,
    sel: Range<usize>,
    only: bool,
) -> (Changes, Range<usize>) {
    let mut changes = vec![];
    let mut next = sel.clone();
    let mut start = body.start;
    let mut depth = 0usize;
    let mut comment = false;
    for line in text[body].split('\n') {
        let end = start + line.len();
        let token = line.trim_start_matches([' ', '\t']);
        let width = line.len() - token.len();
        if !token.is_empty() && !comment && (!only || (sel.start <= end && sel.end > start)) {
            let dedent = token.starts_with(['}', ']', ')'])
                || token.starts_with("case ")
                || token.starts_with("default:");
            let indent = depth.saturating_sub(usize::from(dedent)) * 4;
            if indent != width || line[..width].contains('\t') {
                let shift = |p: usize, after: &mut usize, left: bool| {
                    if p > start || p == start && !left {
                        *after = *after + indent - width.min(p - start)
                    }
                };
                shift(sel.start, &mut next.start, !sel.is_empty());
                shift(sel.end, &mut next.end, false);
                changes.push((start..start + width, " ".repeat(indent)))
            }
        }
        let mut chars = token.chars().peekable();
        let mut quote = None;
        while let Some(ch) = chars.next() {
            if comment {
                if ch == '*' && chars.next_if_eq(&'/').is_some() {
                    comment = false
                }
            } else if let Some(q) = quote {
                if ch == '\\' {
                    chars.next();
                } else if ch == q {
                    quote = None
                }
            } else {
                match ch {
                    '/' if chars.next_if_eq(&'/').is_some() => break,
                    '/' if chars.next_if_eq(&'*').is_some() => comment = true,
                    '"' | '\'' => quote = Some(ch),
                    '{' | '[' | '(' => depth = (depth + 1).min(96),
                    '}' | ']' | ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        start = end + 1;
    }
    (changes, next)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn formatting_preserves_selection_and_content() {
        let raw = "~~~js\nfunction f(){\nreturn 3;\n}\n~~~";
        let body = 6..raw.len() - 4;
        let at = raw.find("return").unwrap();
        let (edits, sel) = adjust(raw, body.clone(), at..at + 6, true);
        assert_eq!(edits, [(at..at, "    ".to_string())]);
        assert_eq!(sel, at..at + 10);
        let (_, caret) = adjust(raw, body, at + 3..at + 3, false);
        assert_eq!(caret, at + 7..at + 7);
        assert!(!safe_to_indent("const s = \x60one\n two\x60;"));
    }
}
