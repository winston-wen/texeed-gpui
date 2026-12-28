use super::plan::*;
use crate::pdfium::{Document, PrintContent};
use anyhow::{Result, ensure};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug)]
pub struct Output {
    pub content: PrintContent,
    pub gray: bool,
    pub mono: bool,
    pub dpi: u32,
    pub seam: f64,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            content: PrintContent::All,
            gray: false,
            mono: false,
            dpi: 300,
            seam: 5. * MM,
        }
    }
}
pub struct Bitmap {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}
impl Bitmap {
    fn bounds(&self, r: Rect, scale: f64) -> [usize; 4] {
        let x = |v: f64| ((v * scale).round() as usize).min(self.w);
        let y = |v: f64| ((v * scale).round() as usize).min(self.h);
        [x(r.x), y(r.y), x(r.x + r.w), y(r.y + r.h)]
    }
    fn outline(&mut self, r: Rect, scale: f64, dash: bool) {
        let [x, y, end, bottom] = self.bounds(r, scale);
        if x >= end || y >= bottom {
            return;
        }
        let step = (scale * 3.).round().max(1.) as usize;
        let line = (scale * 0.75).round().max(1.) as usize;
        let mut point = |a, b| {
            let start = (b * self.w + a) * 4;
            self.data[start..start + 3].fill(if dash { 124 } else { 30 });
        };
        for dy in 0..line.min(bottom - y) {
            for i in x..end {
                if !dash || ((i - x) / step).is_multiple_of(2) {
                    point(i, y + dy);
                    point(i, bottom - 1 - dy)
                }
            }
        }
        for dx in 0..line.min(end - x) {
            for i in y..bottom {
                if !dash || ((i - y) / step).is_multiple_of(2) {
                    point(x + dx, i);
                    point(end - 1 - dx, i)
                }
            }
        }
    }
    pub fn rotate(&mut self) {
        self.data.reverse();
        for px in self.data.as_chunks_mut::<4>().0 {
            px.reverse()
        }
    }
}
pub fn render(
    doc: &Document,
    face: &Face,
    output: Output,
    dpi: f64,
    stop: &AtomicBool,
) -> Result<Bitmap> {
    let [width, height] = face.paper.size;
    let max_pixels = if dpi <= 120. { 4. } else { 32. } * 1024. * 1024.;
    let scale = (dpi / 96.).min((max_pixels / (width * height)).sqrt());
    let [w, h] = [width, height].map(|s| (s * scale).floor() as usize);
    ensure!(
        w > 0 && h > 0 && w.checked_mul(h).is_some_and(|n| n <= 32 * 1024 * 1024),
        "纸张大小不受支持。"
    );
    let mut bitmap = Bitmap {
        w,
        h,
        data: vec![255; w * h * 4],
    };
    for item in &face.items {
        ensure!(!stop.load(Ordering::Relaxed), "已取消打印。");
        let [x, y, end, bottom] = bitmap.bounds(item.target.intersection(item.clip), scale);
        if x < end && y < bottom {
            let factor = item.target.w / item.source.w * scale;
            let offset = [
                item.target.x * scale - item.source.x * factor - x as f64,
                item.target.y * scale - item.source.y * factor - y as f64,
            ];
            let image = doc.print_clip(
                item.page,
                output.content,
                offset,
                factor,
                [end - x, bottom - y],
            )?;
            for (row, data) in image.chunks_exact((end - x) * 4).enumerate() {
                let start = ((row + y) * w + x) * 4;
                let dest = &mut bitmap.data[start..start + data.len()];
                dest.copy_from_slice(data);
                if output.gray || output.mono {
                    for px in dest.as_chunks_mut::<4>().0 {
                        let l = ((29 * u32::from(px[0])
                            + 150 * u32::from(px[1])
                            + 77 * u32::from(px[2]))
                            >> 8) as u8;
                        px[..3].fill(if output.mono {
                            u8::from(l >= 128) * 255
                        } else {
                            l
                        });
                    }
                }
            }
        }
        if item.border {
            bitmap.outline(item.clip, scale, false)
        }
    }
    if face.cuts {
        let a = face.paper.area;
        bitmap.outline(a, scale, true);
        let line = 1. / scale;
        bitmap.outline(
            Rect::new(a.x + a.w - output.seam, a.y, line, a.h),
            scale,
            true,
        );
        bitmap.outline(
            Rect::new(a.x, a.y + a.h - output.seam, a.w, line),
            scale,
            true,
        );
    }
    Ok(bitmap)
}
