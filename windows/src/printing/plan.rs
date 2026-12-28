//! Source rectangles are in uncompressed PDF points. Paper, placements and
//! clips are in 96-DPI logical units, common to the preview and printer.
use anyhow::{Result, ensure};
use std::{collections::HashSet, sync::Arc};

pub const MM: f64 = 96. / 25.4;
pub const PT: f64 = 96. / 72.;
pub type Size = [f64; 2];
pub const A4: Size = [210. * MM, 297. * MM];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}
impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }
    pub fn full([w, h]: Size) -> Self {
        Self::new(0., 0., w, h)
    }
    pub fn intersection(self, b: Self) -> Self {
        let x = self.x.max(b.x);
        let y = self.y.max(b.y);
        Self::new(
            x,
            y,
            (self.x + self.w).min(b.x + b.w) - x,
            (self.y + self.h).min(b.y + b.h) - y,
        )
    }
    fn cell(self, x: usize, y: usize, cols: usize, rows: usize) -> Self {
        let w = self.w / cols as f64;
        let h = self.h / rows as f64;
        Self::new(self.x + x as f64 * w, self.y + y as f64 * h, w, h)
    }
    pub fn inset([w, h]: Size, [l, t, r, b]: [f64; 4]) -> Self {
        Self::new(l, t, w - l - r, h - t - b)
    }
}
pub fn parse(raw: &str, count: usize) -> Result<Vec<usize>> {
    let mut seen = HashSet::new();
    let mut result = vec![];
    for part in raw.split([',', '，', '、']) {
        let mut numbers = part
            .split(['-', '–', '—'])
            .map(|v| v.trim().parse::<usize>().unwrap_or_default());
        let from = numbers.next().unwrap_or(0);
        let to = numbers.next().unwrap_or(from);
        ensure!(
            numbers.next().is_none() && (1..=count).contains(&from) && (1..=count).contains(&to),
            "请输入 1–{count} 内的页码，例如 1, 3, 5-8。"
        );
        let step = if from <= to { 1 } else { -1 };
        let mut page = from;
        loop {
            if seen.insert(page) {
                result.push(page - 1)
            }
            if page == to {
                break;
            }
            page = page.saturating_add_signed(step);
        }
    }
    Ok(result)
}
pub fn select(mut pages: Vec<usize>, parity: usize, reverse: bool) -> Vec<usize> {
    pages.retain(|n| parity == 0 || n % 2 == parity - 1);
    if reverse {
        pages.reverse()
    }
    pages
}
pub fn describe(pages: &[usize], parity: usize) -> String {
    let mut labels = Vec::new();
    let mut i = 0;
    while i < pages.len() {
        let mut j = i;
        let step = pages.get(i + 1).map_or(0, |&n| n as i64 - pages[i] as i64);
        if matches!(step.abs(), 1 | 2) {
            while j + 1 < pages.len() && pages[j + 1] as i64 - pages[j] as i64 == step {
                j += 1
            }
        }
        if j >= i + 2 {
            let suffix = if step.abs() == 2 && parity == 0 {
                if pages[i].is_multiple_of(2) {
                    "（奇数）"
                } else {
                    "（偶数）"
                }
            } else {
                ""
            };
            labels.push(format!("{}-{}{suffix}", pages[i] + 1, pages[j] + 1));
            i = j + 1;
        } else {
            labels.push((pages[i] + 1).to_string());
            i += 1;
        }
    }
    let prefix = match parity {
        1 => "（仅奇数）",
        2 => "（仅偶数）",
        _ => "",
    };
    let body = if labels.is_empty() {
        "无可打印页面".into()
    } else {
        labels.join("、")
    };
    format!("{prefix}{body}")
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    Fit,
    Actual,
    Shrink,
    Percent(f64),
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    Single(Scale),
    Multiple {
        count: usize,
        vertical: bool,
        border: bool,
    },
    Booklet {
        right: bool,
        side: usize,
    },
    Poster {
        percent: f64,
        overlap: f64,
        cuts: bool,
    },
}
#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub mode: Mode,
    pub paper: Size,
    pub orientation: usize,
    pub source_paper: bool,
    pub margins: Option<[f64; 4]>,
    pub view: Option<Rect>,
}
impl Options {
    pub fn paper(self, source: Size) -> Size {
        let [w, h] = if self.source_paper && matches!(self.mode, Mode::Single(_)) {
            source.map(|v| v * PT)
        } else {
            self.paper
        };
        let landscape = self.orientation == 2
            || self.orientation == 0
                && (matches!(
                    self.mode,
                    Mode::Booklet { .. } | Mode::Multiple { count: 2 | 6, .. }
                ) || source[0] > source[1]);
        if landscape {
            [w.max(h), w.min(h)]
        } else {
            [w.min(h), w.max(h)]
        }
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Paper {
    pub size: Size,
    pub area: Rect,
}
impl Paper {
    pub fn fallback(size: Size) -> Self {
        Self {
            size,
            area: Rect::inset(size, [24.; 4]),
        }
    }
}
#[derive(Debug, Clone)]
pub struct Placement {
    pub page: usize,
    pub source: Rect,
    pub target: Rect,
    pub clip: Rect,
    pub border: bool,
}
#[derive(Debug, Clone)]
pub struct Face {
    pub paper: Paper,
    pub items: Vec<Placement>,
    pub cuts: bool,
}
impl Face {
    fn empty(paper: Paper) -> Self {
        Self {
            paper,
            items: vec![],
            cuts: false,
        }
    }
    fn place(&mut self, page: usize, source: Rect, clip: Rect, scale: Scale, border: bool) {
        let fit = (clip.w / source.w).min(clip.h / source.h);
        let factor = match scale {
            Scale::Fit => fit,
            Scale::Actual => PT,
            Scale::Shrink => fit.min(PT),
            Scale::Percent(v) => v * PT / 100.,
        };
        let w = source.w * factor;
        let h = source.h * factor;
        let target = Rect::new(clip.x + (clip.w - w) / 2., clip.y + (clip.h - h) / 2., w, h);
        self.items.push(Placement {
            page,
            source,
            target,
            clip,
            border,
        })
    }
}

pub fn build(
    sizes: &[Size],
    pages: &[usize],
    options: Options,
    mut media: impl FnMut(Size) -> Result<Paper>,
) -> Result<Vec<Arc<Face>>> {
    ensure!(!pages.is_empty(), "当前筛选没有可打印页面。");
    ensure!(pages.iter().all(|&i| i < sizes.len()), "页码超过文档范围。");
    let mut faces = vec![];
    let source = |p: usize| -> Result<Rect> {
        let full = Rect::full(sizes[p]);
        let src = options.view.map_or(full, |s| s.intersection(full));
        ensure!(src.w >= 0.01 && src.h >= 0.01, "当前视图区域为空。");
        Ok(src)
    };
    let mut layout = |p: usize| -> Result<Paper> {
        let mut paper = media(options.paper(sizes[p]))?;
        if let Some(m) = options.margins {
            paper.area = paper.area.intersection(Rect::inset(paper.size, m));
        }
        ensure!(
            paper.area.w >= 1. && paper.area.h >= 1.,
            "页边距超出可打印区域。"
        );
        Ok(paper)
    };
    match options.mode {
        Mode::Single(scale) => {
            if let Scale::Percent(pct) = scale {
                ensure!((1.0..=1000.).contains(&pct), "打印倍率应为 1–1000%。")
            }
            for &p in pages {
                let paper = layout(p)?;
                let mut f = Face::empty(paper);
                f.place(p, source(p)?, paper.area, scale, false);
                faces.push(Arc::new(f));
            }
        }
        Mode::Booklet { right, side } => {
            let paper = layout(pages[0])?;
            let len = pages.len().next_multiple_of(4);
            for sheet in 0..len / 4 {
                let p = sheet * 2;
                for (s, mut pair) in [[len - p - 1, p], [p + 1, len - p - 2]]
                    .into_iter()
                    .enumerate()
                {
                    if side > 0 && side != s + 1 {
                        continue;
                    }
                    if right {
                        pair.reverse()
                    }
                    let mut f = Face::empty(paper);
                    for (x, index) in pair.into_iter().enumerate() {
                        if let Some(&pg) = pages.get(index) {
                            f.place(
                                pg,
                                source(pg)?,
                                paper.area.cell(x, 0, 2, 1),
                                Scale::Fit,
                                false,
                            )
                        }
                    }
                    faces.push(Arc::new(f))
                }
            }
        }
        Mode::Multiple {
            count,
            vertical,
            border,
        } => {
            let cols = match count {
                2 | 4 => 2,
                6 | 9 => 3,
                16 => 4,
                _ => anyhow::bail!("不支持的每张页数。"),
            };
            let rows = count / cols;
            let paper = layout(pages[0])?;
            for chunk in pages.chunks(count) {
                let mut f = Face::empty(paper);
                for (k, &p) in chunk.iter().enumerate() {
                    let (x, y) = if vertical {
                        (k / rows, k % rows)
                    } else {
                        (k % cols, k / cols)
                    };
                    f.place(
                        p,
                        source(p)?,
                        paper.area.cell(x, y, cols, rows),
                        Scale::Fit,
                        border,
                    )
                }
                faces.push(Arc::new(f))
            }
        }
        Mode::Poster {
            percent,
            overlap,
            cuts,
        } => {
            ensure!(
                (10.0..=1000.).contains(&percent) && (0.0..=30.).contains(&overlap),
                "拼接倍率应为 10–1000%，重叠边应为 0–30 mm。"
            );
            let seam = overlap * MM;
            for &page in pages {
                let paper = layout(page)?;
                let clip = paper.area;
                let source = source(page)?;
                ensure!(seam < clip.w.min(clip.h), "重叠边必须小于可打印区域。");
                let w = source.w * PT * percent / 100.;
                let h = source.h * PT * percent / 100.;
                let tile_count = |total: f64, area: f64| {
                    ((total - seam) / (area - seam)).ceil().max(1.) as usize
                };
                let cols = tile_count(w, clip.w);
                let rows = tile_count(h, clip.h);
                ensure!(
                    cols.saturating_mul(rows) <= 10_000 - faces.len(),
                    "海报拼接超过 10,000 面，请降低倍率。"
                );
                for y in 0..rows {
                    for x in 0..cols {
                        let target = Rect::new(
                            clip.x - x as f64 * (clip.w - seam),
                            clip.y - y as f64 * (clip.h - seam),
                            w,
                            h,
                        );
                        let items = vec![Placement {
                            page,
                            source,
                            target,
                            clip,
                            border: false,
                        }];
                        faces.push(Arc::new(Face { paper, items, cuts }))
                    }
                }
            }
        }
    }
    Ok(faces)
}

pub fn copies(
    faces: &[Arc<Face>],
    count: usize,
    collate: bool,
    duplex: bool,
) -> Result<Vec<Arc<Face>>> {
    let mut padded = faces.to_vec();
    if duplex && padded.len() % 2 == 1 {
        padded.push(Arc::new(Face::empty(padded.last().unwrap().paper)))
    }
    ensure!(
        !faces.is_empty() && count > 0 && padded.len().saturating_mul(count) <= 100000,
        "输出面数或份数无效。"
    );
    let mut result = Vec::with_capacity(padded.len() * count);
    let batch = if collate {
        padded.len()
    } else if duplex {
        2
    } else {
        1
    };
    for group in padded.chunks(batch) {
        for _ in 0..count {
            result.extend_from_slice(group)
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(mode: Mode, pages: usize) -> Vec<Arc<Face>> {
        let options = Options {
            mode,
            paper: A4,
            orientation: 0,
            source_paper: false,
            margins: None,
            view: None,
        };
        build(
            &vec![[612., 792.]; pages],
            &(0..pages).collect::<Vec<_>>(),
            options,
            |s| Ok(Paper::fallback(s)),
        )
        .unwrap()
    }
    #[test]
    fn ranges_are_ordered_and_unique() {
        let p = parse("8—4，6、2, 1", 8).unwrap();
        assert_eq!(p, vec![7, 6, 5, 4, 3, 1, 0]);
        assert_eq!(describe(&p, 0), "8-4、2、1");
        let filtered = select(p, 2, true);
        assert_eq!(describe(&filtered, 2), "（仅偶数）2-8");
        for bad in ["", "7-", "1,", "1-9", "0", "1-3-5"] {
            assert!(parse(bad, 8).is_err())
        }
    }
    #[test]
    fn duplex_keeps_pairs_together() {
        let faces = sample(Mode::Single(Scale::Actual), 3);
        let pages = |collate| {
            copies(&faces, 2, collate, true)
                .unwrap()
                .iter()
                .map(|f| f.items.first().map_or(0, |p| p.page + 1))
                .collect::<Vec<_>>()
        };
        assert_eq!(pages(true), [1, 2, 3, 0, 1, 2, 3, 0]);
        assert_eq!(pages(false), [1, 2, 1, 2, 3, 0, 3, 0]);
        assert!((faces[0].items[0].target.w - 816.).abs() < 0.001);
    }
    #[test]
    fn booklet_pads_to_signatures_and_flips_binding() {
        let f = sample(
            Mode::Booklet {
                right: false,
                side: 0,
            },
            7,
        );
        let pages = |face: &Face| face.items.iter().map(|p| p.page + 1).collect::<Vec<_>>();
        assert_eq!(f.len(), 4);
        assert_eq!(pages(&f[0]), [1]);
        assert!(f[0].items[0].clip.x > 500.);
        assert_eq!(pages(&f[1]), [2, 7]);
        assert_eq!(pages(&f[2]), [6, 3]);
        assert_eq!(pages(&f[3]), [4, 5]);
        let backs = sample(
            Mode::Booklet {
                right: true,
                side: 2,
            },
            7,
        );
        assert_eq!(pages(&backs[0]), [7, 2]);
        assert_eq!(pages(&backs[1]), [5, 4]);
    }
    #[test]
    fn grid_and_poster_seams() {
        let f = sample(
            Mode::Multiple {
                count: 6,
                vertical: true,
                border: true,
            },
            7,
        );
        assert_eq!(f.len(), 2);
        let a = &f[0].items;
        assert_eq!(a[0].clip.x, a[1].clip.x);
        assert!(a[2].clip.x > a[1].clip.x && a[2].border);
        let f = sample(
            Mode::Poster {
                percent: 180.,
                overlap: 5.,
                cuts: true,
            },
            1,
        );
        assert_eq!(f.len(), 4);
        let a = &f[0].items[0];
        let b = &f[1].items[0];
        assert!((a.target.x - b.target.x - a.clip.w + 5. * MM).abs() < 0.01);
        assert!(f[0].cuts)
    }
}
