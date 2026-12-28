//! Match the editor's four-column indentation. Scan only the bounded prefix
//! before Enter. Quoted strings, comments and JS regexes do not create scopes.
use super::*;
use edit::{Edit, change};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Python,
    JavaScript,
    RustCss,
    Braces,
    Plain,
}
fn mode(language: &str) -> Mode {
    match language.to_ascii_lowercase().as_str() {
        "py" | "python" | "python3" => Mode::Python,
        "rust" | "rs" | "css" | "scss" | "less" => Mode::RustCss,
        "javascript" | "js" | "jsx" | "typescript" | "ts" | "tsx" => Mode::JavaScript,
        "c" | "cpp" | "c++" | "cs" | "csharp" | "c#" | "java" | "go" | "swift" | "kotlin"
        | "kt" | "json" | "jsonc" => Mode::Braces,
        _ => Mode::Plain,
    }
}
fn cols(s: &str) -> usize {
    s.encode_utf16()
        .fold(0, |n, ch| n + if ch == 9 { 4 - n % 4 } else { 1 })
}
fn word(s: &str, words: &[&str]) -> bool {
    words.iter().any(|&w| {
        s.strip_prefix(w)
            .is_some_and(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    })
}
fn regex_end(s: &[u8]) -> Option<usize> {
    let mut class = false;
    let mut escaped = false;
    for (i, &c) in s.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            b'\\' => escaped = true,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return Some(i + 1),
            _ => {}
        }
    }
    None
}
struct Scope {
    end: u8,
    base: usize,
    inner: usize,
}
fn indentation(
    context: &str,
    mode: Mode,
    current: usize,
    pair: bool,
    next: u8,
    local: bool,
) -> (usize, usize) {
    let py = mode == Mode::Python;
    let mut stack: Vec<Scope> = vec![];
    let (mut quote, mut triple, mut comment) = (0u8, false, false);
    let (mut last, mut code, mut unmatched, mut suite) = (0, "", false, 0);
    for row in context.split('\n') {
        let s = row.trim_start_matches([' ', '\t']);
        let indent = cols(&row[..row.len() - s.len()]);
        let top = stack.is_empty();
        let mut colon = None;
        code = s;
        last = 0;
        let mut i = 0;
        let raw = s.as_bytes();
        while i < raw.len() {
            let c = raw[i];
            i += 1;
            let tail = &raw[i..];
            if comment {
                if c == b'*' && tail.starts_with(b"/") {
                    comment = false;
                    i += 1
                }
                continue;
            }
            if quote != 0 {
                if c == b'\\' {
                    i += 1;
                    continue;
                }
                if c != quote {
                    continue;
                }
                if triple {
                    if !tail.starts_with(&[c, c]) {
                        continue;
                    }
                    i += 2;
                    triple = false;
                }
                quote = 0;
                last = b's';
                continue;
            }
            if (py && c == b'#') || (!py && c == b'/' && tail.starts_with(b"/")) {
                code = &s[..i - 1];
                break;
            }
            if !py && c == b'/' && tail.starts_with(b"*") {
                i += 1;
                comment = true;
                continue;
            }
            if c.is_ascii_whitespace() {
                continue;
            }
            if mode == Mode::JavaScript
                && c == b'/'
                && matches!(last, 0 | b'=' | b'(' | b',' | b':' | b'[')
                && let Some(count) = regex_end(tail)
            {
                i += count;
                last = b's';
                continue;
            }
            last = c;
            match c {
                b':' if stack.is_empty() => colon = Some(i),
                b'"' | b'\'' | b'\x60' if !py || c != b'\x60' => {
                    quote = c;
                    triple = py && tail.starts_with(&[c, c]);
                    if triple {
                        i += 2
                    }
                }
                b'(' | b'[' | b'{' => {
                    if stack.len() == 96 {
                        return (current, current);
                    }
                    let args = s[i..].trim_start_matches([' ', '\t']);
                    let inner = if !args.is_empty()
                        && (py || c != b'{')
                        && !args.starts_with(if py { "#" } else { "//" })
                    {
                        indent + cols(&s[..s.len() - args.len()])
                    } else {
                        indent + 4
                    };
                    stack.push(Scope {
                        end: if c == b'(' { b')' } else { c + 2 },
                        base: indent,
                        inner,
                    });
                }
                b')' | b']' | b'}' => {
                    if stack.last().is_some_and(|t| t.end == c) {
                        stack.pop();
                    } else {
                        unmatched = true;
                    }
                }
                _ => {}
            }
        }
        if !triple && quote != b'\x60' {
            quote = 0;
        }
        if py && top && !row.is_empty() {
            suite = if indent < suite {
                indent / 4 * 4
            } else {
                indent.div_ceil(4) * 4
            };
            let exit = |s: &str| word(s, &["return", "pass"]);
            if last == b':' {
                suite += 4;
            } else if exit(code) || colon.is_some_and(|i| exit(code[i..].trim_start())) {
                suite = suite.saturating_sub(4)
            }
        }
    }
    if comment || quote != 0 {
        return (current, current);
    }
    if let Some(top) = stack.pop() {
        if !pair && next == top.end {
            return (top.base, top.base);
        }
        let outer = if mode == Mode::RustCss {
            stack.last().map_or(0, |s| s.inner)
        } else {
            top.base
        };
        return (top.inner, outer);
    }
    if unmatched || local {
        return (current, current);
    }
    if py {
        return (suite, current);
    }
    let extra = mode == Mode::Braces && matches!(last, b'"' | b'\'')
        || last == b')' && word(code, &["if", "while", "for"])
        || matches!(last, b'+' | b'=' | b'&' | b'|');
    (if extra { current + 4 } else { 0 }, current)
}

