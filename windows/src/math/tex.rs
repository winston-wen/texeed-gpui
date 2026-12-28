//! Typeset only validated mathematical notation in an isolated, disposable directory.
//! A batch shares the cost of loading the format but each box is an independent page.
use crate::{
    engine::Tools,
    typeset::{StopSignal, execute_until},
};
use anyhow::{Context, Result, ensure};
use regex::Regex;
use std::{
    collections::HashSet,
    fmt::Write,
    fs,
    process::Command,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

static COMMANDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    include_str!("../../assets/math-commands.txt")
        .split_ascii_whitespace()
        .collect()
});
const ENVIRONMENTS: &str = "aligned alignedat gathered split cases matrix pmatrix bmatrix Bmatrix vmatrix Vmatrix smallmatrix array";
fn validate(source: &str) -> Result<()> {
    ensure!(
        !source.trim().is_empty()
            && source.encode_utf16().count() <= 16384
            && !source.contains("^^"),
        "公式为空、过长或含有不支持的控制序列"
    );
    let mut chars = source.chars().peekable();
    let mut depth = 0;
    let mut environments = Vec::new();
    while let Some(c) = chars.next() {
        match c {
            '%' => {
                chars.by_ref().find(|c| matches!(c, '\n' | '\r'));
            }
            '{' => {
                depth += 1;
                ensure!(depth <= 64, "公式嵌套过深");
            }
            '}' => {
                depth -= 1;
                ensure!(depth >= 0, "花括号不匹配");
            }
            '\\' => {
                let first = chars.next().context("公式尚未完整")?;
                if !first.is_ascii_alphabetic() {
                    ensure!(r"\{}%_#&$ ,;:!|/".contains(first), "不支持的数学控制符");
                    continue;
                }
                let mut word = first.to_string();
                while let Some(c) = chars.next_if(char::is_ascii_alphabetic) {
                    word.push(c)
                }
                ensure!(
                    COMMANDS.contains(word.as_str()),
                    "不支持的数学命令 \\{word}"
                );
                if matches!(word.as_str(), "begin" | "end") {
                    while chars.next_if(|c| c.is_ascii_whitespace()).is_some() {}
                    ensure!(chars.next() == Some('{'), "需要数学环境名");
                    let mut name = String::new();
                    while let Some(c) = chars.next_if(char::is_ascii_alphabetic) {
                        name.push(c)
                    }
                    ensure!(
                        chars.next() == Some('}')
                            && ENVIRONMENTS.split_whitespace().any(|e| e == name),
                        "仅支持数学环境"
                    );
                    if word == "begin" {
                        ensure!(environments.len() < 64, "数学环境嵌套过深");
                        environments.push((name, depth));
                    } else {
                        ensure!(environments.pop() == Some((name, depth)), "数学环境不匹配");
                    }
                }
            }
            _ => ensure!(
                !matches!(c, '$' | '#') && (!c.is_control() || matches!(c, '\r' | '\n' | '\t')),
                "不支持的公式定界符或控制字符"
            ),
        }
    }
    ensure!(
        depth == 0 && environments.is_empty(),
        "花括号或数学环境不匹配"
    );
    Ok(())
}

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
pub struct Formula {
    pub source: String,
    pub display: bool,
}
#[derive(PartialEq, Eq, Clone, Copy)]
pub struct Format {
    cjk: bool,
    unicode: bool,
}
impl Formula {
    pub fn format(&self) -> Format {
        static BLACKBOARD: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\\mathbb\s*(?:\{[^{}]*[a-z0-9][^{}]*\}|[a-z0-9])").unwrap()
        });
        let cjk = self
            .source
            .chars()
            .any(|c| matches!(c as u32,0x2e80..=0xd7af|0xf900..=0xfaff|0x20000..=0x323af));
        let unicode = BLACKBOARD.is_match(&self.source)
            || self
                .source
                .chars()
                .any(|c| matches!(c as u32,0x370..=0x3ff|0x2190..=0x22ff|0x1d400..=0x1d7ff));
        Format { cjk, unicode }
    }
}
#[derive(Clone, Debug)]
pub struct Asset {
    pub svg: Arc<[u8]>,
    // TeX dimensions expressed in em of the 10pt standalone article.
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    pub cuts: Arc<[(usize, f32)]>,
}
impl Asset {
    fn parse(
        svg: String,
        metrics: [f32; 3],
        page: usize,
        log: &str,
        offsets: &[usize],
    ) -> Result<Self> {
        static VIEW: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"viewBox=['"]([^'"]+)['"]"#).unwrap());
        let capture = VIEW.captures(&svg).context("缺少公式图形尺寸")?;
        let [x, y, w, h]: [f32; 4] = capture[1]
            .split_ascii_whitespace()
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()?
            .try_into()
            .ok()
            .context("无效公式尺寸")?;
        let [width, ascent, depth] = metrics;
        let bp = 72. / 72.27;
        let left = x.min(0.);
        let top = y.min(0.);
        let width = (width * bp).max(x + w) - left;
        let height = ((ascent + depth) * bp).max(y + h) - top;
        let baseline = ascent * bp - top;
        ensure!(
            w > 0.
                && h > 0.
                && width <= 50000.
                && height <= 10000.
                && (0.0..=height).contains(&baseline),
            "无效公式范围"
        );
        // Include TeX's positive side bearings without trimming overhanging glyphs.
        let end = svg.find("<svg").context("无效 SVG")?;
        let body = svg[end..].find('>').context("无效 SVG 根元素")? + end;
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{width}" height="{height}" viewBox="{left} {top} {width} {height}"{}"#,
            &svg[body..]
        );
        let em = bp * 10.;
        Ok(Self {
            cuts: super::breaks::edges(&svg, page, log, offsets, left, width).into(),
            svg: svg.into_bytes().into(),
            width: width / em,
            height: height / em,
            baseline: baseline / em,
        })
    }
}

