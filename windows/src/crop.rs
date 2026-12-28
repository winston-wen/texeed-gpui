//! Geometry is always in PDF points. The raster determines vertical ink
//! bounds only. Left and right margins come from the recorded TeX layout.
use std::ops::Range;

const PAD: f32 = 6.;
const GAP: f32 = 36.;

#[derive(Debug, Clone)]
pub struct Crop {
    pub left: f32,
    pub width: f32,
    pub height: f32,
    pub bands: Vec<Range<f32>>,
}
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    paper: [f32; 2],
    left: f32,
    width: f32,
}
pub fn layouts(data: &str, pages: usize) -> Vec<Layout> {
    let mut lines = data.lines();
    if lines.next() != Some("TeXeed layout 1") {
        return vec![];
    }
    let values = lines
        .map(|line| {
            let [w, h, l, t]: [f32; 4] = line
                .split(':')
                .map(|n| {
                    n.parse::<i32>()
                        .ok()
                        .map(|n| n as f32 * 72. / 72.27 / 65536.)
                })
                .collect::<Option<Vec<_>>>()?
                .try_into()
                .ok()?;
            Some(Layout {
                paper: [w, h],
                left: l,
                width: t,
            })
        })
        .collect::<Option<Vec<_>>>();
    values
        .filter(|list| list.len() == pages)
        .unwrap_or_default()
}
impl Layout {
    fn margins(self, [width, height]: [f32; 2]) -> Option<Range<f32>> {
        if (self.paper[0] - width).abs() > 2.
            || (self.paper[1] - height).abs() > 2.
            || self.left < 0.
            || self.width <= 0.
            || self.left + self.width > width + 1.
        {
            return None;
        }
        Some((self.left - PAD).max(0.)..(self.left + self.width + PAD).min(width))
    }
}
impl Crop {
    pub fn whole([width, height]: [f32; 2]) -> Self {
        Self {
            left: 0.,
            width,
            height,
            bands: std::iter::once(0.0..height).collect(),
        }
    }
    pub fn edges(&self) -> Self {
        let extent = self.bands[0].start..self.bands.last().unwrap().end;
        Self {
            left: self.left,
            width: self.width,
            height: extent.end - extent.start,
            bands: std::iter::once(extent).collect(),
        }
    }
    pub fn detect(
        paper: [f32; 2],
        layout: Option<Layout>,
        mut rows: Vec<bool>,
        objects: &[Range<f32>],
    ) -> Self {
        let [width, height] = paper;
        let margin = layout.and_then(|l| l.margins(paper)).unwrap_or(0.0..width);
        let mut crop = Self::whole(paper);
        crop.left = margin.start;
        crop.width = (margin.end - margin.start).max(1.);
        let Some(first) = rows.iter().position(|&b| b) else {
            return crop;
        };
        let last = rows.iter().rposition(|&b| b).unwrap();
        let step = height / rows.len() as f32;
        for obj in objects {
            if obj.end - obj.start <= GAP {
                continue;
            }
            let a = first.max((obj.start / step).floor() as usize);
            let b = last.min((obj.end / step).ceil() as usize);
            if a <= b {
                rows[a..=b].fill(true)
            }
        }
        let band = |a: usize, b: usize| {
            (a as f32 * step - PAD).max(0.)..((b + 1) as f32 * step + PAD).min(height)
        };
        let (mut from, mut end) = (first, first);
        crop.bands.clear();
        for (n, &mark) in rows.iter().enumerate().take(last + 1).skip(first + 1) {
            if !mark {
                continue;
            }
            if (n - end - 1) as f32 * step > GAP {
                crop.bands.push(band(from, end));
                from = n;
            }
            end = n;
        }
        crop.bands.push(band(from, end));
        crop.height = crop.bands.iter().map(|b| b.end - b.start).sum();
        crop
    }
    pub fn visible(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let mut at = 0.;
        for band in &self.bands {
            at += y.clamp(band.start, band.end) - band.start;
            if y <= band.end {
                break;
            }
        }
        [(x - self.left).clamp(0., self.width), at]
    }
    pub fn source(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let x = self.left + x.clamp(0., self.width);
        let mut left = y.clamp(0., self.height);
        for b in &self.bands {
            if left < b.end - b.start {
                return [x, b.start + left];
            }
            left -= b.end - b.start;
        }
        [x, self.bands.last().unwrap().end]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blank_and_invalid_layout() {
        let paper = [300., 600.];
        let invalid = Layout {
            paper: [600., 300.],
            left: 70.,
            width: 90.,
        };
        let crop = Crop::detect(paper, Some(invalid), vec![false; 300], &[]);
        assert_eq!([crop.width, crop.height], paper);
        assert_eq!(crop.source([50., 28.]), [50., 28.]);
        assert!(layouts("TeXeed layout 1\n1234:56:78:90", 2).is_empty());
    }
    #[test]
    fn ink_layout_graphic_and_gap() {
        let paper = [300., 600.];
        let layout = Layout {
            paper,
            left: 70.,
            width: 90.,
        };
        let mut rows = vec![false; 600];
        for y in [40, 77, 115, 253, 510] {
            rows[y] = true
        }
        let crop = Crop::detect(paper, Some(layout), rows, &[115.0..253., 285.0..300.]);
        assert_eq!(crop.bands, [34.0..84., 109.0..260., 504.0..517.]);
        assert_eq!(crop.edges().height, 483.);
        assert_eq!(crop.left, 64.);
        assert_eq!(crop.width, 102.);
        for y in [40., 77., 115., 220., 253., 510.] {
            let point = [97., y];
            assert_eq!(crop.source(crop.visible(point)), point)
        }
        assert_eq!(crop.visible([0., 300.]), [0., 201.]);
        assert_eq!(crop.source([102., 201.]), [166., 504.]);
    }
}
