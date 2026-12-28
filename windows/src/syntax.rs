//! TeXeed's two source grammars. Tokenize only as far as the editor requests.
//! Keep cross-line state so repainting a row can start inside math or a literal.
use super::*;
use input::{FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter, Rope, RopeExt};
use regex::Regex;
use std::{cell::RefCell, ops::Range, rc::Rc, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Command,
    Comment,
    Math,
    Brace,
    Number,
    Field,
}
use self::Role::*;
type Colors = [Hsla; 6];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
enum Mode {
    #[default]
    Plain,
    Formula(&'static str),
    Literal,
    Quoted,
}
#[derive(Default)]
struct Line {
    next: Mode,
    runs: Vec<(Range<usize>, Role)>,
}
impl Line {
    fn push(&mut self, start: usize, end: usize, role: Role) {
        if start >= end {
            return;
        }
        if let Some((r, last)) = self.runs.last_mut()
            && *last == role
            && r.end == start
        {
            r.end = end;
        } else {
            self.runs.push((start..end, role))
        }
    }
}

static TEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\\(?:[a-zA-Z@]+\*?|.)|[%$&{}\[\]_^]|\b[0-9]+(?:\.[0-9]+)?\b").unwrap()
});
static END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\\end\{(?:verbatim|lstlisting|minted)\}").unwrap());
static BIB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"@[a-zA-Z]+|\b[a-zA-Z_]+\s*=|[%"{}=,]|\b[0-9]+\b"#).unwrap());

fn scan(text: &str, mode: Mode, bib: bool) -> Line {
    let mut line = Line {
        next: mode,
        ..Default::default()
    };
    let mut pos = 0;
    while pos < text.len() {
        if line.next == Mode::Literal {
            let close = END.find_at(text, pos);
            let end = close.map_or(text.len(), |m| m.end());
            line.push(pos, end, Comment);
            if close.is_some() {
                line.next = Mode::Plain
            }
            pos = end;
            continue;
        }
        if line.next == Mode::Quoted {
            let close = text[pos..]
                .match_indices('"')
                .find(|(i, _)| !text[..pos + i].ends_with('\\'));
            let end = close.map_or(text.len(), |(i, _)| pos + i + 1);
            line.push(pos, end, Math);
            if close.is_some() {
                line.next = Mode::Plain
            }
            pos = end;
            continue;
        }
        let token = if bib { &*BIB } else { &*TEX };
        let hit = token.find_at(text, pos);
        if matches!(line.next, Mode::Formula(_)) {
            line.push(pos, hit.map_or(text.len(), |m| m.start()), Math)
        }
        let Some(hit) = hit else { break };
        let at = hit.start();
        let t = hit.as_str();
        pos = hit.end();
        let style = if let Mode::Formula(close) = line.next {
            if text[at..].starts_with(close) {
                pos = at + close.len();
                line.next = Mode::Plain;
                Math
            } else if t.starts_with('\\') {
                Command
            } else if matches!(t, "{" | "}" | "[" | "]" | "&" | "_" | "^") {
                Brace
            } else {
                Math
            }
        } else if t == "%" {
            pos = text.len();
            Comment
        } else if bib {
            match t {
                "\"" => {
                    line.next = Mode::Quoted;
                    Math
                }
                "{" | "}" | "=" | "," => Brace,
                _ if t.starts_with('@') => Command,
                _ if t.ends_with('=') => {
                    pos = at + t[..t.len() - 1].trim_end().len();
                    Field
                }
                _ => Math,
            }
        } else {
            match t {
                "\\begin"
                    if ["{verbatim}", "{lstlisting}", "{minted}"]
                        .iter()
                        .any(|env| text[pos..].starts_with(env)) =>
                {
                    line.next = Mode::Literal;
                    Comment
                }
                "$" | "\\(" | "\\[" => {
                    let close = match t {
                        "\\(" => "\\)",
                        "\\[" => "\\]",
                        _ if text[pos..].starts_with('$') => {
                            pos += 1;
                            "$$"
                        }
                        _ => "$",
                    };
                    line.next = Mode::Formula(close);
                    Math
                }
                "{" | "}" | "[" | "]" | "&" => Brace,
                "_" | "^" => continue,
                _ if t.starts_with('\\') => Command,
                _ => Number,
            }
        };
        line.push(at, pos, style);
    }
    line
}

struct Highlighter {
    bib: bool,
    colors: Colors,
    text: Rope,
    lines: RefCell<Vec<Line>>,
}