pub(super) fn newline(doc: &Document, s: &str, sel: Range<usize>) -> Option<Edit> {
    let body = doc.body(s, sel.start)?;
    if sel.start < body.bytes.start || sel.end > body.bytes.end {
        return None;
    }
    let begin = doc.lines[doc.line_at(sel.start)].start;
    let end = doc.lines[doc.line_at(sel.end)].end;
    let before = &s[begin..sel.start];
    let after = s[sel.end..end].trim_start_matches([' ', '\t']);
    let pair = sel.is_empty()
        && ((before.ends_with('{') && after.starts_with('}'))
            || (before.ends_with('[') && after.starts_with(']')))
        && sel.end == end - after.len();
    let mode = mode(body.language);
    let container: String = body
        .prefix
        .chars()
        .map(|c| if c == '>' || c == '\t' { c } else { ' ' })
        .collect();
    let container = if body.prefix.trim().is_empty() {
        ""
    } else {
        &container
    };
    let before = before.strip_prefix(container).unwrap_or(before);
    let ws = &before[..before.len() - before.trim_start_matches([' ', '\t']).len()];
    let current = cols(ws);
    let local = sel.start - body.bytes.start > 32768;
    let (mut inner, mut outer) = (ws.to_owned(), ws.to_owned());
    if mode != Mode::Plain && before.len() <= 32768 {
        let context = &s[body.bytes.start..sel.start];
        let stripped;
        let context = if local {
            before
        } else if container.is_empty() {
            context
        } else {
            stripped = context
                .split('\n')
                .map(|line| line.strip_prefix(container).unwrap_or(line))
                .collect::<Vec<_>>()
                .join("\n");
            &stripped
        };
        let (a, b) = indentation(
            context,
            mode,
            current,
            pair,
            after.as_bytes().first().copied().unwrap_or_default(),
            local,
        );
        inner = " ".repeat(a);
        outer = " ".repeat(b);
    }
    let mut insert = format!("\n{container}{inner}");
    let at = sel.start + insert.len();
    if pair {
        insert.push('\n');
        insert.push_str(container);
        insert.push_str(&outer);
    }
    let mut op = change(sel.start..end - after.len(), insert);
    op.at = at;
    Some(op)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn enter_with_language_context_and_selection() {
        for (lang, marked, expected) in [
            ("js", "function f() {|}", "function f() {\n    |\n}"),
            (
                "json",
                "    \"items\": [|]",
                "    \"items\": [\n        |\n    ]",
            ),
            ("py", "if ok: # note|", "if ok: # note\n    |"),
            ("python", "if ok:\n\tif x:|", "if ok:\n\tif x:\n        |"),
            (
                "python",
                "def f():\n    return x|",
                "def f():\n    return x\n|",
            ),
            ("python", "out = f(a,|", "out = f(a,\n        |"),
            ("python", "if ok:|  run()", "if ok:\n    |run()"),
            ("python", "    # if x:|", "    # if x:\n    |"),
            (
                "cpp",
                "void f() {\n    if (ok) { // yes|",
                "void f() {\n    if (ok) { // yes\n        |",
            ),
            ("c", "f(|)", "f(\n|)"),
            ("js", "const r = /{/;|", "const r = /{/;\n|"),
            ("js", "/* multi\n  if(x) {|", "/* multi\n  if(x) {\n  |"),
            ("js", "if (x) {|old|", "if (x) {\n    |"),
            ("", "\titems = [|]", "\titems = [\n\t|\n\t]"),
            ("text", "  alpha|", "  alpha\n  |"),
            ("js", "const 示例 = '内{容';|", "const 示例 = '内{容';\n|"),
        ] {
            let input = format!("~~~{lang}\n{marked}\n~~~");
            let a = input.find('|').unwrap();
            let b = input.rfind('|').unwrap();
            let mut raw = input.replace('|', "");
            let op = newline(&Document::parse(&raw), &raw, a..a.max(b - 1)).unwrap();
            raw.replace_range(op.range, &op.text);
            raw.insert(op.at, '|');
            assert_eq!(raw, format!("~~~{lang}\n{expected}\n~~~"));
        }
    }
}
