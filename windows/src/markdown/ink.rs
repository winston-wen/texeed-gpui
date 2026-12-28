//! Language highlighting is independent of both the editor buffer and the
//! active theme. Scan a visible block once per document revision.
use super::*;
use crate::palette::themes::Definition;
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Role {
    Keyword,
    Comment,
    Literal,
    Brace,
    Number,
    Field,
}
use self::Role::*;

pub(crate) struct Colors(pub(super) Rc<Ink>);
impl Global for Colors {}
pub(super) struct Ink([Hsla; 6]);

fn light(c: Rgba) -> f32 {
    let linear = |n: f32| {
        let v = (n * 255.).round() / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.05 + 0.2126 * linear(c.r) + 0.7152 * linear(c.g) + 0.0722 * linear(c.b)
}
fn contrast(c: Rgba, bg: f32) -> f32 {
    let fg = bg + (light(c) - bg) * c.a;
    (fg / bg).max(bg / fg)
}
fn readable(color: Hsla, plain: Hsla, bg: f32) -> Hsla {
    let start = color.to_rgb();
    if contrast(start, bg) >= 4.5 {
        return color;
    }
    let mut end = plain.to_rgb();
    if contrast(end, bg) < 4.5 {
        end = rgb(if bg > 0.23 { 0 } else { 0xffffff });
    }
    for step in 1..=64 {
        let blend = |x: f32, y: f32| x + (y - x) * step as f32 / 64.;
        let c = Rgba {
            r: blend(start.r, end.r),
            g: blend(start.g, end.g),
            b: blend(start.b, end.b),
            a: blend(start.a, end.a),
        };
        if contrast(c, bg) >= 4.5 {
            return c.into();
        }
    }
    end.into()
}
impl Colors {
    pub(crate) fn new(def: &Definition) -> Self {
        let plain = def.colors["EditorForeground"];
        let bg = light(def.colors["ChatQuestionBackground"].to_rgb());
        Self(Rc::new(Ink([
            "SyntaxCommand",
            "SyntaxComment",
            "SyntaxMath",
            "SyntaxBrace",
            "SyntaxNumber",
            "SyntaxField",
        ]
        .map(|name| readable(def.colors[name], plain, bg)))))
    }
}
type Runs = Vec<(Range<usize>, Role)>;
#[derive(Default, Debug)]
pub(super) struct Cache(RefCell<HashMap<usize, Vec<Runs>>>);
impl Cache {
    pub(super) fn paint(
        &self,
        doc: &Document,
        source: &str,
        offset: usize,
        map: &[usize],
        ink: &Ink,
        styles: &mut Vec<(Range<usize>, HighlightStyle)>,
    ) {
        let n = doc.line_at(offset);
        let Some(Block::Code(rows)) = doc.block(n) else {
            return;
        };
        if n <= rows.start || n + 1 >= rows.end {
            return;
        }
        let mut cache = self.0.borrow_mut();
        let lines = cache.entry(rows.start).or_insert_with(|| {
            let Some(language) = doc
                .body(source, offset)
                .and_then(|b| Language::get(b.language))
            else {
                return vec![];
            };
            let mut scanner = Scanner {
                language,
                span: None,
            };
            doc.lines[rows.start + 1..rows.end - 1]
                .iter()
                .map(|r| scanner.row(&source[r.clone()]))
                .collect()
        });
        if let Some(runs) = lines.get(n - rows.start - 1) {
            let index = |j: usize| map.partition_point(|&v| v < offset + j);
            styles.extend(runs.iter().map(|(r, role)| {
                (
                    index(r.start)..index(r.end),
                    HighlightStyle {
                        color: Some(ink.0[*role as usize]),
                        ..Default::default()
                    },
                )
            }));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Language {
    C,
    Js,
    Go,
    Rust,
    Shell,
    Asm,
    Python,
    Sql,
    Json,
    Xml,
    Css,
    Tex,
    Yaml,
}
impl Language {
    fn get(lang: &str) -> Option<Self> {
        use Language::*;
        Some(match lang.to_ascii_lowercase().as_str() {
            "c" | "c++" | "cpp" | "cc" | "h" | "hpp" | "cs" | "csharp" | "c#" | "java" | "kt"
            | "kotlin" | "swift" => C,
            "js" | "jsx" | "javascript" | "ts" | "tsx" | "typescript" => Js,
            "go" | "golang" => Go,
            "rs" | "rust" => Rust,
            "sh" | "bash" | "shell" | "zsh" | "ps1" | "powershell" => Shell,
            "asm" | "nasm" => Asm,
            "py" | "python" | "python3" => Python,
            "sql" => Sql,
            "json" | "jsonc" => Json,
            "xml" | "html" | "xaml" | "svg" => Xml,
            "css" | "scss" | "less" => Css,
            "tex" | "latex" => Tex,
            "yaml" | "yml" | "toml" => Yaml,
            _ => return None,
        })
    }
    fn comment(self) -> &'static str {
        use Language::*;
        match self {
            Python | Yaml | Shell => "#",
            Sql => "--",
            Asm => ";",
            Tex => "%",
            Xml => "",
            _ => "//",
        }
    }
    fn keywords(self) -> &'static str {
        use Language::*;
        match self {
            Rust => {
                "as async await break const continue crate dyn else enum extern fn for if impl in let loop match mod move mut pub ref return self static struct super trait type unsafe use where while yield"
            }
            Go => {
                "break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var"
            }
            Js => {
                "abstract as async await break case catch class const continue declare default delete do else enum export extends finally for from function get if implements import in instanceof interface keyof let namespace new of private protected public readonly return satisfies set static super switch this throw try type typeof var while yield"
            }
            Shell => {
                "alias break case cd continue declare do done echo elif else esac eval exec exit export fi for function if in local printf read return set shift source then trap unset until while param foreach where"
            }
            Asm => {
                "section global extern align bits org db dw dd dq rb resb resw resd resq equ adc add and call cmp dec div idiv imul inc ja jae jb jbe je jg jge jl jle jmp jne jnz jz lea mov movsx movzx mul neg nop not or pop push ret rol ror sar sbb shl shr sub test xor"
            }
            Python => {
                "as assert async await break class continue def del elif else except finally for from global if import in is lambda nonlocal not or and pass raise return try while with yield print"
            }
            Sql => {
                "select from join where group order by having limit offset and or not like into insert delete update create table view as distinct begin end case when then else union values drop alter inner outer on left right null"
            }
            C => {
                "abstract auto break case catch class const constexpr continue default delete do else enum extends extern false final finally for foreach friend goto if implements import interface namespace new operator override package private protected public return sizeof static struct switch template this throw try typedef typename union using virtual volatile while yield"
            }
            _ => "",
        }
    }
}
struct Scanner {
    language: Language,
    span: Option<(&'static str, Role)>,
}
static TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r###"<!--|/\*|//|--|r#"|"""|'''|"(?:[^"\\]|\\.)*"|'(?:[^'\\]|\\.)*'|["'\x60#%;]|\$[\w?@*#!]+|\\[a-zA-Z]+|[0-9][\w.]*|[\p{L}_][\w]*|[()\[\]{}<>:=]"###).unwrap()
});
static REGISTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(?:[er]?[abcd]x|[abcd][lh]|[er]?(?:[ds]i|[sb]p)|r(?:[89]|1[0-5])[bwd]?|[xyz]mm\d+)$",
    )
    .unwrap()
});

