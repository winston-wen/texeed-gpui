//! Whitespace-only formatting. Use the same scanner as dependency discovery.
//! Literal ranges and lines are both ordered, so a document with many inline
//! verb commands only requires one pass through the ranges.
use super::{group, mask, name};
use std::fmt::Write;

fn structure(mut line: &str) -> (i32, i32) {
    let (mut closes, mut delta) = (0, 0);
    let mut leading = true;
    while !line.is_empty() {
        let Some(index) = line.find(['{', '}', '\\']) else {
            break;
        };
        leading &= line[..index].trim().is_empty();
        let token = line.as_bytes()[index];
        line = &line[index + 1..];
        let change = match token {
            b'{' => 1,
            b'}' => -1,
            _ if line.starts_with(['[', ']']) => {
                let opening = line.starts_with('[');
                line = &line[1..];
                if opening { 1 } else { -1 }
            }
            _ => match name(&mut line) {
                cmd @ ("begin" | "end") => {
                    let mut rest = line;
                    while group(&mut rest, '[', ']').is_some() {}
                    if group(&mut rest, '{', '}').is_some() {
                        line = rest;
                        if cmd == "begin" { 1 } else { -1 }
                    } else {
                        0
                    }
                }
                _ => 0,
            },
        };
        leading &= change < 0;
        if leading {
            closes += 1;
        }
        delta += change;
    }
    (closes, delta)
}

pub fn document(source: &str) -> String {
    let mut spans = Vec::new();
    let code = mask(source, |s| spans.push(s));
    let mut spans = spans.into_iter().peekable();
    let newline = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut output = String::with_capacity(source.len());
    let (mut offset, mut depth) = (0, 0);
    for (raw, masked) in source.split('\n').zip(code.split('\n')) {
        if offset != 0 {
            output.push_str(newline);
        }
        while spans.peek().is_some_and(|r| r.end <= offset) {
            spans.next();
        }
        let literal = spans.peek().is_some_and(|r| r.start < offset + raw.len());
        let line = raw.trim_end_matches('\r');
        let (closes, delta) = structure(masked);
        if literal {
            output.push_str(line);
        } else if !line.trim().is_empty() {
            let width = (depth - closes).max(0) as usize * 2;
            write!(output, "{:width$}{}", "", line.trim_start()).unwrap();
        }
        depth = (depth + delta).clamp(0, 100);
        offset += raw.len() + 1;
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nesting_escaped_and_comments() {
        let input = "\\begin{文稿}\r\n\\[ % }\r\n  x{\\% \\{ \\\\[3pt]\r\n   \r\n} \\]\r\n  \\end {文稿}\r\n";
        let expected = "\\begin{文稿}\r\n  \\[ % }\r\n    x{\\% \\{ \\\\[3pt]\r\n\r\n  } \\]\r\n\\end {文稿}\r\n";
        assert_eq!(document(input), expected);
        assert_eq!(document(expected), expected);
    }
    #[test]
    fn preserves_literal_lines_and_unterminated_blocks() {
        let input = "{\n\t\\verb|}|  text\n   \\begin{minted}{c}\n }\n  \n\\end{minted}\nhello\n}\n\\begin{verbatim}\n \t raw";
        assert_eq!(document(input), input.replace("hello", "  hello"));
        assert_eq!(document(""), "");
        assert_eq!(document("}\nx\n\\end{x}\ny"), "}\nx\n\\end{x}\ny");
    }
}
