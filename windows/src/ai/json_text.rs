use std::fmt::Write as _;

// Match System.Text.Json in version hashes and form size limits.
pub(super) fn encoded(s: &str) -> String {
    let mut result = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '\x08' => result.push_str("\\b"),
            '\x0c' => result.push_str("\\f"),
            c if (' '..='~').contains(&c)
                && !matches!(c, '"' | '\'' | '+' | '&' | '<' | '>' | '\x60') =>
            {
                result.push(c)
            }
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    write!(result, "\\u{unit:04X}").unwrap()
                }
            }
        }
    }
    result.push('"');
    result
}
