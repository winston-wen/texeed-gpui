//! Record positions inside the original TeX box. Splitting the input and
//! typesetting the pieces separately would lose operator spacing and scripts.
use std::{collections::HashSet, fmt::Write, sync::LazyLock};
static OPS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    include_str!("../../assets/math-operators.txt")
        .split_ascii_whitespace()
        .collect()
});
pub const PREAMBLE: &str =
    r"\def\texeedbreak#1{\pdfsavepos\write16{TEXEED-BREAK-#1: \the\pdflastxpos}}";

fn token<'a>(s: &mut &'a str) -> &'a str {
    *s = s.trim_start();
    let Some(ch) = s.chars().next() else {
        return "";
    };
    let mut n = ch.len_utf8();
    if ch == '\\' {
        let len = s[1..].bytes().take_while(u8::is_ascii_alphabetic).count();
        n += if len == 0 {
            s[1..].chars().next().map_or(0, char::len_utf8)
        } else {
            len
        };
    }
    let (word, rest) = s.split_at(n);
    *s = rest;
    word
}
fn skip(s: &mut &str) {
    if token(s) != "{" {
        return;
    }
    let mut depth = 1;
    while depth != 0 && !s.is_empty() {
        match token(s) {
            "{" => depth += 1,
            "}" => depth -= 1,
            "%" => *s = s.trim_start_matches(|c| !matches!(c, '\r' | '\n')),
            _ => (),
        }
    }
}
fn positions(source: &str) -> Vec<usize> {
    if source.len() < 6 {
        return vec![];
    }
    let mut s = source;
    let mut operand = false;
    let mut cuts = Vec::new();
    let mut depth = 0;
    let mut bar = false;
    while !s.trim().is_empty() {
        let t = token(&mut s);
        match t {
            "%" => {
                s = s.trim_start_matches(|c| !matches!(c, '\r' | '\n'));
                continue;
            }
            "{" | "(" | "[" | r"\{" | r"\begin" | r"\lbrace" | r"\langle" | r"\lvert"
            | r"\lVert" | r"\lfloor" | r"\lceil" => {
                depth += 1;
                continue;
            }
            "}" | ")" | "]" | r"\}" | r"\end" | r"\rbrace" | r"\rangle" | r"\rvert" | r"\rVert"
            | r"\rfloor" | r"\rceil" => {
                depth -= 1;
                operand = true;
                continue;
            }
            r"\left" | r"\right" | r"\middle" => {
                if t == r"\left" {
                    depth += 1
                }
                if t == r"\right" {
                    depth -= 1;
                    operand = true
                }
                token(&mut s);
                continue;
            }
            r"\over" | r"\atop" | r"\choose" | r"\brack" | r"\brace" | r"\root" => return vec![],
            _ if depth != 0 => continue,
            "|" | r"\vert" | r"\Vert" | r"\|" => {
                bar = !bar;
                operand = !bar;
                continue;
            }
            _ if bar => continue,
            "_" | "^" => {
                skip(&mut s);
                continue;
            }
            r"\nobreak"
            | r"\not"
            | r"\displaystyle"
            | r"\textstyle"
            | r"\scriptstyle"
            | r"\scriptscriptstyle"
            | r"\,"
            | r"\;"
            | r"\:"
            | r"\!"
            | r"\ "
            | r"\quad"
            | r"\qquad"
            | r"\enspace"
            | r"\thinspace" => continue,
            _ => (),
        }
        let command = t.strip_prefix('\\').unwrap_or("");
        let args = match command {
            "frac" | "dfrac" | "tfrac" | "binom" | "dbinom" | "tbinom" | "overset" | "underset"
            | "stackrel" | "cfrac" => 2,
            "genfrac" => 6,
            "sqrt" | "mathbb" | "mathcal" | "mathfrak" | "mathrm" | "mathbf" | "mathsf"
            | "mathtt" | "mathit" | "mathnormal" | "boldsymbol" | "pmb" | "hat" | "widehat"
            | "bar" | "overline" | "underline" | "vec" | "dot" | "ddot" | "tilde" | "widetilde"
            | "breve" | "check" | "acute" | "grave" | "boxed" | "pmod" => 1,
            _ => 0,
        };
        if matches!(command, "sqrt" | "cfrac") && s.trim_start().starts_with('[') {
            token(&mut s);
            while !s.trim_start().starts_with(']') {
                if s.is_empty() {
                    return vec![];
                }
                skip(&mut s)
            }
            token(&mut s);
        }
        for _ in 0..args {
            skip(&mut s)
        }
        if matches!(t, "=" | "<" | ">" | "+" | "-" | "/" | "*" | ",")
            || OPS.contains(command)
            || command == "allowbreak"
        {
            let rest = s.trim_start();
            if operand
                && !rest.is_empty()
                && !rest.starts_with(['^', '_', '\'', '=', '>', '<'])
                && !rest.starts_with(r"\nobreak")
            {
                cuts.push(source.len() - s.len());
                if cuts.len() >= 128 {
                    return cuts;
                }
            }
            operand = false;
        } else {
            operand = true;
        }
    }
    if depth == 0 && !bar { cuts } else { vec![] }
}
pub fn mark(source: &str, page: usize) -> (String, Vec<usize>) {
    let points = positions(source);
    if points.is_empty() {
        return (source.to_owned(), points);
    }
    let mut out = format!(r"\texeedbreak{{{page}-0}}");
    let mut copied = 0;
    for (n, &pos) in points.iter().enumerate() {
        out.push_str(&source[copied..pos]);
        write!(out, r"\texeedbreak{{{page}-{}}}", n + 1).unwrap();
        copied = pos
    }
    out.push_str(&source[copied..]);
    (out, points)
}
fn outlines(group: &usvg::Group, ranges: &mut Vec<(f32, f32)>) {
    for n in group.children() {
        if let usvg::Node::Group(g) = n {
            outlines(g, ranges)
        } else {
            let rect = n.abs_stroke_bounding_box();
            ranges.push((rect.left(), rect.right()))
        }
    }
}
pub fn edges(
    svg: &str,
    page: usize,
    log: &str,
    offsets: &[usize],
    left: f32,
    width: f32,
) -> Vec<(usize, f32)> {
    const EM: f32 = 10. * 72. / 72.27;
    if offsets.is_empty() || width < 6. * EM {
        return vec![];
    }
    let prefix = format!("TEXEED-BREAK-{page}-");
    let x = log
        .lines()
        .filter_map(|line| {
            line.strip_prefix(&prefix)?
                .split_once(": ")?
                .1
                .trim()
                .parse::<i64>()
                .ok()
        })
        .collect::<Vec<_>>();
    if x.len() != offsets.len() + 1 {
        return vec![];
    }
    let Ok(tree) = usvg::Tree::from_str(svg, &Default::default()) else {
        return vec![];
    };
    let mut ink = vec![];
    outlines(tree.root(), &mut ink);
    ink.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut bounds = ink.into_iter().peekable();
    let mut right = 0f32;
    let mut prev = 0.;
    let mut cuts = vec![];
    for (&offset, &at) in offsets.iter().zip(&x[1..]) {
        let point = (at - x[0]) as f32 * EM / 655360. - left;
        if point <= prev || point >= width {
            continue;
        }
        while let Some((_, end)) = bounds.next_if(|&(start, _)| start < point) {
            right = right.max(end)
        }
        let edge = point.max(right);
        if edge < width && bounds.peek().is_none_or(|&(next, _)| edge <= next) {
            cuts.push((offset, edge / EM));
            prev = edge;
        }
    }
    cuts
}
// Word motion also counts relation signs inside parentheses, but ignores
// command arguments, scripts, and punctuation without binary spacing.
pub fn spaced(source: &str) -> usize {
    let mut s = source;
    let mut count = 0;
    let mut operand = false;
    while !s.is_empty() {
        let t = token(&mut s);
        match t {
            "%" => {
                s = s.trim_start_matches(|c| !matches!(c, '\r' | '\n'));
                continue;
            }
            "{" => {
                s = &source[source.len() - s.len() - 1..];
                skip(&mut s);
                operand = true;
                continue;
            }
            "^" | "_" | r"\left" | r"\right" | r"\middle" => {
                skip(&mut s);
                continue;
            }
            "," | "/" => {
                operand = false;
                continue;
            }
            _ => (),
        }
        if matches!(t, "=" | "<" | ">" | "+" | "-" | "*")
            || t.strip_prefix('\\').is_some_and(|k| OPS.contains(k))
        {
            if operand
                && !s.trim().is_empty()
                && !s.trim_start().starts_with(['^', '_', '\'', '=', '>', '<'])
                && !s.trim_start().starts_with(r"\nobreak")
            {
                count += 1
            }
            operand = false
        } else {
            operand = true
        }
    }
    count
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_top_level() {
        for (src, count) in [
            (r"a=b+\frac{x+y}{a-b}-(p+q)", 3),
            (r"\left|x+y\right|+z_i^{a+b}", 1),
            (r"x+\sqrt[1+2]{a+b}\cdot y", 2),
            (r"y=\frac12+\alpha", 2),
            (r"x+\nobreak y+(-1)", 1),
            (r"\begin{matrix}x+y\end{matrix}+b", 1),
        ] {
            assert_eq!(positions(src).len(), count, "{src}")
        }
    }
}