const CJK: &str = r"\usepackage[CJKmath=true]{xeCJK}
\newcommand{\texeedcjkfont}[1]{\setCJKmainfont{#1}\setCJKsansfont{#1}\setCJKmonofont{#1}}
\IfFontExistsTF{Source Han Serif SC}{\texeedcjkfont{Source Han Serif SC}}{%
\IfFontExistsTF{Noto Serif CJK SC}{\texeedcjkfont{Noto Serif CJK SC}}{%
\IfFontExistsTF{SimSun}{\texeedcjkfont{SimSun}}{\texeedcjkfont{FandolSong-Regular.otf}}}}
";

pub fn compile(batch: &[Formula]) -> Result<Vec<Asset>> {
    let format = batch.first().context("需要公式")?.format();
    let xe = format.unicode || format.cjk;
    let mut doc = String::from("\\documentclass{article}\n\\usepackage{amsmath,amssymb}\n");
    if format.cjk {
        doc.push_str(CJK)
    }
    if format.unicode {
        doc.push_str("\\usepackage{unicode-math}\n\\setmathfont{Latin Modern Math}\n")
    }
    doc.push_str("\\tracinglostchars=2\n\\pagestyle{empty}\n\\begin{document}\n");
    doc.push_str(super::breaks::PREAMBLE);
    doc.push('\n');
    let mut offsets = vec![];
    for (index, f) in batch.iter().enumerate() {
        validate(&f.source)?;
        ensure!(f.format() == format, "公式需要不同的排版环境");
        let (marked, points) = if f.display {
            (f.source.clone(), vec![])
        } else {
            super::breaks::mark(&f.source, index + 1)
        };
        offsets.push(points);
        let style = if f.display {
            "displaystyle"
        } else {
            "textstyle"
        };
        writeln!(
            doc,
            r"\begingroup
\setbox0=\hbox{{$\{style}
{}
$}}
\typeout{{TEXEED-METRICS-{}: \the\wd0,\the\ht0,\the\dp0}}
\shipout\box0
\endgroup",
            marked,
            index + 1
        )?;
    }
    doc.push_str("\\end{document}\n");
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    fs::write(dir.join("formula.tex"), doc)?;
    let tools = Tools::detect();
    let start = Instant::now();
    let run = |name: &str, args: &[&str]| -> Result<String> {
        let exe = tools
            .find(name)
            .with_context(|| format!("未找到 {name}，请安装 TeX Live 或 MiKTeX"))?;
        let mut cmd = Command::new(&exe);
        cmd.current_dir(dir)
            .env("openin_any", "p")
            .env("openout_any", "p")
            .env("shell_escape", "f")
            .env("TEXINPUTS", "")
            .env("TEXMFOUTPUT", dir);
        if exe
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains("miktex")
            && name != "dvisvgm"
        {
            cmd.arg("--disable-installer");
        }
        if name == "xelatex" {
            cmd.arg("-no-pdf");
        }
        execute_until(
            cmd.args(args),
            &StopSignal::default(),
            dir,
            Duration::from_secs(25).saturating_sub(start.elapsed()),
        )
    };
    let log = run(
        if xe { "xelatex" } else { "latex" },
        &[
            "-no-shell-escape",
            "-interaction=nonstopmode",
            "-halt-on-error",
            "-file-line-error",
            "formula.tex",
        ],
    )?;
    ensure!(!log.contains("Missing character:"), "公式缺少字形");
    run(
        "dvisvgm",
        &[
            "--no-fonts",
            "--no-specials",
            "--exact-bbox",
            "--bbox=min",
            "--page=1-",
            "--cache=none",
            "--output=formula-%1p.svg",
            if xe { "formula.xdv" } else { "formula.dvi" },
        ],
    )?;
    (1..=batch.len())
        .map(|i| {
            let file = dir.join(format!("formula-{i}.svg"));
            ensure!(file.metadata()?.len() <= 4_000_000, "公式 SVG 过大");
            let metric = log
                .split_once(&format!("TEXEED-METRICS-{i}:"))
                .context("缺少公式尺寸")?
                .1;
            let mut it = metric
                .split("pt")
                .map(|s| s.trim().trim_start_matches(',').trim().parse::<f32>());
            let mut value = || it.next().context("缺少公式尺寸")?.context("无效公式尺寸");
            Asset::parse(
                fs::read_to_string(file)?,
                [value()?, value()?, value()?],
                i,
                &log,
                &offsets[i - 1],
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notation_only() {
        for s in [
            r"\input{a}",
            r"\csname write\endcsname",
            r"^^41",
            r"\begin{document}",
            r"\end{array}",
            r"\frac{$}{1}",
            "\\",
            "x}%{",
            r"\begin{array}{c}1\end{cases}",
        ] {
            assert!(validate(s).is_err(), "{s}")
        }
        for s in [
            r"\sum_{i=1}^n \alpha_i",
            r"\begin{cases}a&b\\c&d\end{cases}",
            "x % $ \\input\n+1",
            r"\text{增长率}\;5\%",
        ] {
            validate(s).unwrap()
        }
    }
    #[test]
    #[ignore = "requires latex, xelatex and dvisvgm"]
    fn real_shipout() -> Result<()> {
        let long = compile(&[Formula {
            source: r"x=a+b+c+\frac{a+b}{a-b}+c+12345".into(),
            display: false,
        }])?;
        assert!(long[0].cuts.len() >= 4, "{:?}", long[0].cuts);
        for source in [
            r"\frac{x_1}{\sqrt{y}}",
            r"\text{距离}=v t",
            r"\mathbb{a}+\mathbb{R}",
        ] {
            let batch = [false, true].map(|display| Formula {
                source: source.into(),
                display,
            });
            let assets = compile(&batch)?;
            assert_eq!(assets.len(), 2);
            for a in &assets {
                assert!(
                    a.height > 0.
                        && a.width > 0.
                        && a.baseline > 0.
                        && a.baseline <= a.height
                        && a.svg.starts_with(b"<svg")
                )
            }
            if source.contains("frac") {
                assert!(assets[1].height > assets[0].height)
            }
        }
        Ok(())
    }
}
