//! Restricted heading text for the background catalog. No TeX expansion.
use super::group;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub underline: bool,
    pub math: bool,
}
#[derive(Debug)]
pub struct Span {
    pub style: Style,
    pub value: String,
}
#[derive(Default, Debug)]
pub struct Title(Vec<Span>);

fn argument<'a>(s: &mut &'a str) -> &'a str {
    *s = s.trim_start();
    if let Some(value) = group(s, '{', '}') {
        return value;
    }
    let start = *s;
    if let Some(rest) = s.strip_prefix('\\') {
        *s = rest;
        super::name(s);
    } else if let Some(c) = s.chars().next() {
        *s = &s[c.len_utf8()..];
    }
    &start[..start.len() - s.len()]
}
fn formula<'a>(s: &mut &'a str, end: &str) -> &'a str {
    let initial = *s;
    let mut escape = false;
    for (at, c) in initial.char_indices() {
        if !escape && initial[at..].starts_with(end) {
            *s = &initial[at + end.len()..];
            return &initial[..at];
        }
        escape = c == '\\' && !escape;
    }
    *s = "";
    initial
}
impl Title {
    pub fn parse(source: &str) -> (String, Option<Arc<[Span]>>) {
        let mut title = Self::default();
        let truncated = source.char_indices().nth(8192);
        let normal = Style::default();
        title.read(
            &source[..truncated.map_or(source.len(), |v| v.0)],
            normal,
            0,
        );
        if truncated.is_some() {
            title.push(normal, "…");
        }
        let plain = title
            .0
            .iter()
            .map(|s| s.value.as_str())
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let rich = title.0.iter().any(|s| s.style != normal);
        (plain, rich.then(|| title.0.into()))
    }
    fn push(&mut self, style: Style, text: &str) {
        if text.is_empty() {
            return;
        }
        if !style.math
            && let Some(last) = self.0.last_mut()
            && last.style == style
        {
            last.value.push_str(text);
        } else {
            self.0.push(Span {
                style,
                value: text.to_owned(),
            });
        }
    }
    fn read(&mut self, mut s: &str, style: Style, depth: u8) {
        if depth > 32 {
            self.push(style, s);
            return;
        }
        while let Some(c) = s.chars().next() {
            let initial = s;
            s = &s[c.len_utf8()..];
            let math = Style {
                math: true,
                ..style
            };
            match c {
                '{' => {
                    let mut tail = initial;
                    if let Some(body) = group(&mut tail, '{', '}') {
                        self.read(body, style, depth + 1);
                        s = tail;
                    } else {
                        self.push(style, "{");
                        self.read(s, style, depth + 1);
                        return;
                    }
                }
                '$' => {
                    let end = if let Some(rest) = s.strip_prefix('$') {
                        s = rest;
                        "$$"
                    } else {
                        "$"
                    };
                    self.push(math, formula(&mut s, end));
                }
                '~' | '\r' | '\n' | '\t' => self.push(style, " "),
                '\\' => {
                    let len = s.bytes().take_while(u8::is_ascii_alphabetic).count();
                    let cmd = &s[..if len == 0 {
                        s.chars().next().map_or(0, char::len_utf8)
                    } else {
                        len
                    }];
                    s = &s[cmd.len()..];
                    if cmd == "(" || cmd == "[" {
                        self.push(
                            math,
                            formula(&mut s, if cmd == "(" { r"\)" } else { r"\]" }),
                        );
                        continue;
                    }
                    if len > 0 {
                        s = s.trim_start();
                    }
                    if let Some(value) = symbol(cmd) {
                        self.push(style, value);
                        continue;
                    }
                    let mut inner = style;
                    match cmd {
                        "protect" | "left" | "right" | "limits" | "nolimits" | ")" | "]" => {
                            continue;
                        }
                        "label" | "index" | "footnote" | "thanks" => {
                            argument(&mut s);
                            continue;
                        }
                        "textcolor" | "colorbox" | "href" => {
                            argument(&mut s);
                        }
                        "texorpdfstring" => {
                            self.read(argument(&mut s), style, depth + 1);
                            argument(&mut s);
                            continue;
                        }
                        "textbf" | "mathbf" | "boldsymbol" => inner.bold = true,
                        "textit" | "mathit" | "emph" | "mathcal" | "mathscr" => inner.italic = true,
                        "texttt" | "mathtt" => inner.mono = true,
                        "underline" => inner.underline = true,
                        "textrm" | "mathrm" | "text" | "operatorname" | "mbox" | "textsf"
                        | "mathsf" => {}
                        "frac" | "dfrac" | "tfrac" | "binom" | "sqrt" | "hat" | "tilde" | "vec"
                        | "dot" | "ddot" | "overline" | "bar" | "mathbb" => {
                            if cmd == "sqrt" {
                                group(&mut s, '[', ']');
                            }
                            argument(&mut s);
                            if matches!(cmd, "frac" | "dfrac" | "tfrac" | "binom") {
                                argument(&mut s);
                            }
                            self.push(math, &initial[..initial.len() - s.len()]);
                            continue;
                        }
                        _ => {
                            self.push(style, "\\");
                            self.push(style, cmd);
                            continue;
                        }
                    }
                    self.read(argument(&mut s), inner, depth + 1);
                }
                _ => self.push(style, &initial[..c.len_utf8()]),
            }
        }
    }
}

