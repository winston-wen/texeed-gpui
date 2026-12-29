//! gpui-component owns menu focus, keyboard navigation, selection and snippet
//! replacement. Derive each replacement range from the actual TeX argument.
use super::*;
use input::{InputEditsEvent, RopeExt};
use lsp_types::{
    CompletionItem, CompletionItemKind, CompletionTextEdit, InsertTextFormat, InsertTextMode,
    TextEdit,
};
use regex::Regex;
use std::sync::LazyLock;

struct Prefix<'a> {
    start: usize,
    typed: &'a str,
    slash: bool,
    reference: Option<bool>,
    chosen: HashSet<&'a str>,
}
fn valid(s: &str) -> bool {
    let line = s.rsplit_once('\n').map_or(s, |(_, line)| line);
    let mut escape = false;
    for ch in line.chars() {
        if ch == '%' && !escape {
            return false;
        }
        escape = ch == '\\' && !escape;
    }
    !escape
}
fn context(before: &str, explicit: bool) -> Option<Prefix<'_>> {
    static REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\\((?:(?:eq|auto|page|name|v|c|C|labelc)?ref|[a-zA-Z]*cite[a-zA-Z]*))\*?(?:\[[^\]]*\]){0,2}\{([^{}]*)$").unwrap()
    });
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\\([a-zA-Z@]*)$").unwrap());
    let look = before.char_indices().rev().nth(2047).map_or(0, |(i, _)| i);
    let tail = &before[look..];
    let mut chosen = HashSet::new();
    let (typed, slash, reference) = if let Some(m) = REFERENCE.captures(tail) {
        if !valid(before) || !valid(&before[..look + m.get(0)?.start()]) {
            return None;
        }
        let mut keys = m.get(2)?.as_str().split(',');
        let typed = keys.next_back()?.trim_start();
        chosen.extend(keys.map(str::trim));
        (
            typed,
            false,
            Some(m[1].to_ascii_lowercase().contains("cite")),
        )
    } else if let Some(m) = COMMAND.captures(tail) {
        if !valid(&before[..look + m.get(0)?.start()]) {
            return None;
        }
        (m.get(1)?.as_str(), false, None)
    } else if explicit && valid(before) {
        ("", true, None)
    } else {
        return None;
    };
    Some(Prefix {
        start: before.len() - typed.len(),
        typed,
        slash,
        reference,
        chosen,
    })
}
fn snippet(value: &str, slash: bool, indent: &str) -> String {
    let mut out = String::new();
    if slash {
        out.push_str(r"\\")
    }
    for ch in value.chars() {
        match ch {
            '¦' => out.push_str("$0"),
            '\\' | '$' | '}' => {
                out.push('\\');
                out.push(ch)
            }
            '\n' => {
                out.push(ch);
                out.push_str(indent)
            }
            _ => out.push(ch),
        }
    }
    out
}
fn suggestions(
    prefix: &Prefix<'_>,
    path: &Path,
    text: &str,
    rope: &input::Rope,
    data: &latex::catalog::Catalog,
    explicit: bool,
) -> Vec<CompletionItem> {
    let end = prefix.start + prefix.typed.len();
    let range = lsp_types::Range::new(
        rope.offset_to_position(prefix.start),
        rope.offset_to_position(end),
    );
    let mut out = vec![];
    let mut other = vec![];
    let query = prefix.typed.to_lowercase();
    let mut add = |name: &str, new_text: String, detail: String, is_command: bool| {
        let matches = name.to_lowercase().starts_with(&query);
        if !matches && !explicit {
            return;
        }
        let target = if matches { &mut out } else { &mut other };
        target.push(CompletionItem {
            label: name.into(),
            detail: Some(detail),
            kind: Some(if is_command {
                CompletionItemKind::SNIPPET
            } else {
                CompletionItemKind::REFERENCE
            }),
            insert_text_format: is_command.then_some(InsertTextFormat::SNIPPET),
            insert_text_mode: Some(InsertTextMode::AS_IS),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(range, new_text))),
            ..Default::default()
        })
    };
    if let Some(cite) = prefix.reference {
        let mut seen = HashSet::new();
        for r in data.references(path, text, cite) {
            if prefix.chosen.contains(&*r.title) || !seen.insert(r.title.clone()) {
                continue;
            }
            add(
                &r.title,
                r.title.to_string(),
                if !cite {
                    format!("{}:{}", r.detail, r.line + 1)
                } else {
                    format!(
                        "{} · {}:{}",
                        r.detail,
                        r.path.file_name().unwrap_or_default().to_string_lossy(),
                        r.line + 1
                    )
                },
                false,
            );
        }
    } else {
        let line = text[..prefix.start].rsplit('\n').next().unwrap_or_default();
        let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        for &(name, body, desc) in commands::ALL {
            if !explicit && !name.starts_with(&query) {
                continue;
            }
            add(name, snippet(body, prefix.slash, indent), desc.into(), true);
        }
    }
    out.extend(other);
    out
}
impl Workspace {
    fn complete_source(&self, i: usize, explicit: bool, w: &mut Window, cx: &mut App) {
        let t = &self.tabs[i];
        let state = t.editor.read(cx);
        if t.sequence.multiple()
            || storage::markdown(&t.doc.path)
            || !state.focus_handle(cx).is_focused(w)
            || state.selections().len() != 1
            || !state.is_editable()
            || state.is_composing()
        {
            return;
        }
        let pos = state.cursor();
        let source = state.value();
        let Some(prefix) = context(&source[..pos], explicit) else {
            self.hide_suggestions(i, cx);
            return;
        };
        let items = suggestions(
            &prefix,
            &t.doc.path,
            &source,
            state.text(),
            self.project.index.catalog(),
            explicit,
        );
        if items.is_empty() {
            self.hide_suggestions(i, cx);
            return;
        }
        t.editor.update(cx, |state, cx| {
            state.present_completion_items(prefix.start, prefix.typed, items, cx)
        })
    }
    fn hide_suggestions(&self, i: usize, cx: &mut App) {
        let editor = &self.tabs[i].editor;
        if editor.read(cx).completion_menu_state().open {
            editor.update(cx, |state, cx| state.dismiss_completion_overlay(cx))
        }
    }
    pub fn completion_watch(
        &self,
        editor: &Entity<EditorState>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.subscribe_in(editor, w, |ws, editor, event: &InputEditsEvent, w, cx| {
            let Some(i) = ws.tabs.iter().position(|t| t.editor == *editor) else {
                return;
            };
            if storage::markdown(&ws.tabs[i].doc.path) {
                return;
            }
            let state = editor.read(cx);
            let [(edit, rope)] = event.edits() else {
                ws.hide_suggestions(i, cx);
                return;
            };
            let range = edit.start_byte..edit.new_end_byte;
            let insert = if range.len() <= 128 {
                rope.slice(range.clone()).to_string()
            } else {
                String::new()
            };
            let cursor = state.cursor();
            let trigger = if range.is_empty() {
                state.completion_menu_state().open
            } else {
                match insert.chars().next() {
                    Some(c) if c.len_utf8() == insert.len() => {
                        c.is_alphanumeric()
                            || matches!(c, '\\' | '{' | ',' | '_' | ':' | '-' | '.' | '@')
                    }
                    Some(_)
                        if cursor.checked_sub(1).is_some_and(|p| {
                            range.contains(&p)
                                && insert.as_bytes().get(p - range.start) == Some(&b'{')
                        }) =>
                    {
                        true
                    }
                    _ => false,
                }
            };
            if trigger && insert.ends_with("{}") {
                // A confirmation schedules dismissal of its old popup. Run after it,
                // and only if this insertion still owns the same caret and version.
                let owner = editor.clone();
                let snapshot = rope.clone();
                cx.spawn_in(w, async move |ws, cx| {
                    let _ = ws.update_in(cx, |ws, w, cx| {
                        if ws.tabs.get(i).is_some_and(|t| {
                            t.editor == owner
                                && owner.read(cx).text() == &snapshot
                                && owner.read(cx).cursor() == cursor
                        }) {
                            ws.complete_source(i, false, w, cx)
                        }
                    });
                })
                .detach()
            } else if trigger {
                ws.complete_source(i, false, w, cx)
            } else {
                ws.hide_suggestions(i, cx)
            }
        })
    }
    pub fn complete_command(&self, w: &mut Window, cx: &mut App) -> bool {
        if let Some(t) = self.current()
            && !storage::markdown(&t.doc.path)
            && t.editor.read(cx).focus_handle(cx).is_focused(w)
        {
            self.complete_source(self.active, true, w, cx);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn command_and_reference_context() {
        for raw in [
            r"% \ref{",
            r"\\sect",
            r"\\cite{",
            r"\% stuff % \section",
            r"\ref{x}",
            "plain",
        ] {
            assert!(context(raw, false).is_none(), "{raw}")
        }
        assert!(context(r"\% \sub", false).is_some());
        let p = context(r"\Cref*{already,  abc:", false).unwrap();
        assert_eq!(p.reference, Some(false));
        assert_eq!(p.typed, "abc:");
        assert!(p.chosen.contains("already"));
        assert!(context("plain", true).unwrap().slash);
        assert_eq!(commands::ALL.len(), 81);
        let text = "🗒️ 中文 \\sec";
        let p = context(text, false).unwrap();
        let data = latex::catalog::Catalog::default();
        let list = suggestions(
            &p,
            Path::new("main.tex"),
            text,
            &input::Rope::from(text),
            &data,
            false,
        );
        let Some(CompletionTextEdit::Edit(edit)) = &list[0].text_edit else {
            panic!()
        };
        let rope = input::Rope::from(text);
        let applied =
            rope.position_to_offset(&edit.range.start)..rope.position_to_offset(&edit.range.end);
        assert_eq!(&text[applied.clone()], "sec");
        assert_eq!(applied.end, text.len());
        assert_eq!(edit.range.end.character - edit.range.start.character, 3);
        assert_eq!(edit.new_text, r"section{$0\}");
    }
    #[::core::prelude::v1::test]
    fn multiple_citations_exclude_duplicates_and_nested_entries() {
        let path = PathBuf::from("refs.bib");
        let src = r#"@comment{fake, ignore}
@preamble{"mail"}
@string{hidden="A"}
@article{A,title={Contact someone@book{nope, nope}}}
@book(B,title="second")
@book{B,title={duplicate}}
@book{C,title={final}}"#;
        let cat = latex::catalog::Catalog::default()
            .update(Path::new("."), vec![(path, input::Rope::from(src))]);
        let tex = r"\parencite[see][pp. 1]{A, ";
        let list = suggestions(
            &context(tex, false).unwrap(),
            Path::new("main.tex"),
            tex,
            &input::Rope::from(tex),
            &cat,
            false,
        );
        assert_eq!(
            list.iter().map(|x| x.label.as_str()).collect::<Vec<_>>(),
            ["B", "C"]
        );
        assert!(list[0].detail.as_ref().unwrap().contains("second"))
    }
}