impl Highlighter {
    fn changed(&mut self, first: usize, text: &Rope) {
        self.text = text.clone();
        self.lines.get_mut().truncate(first);
    }
    fn paint(&self, range: &Range<usize>) -> Vec<(Range<usize>, HighlightStyle)> {
        let mut runs = Vec::new();
        if range.is_empty() {
            return runs;
        }
        let mut pos = range.start;
        let first = self.text.offset_to_point(pos).row;
        let last = self
            .text
            .offset_to_point(range.end.min(self.text.len()))
            .row;
        let mut lines = self.lines.borrow_mut();
        while lines.len() <= last {
            let mode = lines.last().map_or(Mode::Plain, |l| l.next);
            let source = self.text.slice_line(lines.len());
            lines.push(scan(&source.to_string(), mode, self.bib));
        }
        // GPUI requests all visible lines in one batch. Size the temporary
        // output for the tokens and their unstyled gaps before filling it.
        let mut capacity = 1;
        for line in &lines[first..=last] {
            let mut previous = None;
            for (r, _) in &line.runs {
                capacity += 1 + usize::from(previous != Some(r.start));
                previous = Some(r.end);
            }
        }
        runs.reserve_exact(capacity);
        for (row, line) in lines.iter().enumerate().take(last + 1).skip(first) {
            let offset = self.text.line_start_offset(row);
            let start = line.runs.partition_point(|(r, _)| offset + r.end <= pos);
            for (r, role) in &line.runs[start..] {
                let from = (offset + r.start).max(pos);
                if from >= range.end {
                    break;
                }
                let end = (offset + r.end).min(range.end);
                if pos < from {
                    runs.push((pos..from, HighlightStyle::default()))
                }
                let style = HighlightStyle {
                    color: Some(self.colors[*role as usize]),
                    font_weight: (*role == Command).then_some(FontWeight::BOLD),
                    font_style: (*role == Comment).then_some(FontStyle::Italic),
                    ..Default::default()
                };
                runs.push((from..end, style));
                pos = end;
            }
        }
        if pos < range.end {
            runs.push((pos..range.end, HighlightStyle::default()))
        }
        runs
    }
}
impl InputHighlighter for Highlighter {
    fn language(&self) -> SharedString {
        if self.bib { "bibtex" } else { "latex" }.into()
    }
    fn update(
        &mut self,
        edit: Option<InputEdit>,
        text: &Rope,
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        self.changed(edit.map_or(0, |e| e.start_position.row), text);
    }
    fn update_batch(
        &mut self,
        edits: &[(InputEdit, Rope)],
        _: bool,
        _: &mut Window,
        _: &mut Context<EditorState>,
    ) {
        if let Some((_, text)) = edits.last() {
            self.changed(
                edits
                    .iter()
                    .map(|(e, _)| e.start_position.row)
                    .min()
                    .unwrap_or(0),
                text,
            )
        }
    }
    fn styles(
        &self,
        range: &Range<usize>,
        _: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.paint(range)
    }
    fn fold_ranges(&self, _: &Rope) -> Vec<FoldRange> {
        vec![]
    }
}

pub fn install(state: &mut EditorState, path: &Path, cx: &mut Context<EditorState>) {
    let bib = path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("bib"));
    let language = if storage::markdown(path) {
        "markdown"
    } else if bib {
        "bibtex"
    } else {
        "latex"
    };
    state.set_highlighter(language, cx);
    let color = |k: &str| cx.global::<palette::themes::Definition>().colors[k];
    let colors = [
        "SyntaxCommand",
        "SyntaxComment",
        "SyntaxMath",
        "SyntaxBrace",
        "SyntaxNumber",
        "SyntaxField",
    ]
    .map(color);
    state.set_highlighter_factory(
        Rc::new(move |language| {
            if language == "markdown" {
                return None;
            }
            Some(Box::new(Highlighter {
                bib,
                colors,
                text: Rope::default(),
                lines: Default::default(),
            }))
        }),
        cx,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parts(text: &str, line: Line) -> Vec<(&str, Role)> {
        line.runs
            .into_iter()
            .map(|(r, role)| (&text[r], role))
            .collect()
    }
    #[::core::prelude::v1::test]
    fn distinguishes_escaped_delimiters_and_bib_fields() {
        let s = r"\% \$ 12.34 $a^2$ % \section";
        assert_eq!(
            parts(s, scan(s, Mode::Plain, false)),
            vec![
                (r"\%", Command),
                (r"\$", Command),
                ("12.34", Number),
                ("$a", Math),
                ("^", Brace),
                ("2$", Math),
                (r"% \section", Comment)
            ]
        );
        let s = r#"@book{x, year = 2026, title="行"#;
        let line = scan(s, Mode::Plain, true);
        assert_eq!(line.next, Mode::Quoted);
        assert_eq!(
            parts(s, line),
            vec![
                ("@book", Command),
                ("{", Brace),
                (",", Brace),
                ("year", Field),
                ("=", Brace),
                ("2026", Math),
                (",", Brace),
                ("title", Field),
                ("=", Brace),
                ("\"行", Math)
            ]
        );
        assert_eq!(scan("二\"}", Mode::Quoted, true).next, Mode::Plain);
    }
    #[::core::prelude::v1::test]
    fn visible_slice_respects_cross_line_state_and_edits() {
        let mut highlighter = Highlighter {
            bib: false,
            colors: [Hsla::default(); 6],
            text: Rope::from("\\begin{minted}\n文字\n\\end{minted}\nmore"),
            lines: Default::default(),
        };
        let a = highlighter.text.line_start_offset(1);
        assert_eq!(
            highlighter.paint(&(a..a + 3))[0].1.font_style,
            Some(FontStyle::Italic)
        );
        assert_eq!(highlighter.lines.borrow().len(), 2);
        highlighter.changed(0, &Rope::from("$$\n文字\n$$ end\nlast"));
        let runs = highlighter.paint(&(3..16));
        let mut pos = 3;
        for (range, style) in runs {
            assert_eq!(range.start, pos);
            if pos == 3 {
                assert!(style.color.is_some());
                assert!(style.font_style.is_none())
            }
            pos = range.end
        }
        assert_eq!(pos, 16);
        assert_eq!(highlighter.lines.borrow()[2].next, Mode::Plain);
    }
}
