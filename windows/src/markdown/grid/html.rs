//! Windows CF_HTML indexes UTF-8 bytes including the ASCII header.
//! Tokenization accepts only a rectangular, unnested table. It never
//! constructs a browser or fetches linked resources.
use html5ever::tokenizer::{BufferQueue, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer};
pub(super) fn fragment(s: &str) -> String {
    const OPEN: &str = "<html><body><!--StartFragment-->";
    const CLOSE: &str = "<!--EndFragment--></body></html>";
    let header = |a, b, c, d| {
        format!(
            "Version:1.0\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n"
        )
    };
    let a = header(0, 0, 0, 0).len();
    let c = a + OPEN.len();
    let d = c + s.len();
    format!("{}{OPEN}{s}{CLOSE}", header(a, d + CLOSE.len(), c, d))
}
#[derive(Default)]
struct Grid {
    rows: Vec<Vec<String>>,
    row: Option<Vec<String>>,
    cell: Option<String>,
    inside: bool,
    ended: bool,
    head: bool,
    invalid: bool,
    count: usize,
}
impl Grid {
    fn push(&mut self, t: Token) -> Option<()> {
        match t {
            Token::CharacterTokens(s) => {
                if let Some(c) = &mut self.cell {
                    c.push_str(&s.replace(['\r', '\n'], " "))
                } else if !self.head && !s.trim().is_empty() {
                    return None;
                }
            }
            Token::TagToken(t) => {
                let open = t.kind == StartTag;
                match (t.name.as_ref(), open) {
                    ("head", _) if !self.inside => self.head = open,
                    ("table", true) if !self.ended && !self.inside => self.inside = true,
                    ("table", false) if self.inside && self.row.is_none() => {
                        self.ended = true;
                        self.inside = false
                    }
                    ("table", _) => return None,
                    _ if !self.inside => (),
                    ("tr", true) if self.row.is_none() => self.row = Some(vec![]),
                    ("tr", false) if self.cell.is_none() => {
                        let row = self.row.take()?;
                        if row.is_empty() || self.rows.first().is_some_and(|r| r.len() != row.len())
                        {
                            return None;
                        }
                        self.rows.push(row)
                    }
                    ("td" | "th", true) if self.cell.is_none() && self.row.is_some() => {
                        if t.attrs
                            .iter()
                            .any(|a| matches!(a.name.local.as_ref(), "rowspan" | "colspan"))
                        {
                            return None;
                        }
                        self.cell = Some(String::new())
                    }
                    ("td" | "th", false) => {
                        self.count += 1;
                        if self.count > 10000 {
                            return None;
                        }
                        self.row.as_mut()?.push(self.cell.take()?)
                    }
                    ("br", _) => self.cell.as_mut()?.push(' '),
                    ("b" | "strong", _) => self.cell.as_mut()?.push_str("**"),
                    ("i" | "em", _) => self.cell.as_mut()?.push('*'),
                    ("thead" | "tbody" | "tfoot" | "colgroup" | "col" | "span" | "font", _) => (),
                    _ => return None,
                }
            }
            Token::NullCharacterToken => return None,
            _ => (),
        }
        Some(())
    }
}
impl TokenSink for Grid {
    type Handle = ();
    fn process_token(&mut self, t: Token, _: u64) -> TokenSinkResult<()> {
        if !self.invalid && self.push(t).is_none() {
            self.invalid = true
        }
        TokenSinkResult::Continue
    }
}
pub(super) fn parse(html: &str) -> Option<Vec<Vec<String>>> {
    if html.len() > 16_000_000 || html.encode_utf16().count() > 4_000_000 {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    if !lower.contains("<table") {
        return None;
    }
    let mut s = html;
    if let (Some(a), Some(b)) = (
        lower.find("<!--startfragment-->"),
        lower.rfind("<!--endfragment-->"),
    ) && a < b
        && lower[a..b].contains("<table")
    {
        s = &html[a..b]
    } else if html.starts_with("Version:") {
        s = &html[html.find('<')?..]
    }
    let mut input = BufferQueue::default();
    input.push_back(s.into());
    let mut tok = Tokenizer::new(Grid::default(), Default::default());
    let _ = tok.feed(&mut input);
    tok.end();
    let g = tok.sink;
    (!g.invalid && g.ended && !g.rows.is_empty()).then_some(g.rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cp_html_roundtrip_rich_unicode() {
        let f = "<table><tr><td>词&amp;龙</td><th><b>42</b></th></tr></table>";
        let h = fragment(f);
        let numbers = h
            .lines()
            .skip(1)
            .take(4)
            .map(|s| s.split_once(':').unwrap().1.parse::<usize>().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(&h[numbers[2]..numbers[3]], f);
        assert_eq!(parse(&h).unwrap(), [["词&龙", "**42**"]]);
        assert!(parse(&f.replace("<td>", "<td colspan='2'>")).is_none());
        assert!(parse(&f.repeat(2)).is_none());
        assert!(parse(&f.replace("42", "<img src='https://example.invalid/'>")).is_none());
    }
}