#[test]
fn outline_preserves_delimiters_and_literal_commands() {
    let (plain, runs) = Title::parse(
        r"结论 \textbf{A \emph{B}} \label{drop}\texorpdfstring{甲}{乙} \alpha \$ \unknown \(x_i^2\) \[\frac{1}{2}\] $$a+b$$",
    );
    assert_eq!(plain, r"结论 A B 甲 α$ \unknownx_i^2 \frac{1}{2} a+b");
    let runs = runs.unwrap();
    assert!(
        runs.iter()
            .any(|s| s.style.bold && s.style.italic && s.value == "B")
    );
    assert_eq!(runs.iter().filter(|s| s.style.math).count(), 3);
    assert_eq!(Title::parse(r"X \href{url}{正文}\thanks{甲}").0, "X 正文");
    assert_eq!(Title::parse(&"{".repeat(9000)).0.chars().count(), 8193);
}

fn symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "log" => "log ",
        "ln" => "ln ",
        "exp" => "exp ",
        "sin" => "sin ",
        "cos" => "cos ",
        "tan" => "tan ",
        "cot" => "cot ",
        "lim" => "lim ",
        "max" => "max ",
        "min" => "min ",
        "Pr" => "Pr ",
        "det" => "det ",
        "gcd" => "gcd ",
        "bmod" => " mod ",
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" => "ε",
        "varepsilon" => "ϵ",
        "theta" => "θ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" => "π",
        "rho" => "ρ",
        "sigma" => "σ",
        "tau" => "τ",
        "phi" => "φ",
        "varphi" => "ϕ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "oint" => "∮",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "times" => "×",
        "cdot" => "·",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "pm" => "±",
        "mp" => "∓",
        "le" => "≤",
        "leq" => "≤",
        "ge" => "≥",
        "geq" => "≥",
        "ne" => "≠",
        "neq" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "in" => "∈",
        "notin" => "∉",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "cup" => "∪",
        "cap" => "∩",
        "emptyset" => "∅",
        "forall" => "∀",
        "exists" => "∃",
        "neg" => "¬",
        "land" => "∧",
        "lor" => "∨",
        "to" => "→",
        "rightarrow" => "→",
        "leftarrow" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" => "⇒",
        "Leftarrow" => "⇐",
        "iff" => "⇔",
        "mapsto" => "↦",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "vert" => "|",
        "Vert" => "‖",
        "ldots" => "…",
        "dots" => "…",
        "cdots" => "⋯",
        "vdots" => "⋮",
        "ddots" => "⋱",
        "ell" => "ℓ",
        "hbar" => "ℏ",
        "LaTeX" => "LaTeX",
        "TeX" => "TeX",
        "textendash" => "–",
        "textemdash" => "—",
        "textbackslash" => "\\",
        "quad" => "  ",
        "qquad" => "    ",
        "enspace" => " ",
        "space" => " ",
        "ldotp" => ".",
        "%" => "%",
        "&" => "&",
        "_" => "_",
        "#" => "#",
        "$" => "$",
        "{" => "{",
        "}" => "}",
        "\\" => " ",
        "," => " ",
        ";" => " ",
        ":" => " ",
        "!" => "",
        " " => " ",
        _ => return None,
    })
}