impl Scanner {
    fn row(&mut self, row: &str) -> Runs {
        use Language::*;
        let lang = self.language;
        let mut runs = vec![];
        let mut i = 0;
        while i < row.len() {
            let origin = i;
            if self.span.is_none() {
                let Some(m) = TOKEN.find_at(row, i) else {
                    break;
                };
                let s = m.as_str();
                i = m.end();
                if s == lang.comment()
                    && (lang != Shell
                        || row[..m.start()].ends_with(char::is_whitespace)
                        || m.start() == 0)
                {
                    runs.push((m.start()..row.len(), Comment));
                    break;
                }
                let open = match s {
                    "/*" if lang.comment() == "//" || lang == Sql => Some(("*/", Comment)),
                    "<!--" if lang == Xml => Some(("-->", Comment)),
                    "r#\"" if lang == Rust => Some(("\"#", Literal)),
                    "\x60" if matches!(lang, Go | Js | Sql | Shell) => Some(("\x60", Literal)),
                    "\"\"\"" if lang == Python => Some(("\"\"\"", Literal)),
                    "'''" if lang == Python => Some(("'''", Literal)),
                    _ => None,
                };
                if open.is_none() {
                    let role = if s.starts_with(['"', '\'']) {
                        if s.len() == 1 && !(lang == Rust && s == "'") {
                            i = row.len()
                        }
                        Literal
                    } else if s.starts_with(|c: char| c.is_ascii_digit())
                        || matches!(
                            s,
                            "true"
                                | "false"
                                | "null"
                                | "nil"
                                | "True"
                                | "False"
                                | "None"
                                | "undefined"
                        )
                    {
                        Number
                    } else if lang == Tex && s.starts_with('\\') {
                        Keyword
                    } else if s.starts_with('$') || lang == Asm && REGISTER.is_match(s) {
                        Field
                    } else if matches!(s, "(" | ")" | "[" | "]" | "{" | "}" | "<" | ">" | ":" | "=")
                    {
                        Brace
                    } else if lang.keywords().split_ascii_whitespace().any(|k| {
                        if matches!(lang, Sql | Asm) {
                            k.eq_ignore_ascii_case(s)
                        } else {
                            k == s
                        }
                    }) {
                        Keyword
                    } else if matches!(
                        s,
                        "bool"
                            | "int"
                            | "unsigned"
                            | "float"
                            | "double"
                            | "void"
                            | "byte"
                            | "char"
                            | "long"
                            | "string"
                            | "String"
                            | "Vec"
                            | "str"
                            | "any"
                            | "boolean"
                            | "number"
                            | "usize"
                            | "u32"
                            | "i32"
                            | "f32"
                            | "f64"
                            | "Option"
                            | "Result"
                    ) || row[i..].starts_with(['(', '!'])
                        || lang == Xml
                        || row[i..].starts_with(':') && lang == Yaml
                    {
                        Field
                    } else {
                        continue;
                    };
                    runs.push((m.start()..i, role));
                    continue;
                }
                self.span = open;
                let end = self.consume(row, i, &mut runs, m.start());
                i = end;
            } else {
                i = self.consume(row, i, &mut runs, origin);
            }
        }
        runs
    }
    fn consume(&mut self, row: &str, from: usize, runs: &mut Runs, start: usize) -> usize {
        let (term, role) = self.span.unwrap();
        let end = if let Some(pos) = row[from..].find(term) {
            self.span = None;
            from + pos + term.len()
        } else {
            row.len()
        };
        runs.push((start..end, role));
        end
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn two_builtin_themes_and_nine_grammars() {
        use crate::palette::themes;
        for id in [crate::palette::DARK, crate::palette::LIGHT] {
            let def = themes::builtin(id);
            let colors = Colors::new(&def);
            let bg = light(def.colors["ChatQuestionBackground"].to_rgb());
            for c in colors.0.0 {
                assert!(contrast(c.to_rgb(), bg) >= 4.5, "{id} {c:?}");
            }
            assert_eq!(colors.0.0[Literal as usize], def.colors["SyntaxMath"]);
        }
        for (lang, s) in [
            ("ts", "const s: string = \x60中文\x60 // 说明"),
            ("go", "var s = \x60中文\x60 // 说明"),
            ("rust", "let s = r#\"中文\"# // 说明"),
            ("sh", "echo \"中文\" # 说明"),
            ("csharp", "string s = \"中文\"; // 说明"),
            ("cpp", "const char* s = \"中文\"; // 说明"),
            ("py", "print(\"中文\") # 说明"),
            ("sql", "SELECT '中文' -- 说明"),
            ("asm", "MOV eax, \"中文\" ; 说明"),
        ] {
            let mut scanner = Scanner {
                language: Language::get(lang).unwrap(),
                span: None,
            };
            let runs = scanner.row(s);
            let role = |at| runs.iter().find_map(|(r, k)| r.contains(&at).then_some(*k));
            assert_eq!(role(s.find('中').unwrap()), Some(Literal), "{lang}");
            assert_eq!(role(s.find('说').unwrap()), Some(Comment), "{lang}");
            assert!(matches!(role(0), Some(Keyword | Field)), "{lang}");
        }
    }
    #[::core::prelude::v1::test]
    fn multiline_state_does_not_consume_a_later_block() {
        let mut lex = Scanner {
            language: Language::Js,
            span: None,
        };
        assert_eq!(lex.row("/* open"), [(0..7, Comment)]);
        assert_eq!(
            lex.row("*/ let s = \x60x"),
            [
                (0..2, Comment),
                (3..6, Keyword),
                (9..10, Brace),
                (11..13, Literal)
            ]
        );
        assert_eq!(lex.row("//\x60"), [(0..3, Literal)]);
    }
}
