//! Convert a bounded clipboard fragment in memory. Never render web content
//! or resolve a network URL to obtain an image.
use super::super::picture;
use html5ever::tokenizer::{
    BufferQueue, StartTag, Tag, Token, TokenSink, TokenSinkResult, Tokenizer,
};
use url::Url;

pub(super) struct Fragment {
    pub parts: Vec<Part>,
    pub web: bool,
}
pub(super) struct Part {
    pub tag: String,
    pub body: String,
    pub code: Option<(String, String)>,
    loose: bool,
}
impl Part {
    fn new(tag: &str, body: String) -> Self {
        Self {
            tag: tag.to_owned(),
            body,
            loose: false,
            code: None,
        }
    }
    fn listing(language: String, text: String) -> Self {
        let fence = if text.contains("\x60\x60\x60") {
            "~".repeat((run(&text, '~') + 1).max(3))
        } else {
            "\x60".repeat(3)
        };
        let mut block = Self::new("pre", format!("{fence}{language}\n{text}\n{fence}"));
        block.code = Some((language, text));
        block
    }
}
fn run(s: &str, c: char) -> usize {
    s.split(|ch| ch != c).map(str::len).max().unwrap_or(0)
}
fn inline_code(s: &str) -> String {
    let f = "\x60".repeat(run(s, '\x60') + 1);
    let p = if s.starts_with('\x60')
        || s.ends_with('\x60')
        || s.starts_with(' ') && s.ends_with(' ') && !s.trim().is_empty()
    {
        " "
    } else {
        ""
    };
    format!("{f}{p}{s}{p}{f}")
}
fn attr<'a>(t: &'a Tag, name: &str) -> Option<&'a str> {
    t.attrs
        .iter()
        .find(|a| a.name.local.as_ref() == name)
        .map(|a| a.value.as_ref())
}
fn language(t: &Tag) -> Option<String> {
    attr(t, "class")?.split_whitespace().find_map(|s| {
        let key = s.to_ascii_lowercase();
        let value = if key.starts_with("language-") {
            &s[9..]
        } else if key.starts_with("lang-") {
            &s[5..]
        } else {
            return None;
        };
        ((1..=80).contains(&value.len())
            && value
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-_.+#".contains(&c)))
        .then(|| value.to_owned())
    })
}
fn destination(s: &str) -> Option<String> {
    if s.is_empty()
        || s.trim() != s
        || s.contains('\\')
        || s.starts_with("//")
        || s.chars().any(char::is_control)
    {
        return None;
    }
    if let Ok(url) = Url::parse(s) {
        if !matches!(url.scheme(), "http" | "https" | "mailto") {
            return None;
        }
    } else if s.split(['/', '?', '#']).next()?.contains(':') {
        return None;
    }
    Some(
        s.replace(' ', "%20")
            .replace('(', "%28")
            .replace(')', "%29")
            .replace('<', "%3C")
            .replace('>', "%3E"),
    )
}
#[derive(Default)]
struct Sink {
    stack: Vec<(String, Vec<Part>)>,
    parts: Vec<Part>,
    inline: Vec<(String, String, usize)>,
    value: String,
    space: bool,
    breaks: u8,
    pre: Option<(String, String)>,
    web: bool,
    formatted: bool,
    prose: bool,
    pictures: u32,
    bad: bool,
    tags: usize,
    budget: usize,
}
impl Sink {
    fn flush(&mut self) {
        if !self.value.is_empty() {
            if self.breaks > 0 {
                self.value
                    .push_str(if self.breaks > 1 { "\n\n" } else { "\n" })
            } else if self.space {
                self.value.push(' ')
            }
        }
        self.breaks = 0;
        self.space = false;
    }
    fn cut(&mut self) -> Option<()> {
        if !self.inline.is_empty() {
            return None;
        }
        if !self.value.is_empty() {
            self.parts
                .push(Part::new("text", std::mem::take(&mut self.value)))
        }
        self.space = false;
        self.breaks = 0;
        Some(())
    }
    fn block(&mut self, tag: &str, open: bool) -> Option<()> {
        self.cut()?;
        self.web |= !matches!(tag, "p" | "div" | "figure");
        if open {
            let parent = self.stack.last().map(|s| s.0.as_str()).unwrap_or("");
            if self.stack.len() >= 32
                || matches!(parent, "ul" | "ol") != (tag == "li")
                || parent == "p"
                || parent.starts_with('h')
            {
                return None;
            }
            self.stack
                .push((tag.into(), std::mem::take(&mut self.parts)));
        } else {
            let (parent, outer) = self.stack.pop()?;
            if parent != tag {
                return None;
            }
            let children = std::mem::replace(&mut self.parts, outer);
            if tag == "div" || children.is_empty() && matches!(tag, "p" | "figure") {
                self.parts.extend(children);
                return Some(());
            }
            if children.is_empty() {
                return None;
            }
            for child in &children {
                self.budget = self.budget.checked_sub(child.body.len())?;
            }
            self.parts.push(assemble(tag, children)?);
        }
        Some(())
    }
    fn characters(&mut self, s: &str) -> Option<()> {
        if let Some((_, text)) = &mut self.pre {
            text.push_str(s);
            return Some(());
        }
        if self.inline.last().is_some_and(|x| x.0 == "code") {
            self.value.push_str(&s.replace(['\n', '\r'], " "));
            return Some(());
        }
        if self
            .stack
            .last()
            .is_some_and(|x| matches!(x.0.as_str(), "ol" | "ul"))
            && !s.trim().is_empty()
        {
            return None;
        }
        for c in s.chars() {
            if matches!(c, ' ' | '\r' | '\t' | '\n') {
                self.space = true;
                continue;
            }
            self.prose = true;
            self.flush();
            if "\\[]*\x60<$_".contains(c) {
                self.value.push('\\')
            }
            self.value.push(c)
        }
        Some(())
    }
    fn tag(&mut self, t: Tag) -> Option<()> {
        let name = t.name.as_ref();
        let open = t.kind == StartTag;
        self.tags += 1;
        if self.tags > 40000 || self.inline.len() > 64 {
            return None;
        }
        if let Some((lang, text)) = &mut self.pre {
            match (name, open) {
                ("br", true) => text.push('\n'),
                ("pre", false) if self.inline.is_empty() => {
                    let (lang, body) = self.pre.take()?;
                    let text = body.trim_matches('\n');
                    if text.trim().is_empty() {
                        return None;
                    }
                    self.parts.push(Part::listing(lang, text.to_owned()));
                }
                ("code" | "span" | "i" | "em" | "b" | "strong", true) => {
                    if name == "code"
                        && text.is_empty()
                        && let Some(l) = language(&t)
                    {
                        *lang = l
                    }
                    self.inline.push((name.into(), String::new(), 0));
                }
                (_, false) if self.inline.pop()?.0 == name => (),
                _ => return None,
            }
            return Some(());
        }
        if matches!(name, "html" | "body" | "meta" | "span" | "figcaption") {
            return Some(());
        }
        if self.inline.last().is_some_and(|x| x.0 == "code") && (name != "code" || open) {
            return None;
        }
        match name {
            "blockquote" | "ol" | "ul" | "li" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "p"
            | "div" | "figure" => return self.block(name, open),
            "br" if open => self.breaks = (self.breaks + 1).min(2),
            "pre" if open => {
                self.cut()?;
                self.formatted = true;
                self.pre = Some((language(&t).unwrap_or_default(), String::new()));
            }
            "img" if open => {
                self.pictures += 1;
                let url = Url::parse(attr(&t, "src")?).ok()?;
                if url.scheme() != "file" || url.host().is_some() {
                    return None;
                }
                let path = url.to_file_path().ok()?;
                if !picture::supported(&path) || !path.is_file() {
                    return None;
                }
                self.flush();
                self.value
                    .push_str(&picture::image_link(&path, attr(&t, "alt"))?);
            }
            _ if !open => {
                let (parent, close, start) = self.inline.pop()?;
                if parent != name || self.value.len() == start {
                    return None;
                }
                if name == "code" {
                    let code = self.value.split_off(start);
                    self.value.push_str(&inline_code(&code))
                } else {
                    self.value.push_str(&close)
                }
            }
            _ => {
                self.flush();
                self.formatted = true;
                let close = match name {
                    "a" if !self.inline.iter().any(|x| x.0 == "a") => {
                        self.value.push('[');
                        format!("]({})", destination(attr(&t, "href")?)?)
                    }
                    _ => {
                        let mark = match name {
                            "b" | "strong" => "**",
                            "i" | "em" => "*",
                            "del" | "s" | "strike" => "~~",
                            "code" => "",
                            _ => return None,
                        };
                        self.value.push_str(mark);
                        mark.to_owned()
                    }
                };
                self.inline.push((name.to_owned(), close, self.value.len()))
            }
        }
        Some(())
    }
}
impl TokenSink for Sink {
    type Handle = ();
    fn process_token(&mut self, t: Token, _: u64) -> TokenSinkResult<()> {
        if !self.bad {
            self.bad = match t {
                Token::TagToken(t) => self.tag(t).is_none(),
                Token::CharacterTokens(s) => self.characters(&s).is_none(),
                Token::NullCharacterToken => true,
                _ => false,
            };
        }
        TokenSinkResult::Continue
    }
}

fn assemble(tag: &str, children: Vec<Part>) -> Option<Part> {
    let mut s = String::new();
    if matches!(tag, "ul" | "ol") {
        let gap = if children.iter().any(|p| p.loose) {
            "\n\n"
        } else {
            "\n"
        };
        for (i, p) in children.into_iter().enumerate() {
            if p.tag != "li" {
                return None;
            }
            if i > 0 {
                s.push_str(gap)
            }
            let marker = if tag == "ol" {
                format!("{}. ", i + 1)
            } else {
                "- ".to_owned()
            };
            let indent = " ".repeat(marker.len());
            s.push_str(&marker);
            for (j, line) in p.body.split('\n').enumerate() {
                if j != 0 {
                    s.push('\n');
                    if !line.is_empty() {
                        s.push_str(&indent)
                    }
                }
                s.push_str(line);
            }
        }
        return Some(Part::new("list", s));
    }
    let quoted_list = children.len() == 1 && children[0].tag == "list";
    let mut loose = false;
    for part in children {
        if !s.is_empty() {
            if tag == "li" && part.tag == "list" {
                s.push('\n')
            } else {
                s.push_str("\n\n");
                loose = true
            }
        }
        s.push_str(&part.body)
    }
    if tag == "blockquote" {
        return Some(Part::new(
            if quoted_list { "list" } else { tag },
            format!("> {}", s.replace('\n', "\n> ").replace("\n> \n", "\n>\n")),
        ));
    }
    if tag.starts_with('h') {
        s = format!("{} {s}", "#".repeat((tag.as_bytes()[1] - b'0') as usize))
    }
    let mut part = Part::new(tag, s);
    part.loose = loose;
    Some(part)
}
pub(super) fn parse(html: &str, plain: bool) -> Result<Option<Fragment>, ()> {
    if html.len() > 16_000_000 || html.encode_utf16().count() > 4_000_000 {
        return Err(());
    }
    let lower = html.to_ascii_lowercase();
    let open = "<!--startfragment-->";
    let framed = lower
        .find(open)
        .zip(lower.rfind("<!--endfragment-->"))
        .and_then(|(a, b)| html.get(a + open.len()..b));
    let raw = framed.unwrap_or(html);
    let mut input = BufferQueue::default();
    input.push_back(raw.into());
    let mut tokenizer = Tokenizer::new(
        Sink {
            budget: 48_000_000,
            ..Default::default()
        },
        Default::default(),
    );
    let _ = tokenizer.feed(&mut input);
    tokenizer.end();
    let mut tree = tokenizer.sink;
    if tree.bad || !tree.stack.is_empty() || tree.pre.is_some() || tree.cut().is_none() {
        let single = raw.trim().to_ascii_lowercase();
        if single.starts_with("<img ") && single.matches('<').count() == 1 && single.ends_with('>')
        {
            return Ok(None);
        }
        return Err(());
    }
    if tree.parts.is_empty()
        || plain
            && (!tree.web && !tree.formatted && tree.pictures == 0
                || framed.is_none() && (tree.prose || tree.web))
    {
        return Ok(None);
    }
    if !tree.web && tree.parts.iter().any(|p| p.tag == "pre") {
        let mut merged: Vec<Part> = vec![];
        for mut p in tree.parts {
            if let Some((lang, text)) = p.code.take() {
                if let Some((_, prev)) = merged.last_mut().and_then(|p| p.code.as_mut()) {
                    prev.push('\n');
                    prev.push_str(&text)
                } else {
                    p.code = Some((lang, text));
                    merged.push(p)
                }
            } else {
                merged.push(p)
            }
        }
        for p in &mut merged {
            if let Some((lang, text)) = p.code.take() {
                *p = Part::listing(lang, text)
            }
        }
        tree.parts = merged;
    }
    if tree
        .parts
        .iter()
        .map(|p| p.body.encode_utf16().count() + 2)
        .sum::<usize>()
        > 4_000_000
    {
        return Err(());
    }
    Ok(Some(Fragment {
        parts: tree.parts,
        web: tree.web,
    }))
}
