//! Shape one em per complete TeXeed emoji. The temporary DirectWrite string
//! never reaches the editor, clipboard, accessibility tree or saved file.
use gpui::{Bounds, DevicePixels, FontRun, GlyphId, LineLayout, RenderGlyphParams, point, size};
use image::{RgbaImage, imageops};
use std::{collections::HashMap, sync::LazyLock};
use unicode_segmentation::UnicodeSegmentation;

// DirectWrite glyph IDs are 16-bit. The upper half of our synthetic ID
// identifies the sheet and the low two bytes are the source grid coordinates.
const BASE: u32 = 0x10000;
const FALLBACK: u32 = 0x20000;
const EM_SPACE: char = '\u{3000}';
static INDEX: LazyLock<HashMap<String, [u8; 3]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../assets/emoji/index.json"))
        .expect("invalid TeXeed emoji index")
});
static NOTO: LazyLock<RgbaImage> =
    LazyLock::new(|| sheet(include_bytes!("../../../assets/emoji/noto.png")));
static TWEMOJI: LazyLock<RgbaImage> =
    LazyLock::new(|| sheet(include_bytes!("../../../assets/emoji/twemoji.png")));
fn sheet(bytes: &[u8]) -> RgbaImage {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .expect("invalid TeXeed emoji sheet")
        .into_rgba8()
}
struct Sprite {
    source: usize,
    projected: usize,
    end: usize,
    id: GlyphId,
}
pub(super) fn layout(
    text: &str,
    runs: &[FontRun],
    shape: impl FnOnce(&str, &[FontRun]) -> LineLayout,
) -> LineLayout {
    // All keycaps, copyright signs and arrows below U+2300 in the index
    // require the emoji variation selector or the combining keycap.
    if text.is_ascii()
        || !text.chars().any(
            |c| matches!(c,'\u{2300}'..='\u{2bff}'|'\u{1f000}'..='\u{1faff}'|'\u{fe0f}'|'\u{20e3}'),
        )
    {
        return shape(text, runs);
    }
    let mut sprites = Vec::new();
    let mut projected = String::new();
    let mut last = 0;
    for (source, cluster) in text.grapheme_indices(true) {
        if cluster.contains('\u{fe0e}') {
            continue;
        }
        let Some(&[x, y, sheet]) = INDEX.get(cluster) else {
            continue;
        };
        projected.push_str(&text[last..source]);
        let end = source + cluster.len();
        let base = if sheet == 0 { BASE } else { FALLBACK };
        sprites.push(Sprite {
            source,
            projected: projected.len(),
            end,
            id: GlyphId(base | (x as u32) << 8 | y as u32),
        });
        projected.push(EM_SPACE);
        last = end;
    }
    if sprites.is_empty() {
        return shape(text, runs);
    }
    projected.push_str(&text[last..]);
    // A syntax or style boundary may occur inside a flag or ZWJ family.
    // Assign the space to the style at the start of that grapheme.
    let mut styles = Vec::with_capacity(runs.len());
    let (mut src, mut dst) = (0, 0);
    for run in runs {
        src += run.len;
        let n = sprites.partition_point(|s| s.source < src);
        let end = if n == 0 {
            src
        } else {
            let s = &sprites[n - 1];
            s.projected + EM_SPACE.len_utf8() + src.saturating_sub(s.end)
        };
        if end > dst {
            styles.push(FontRun {
                len: end - dst,
                font_id: run.font_id,
            });
        }
        dst = end;
    }
    let mut line = shape(&projected, &styles);
    line.len = text.len();
    // Glyphs are in visual order, including in RTL paragraphs.
    for run in &mut line.runs {
        let mut glyphs = std::mem::take(&mut run.glyphs).into_vec();
        for glyph in &mut glyphs {
            let n = sprites.partition_point(|s| s.projected <= glyph.index);
            if n == 0 {
                continue;
            }
            let s = &sprites[n - 1];
            if glyph.index == s.projected {
                glyph.index = s.source;
                glyph.id = s.id;
                glyph.is_emoji = true;
            } else {
                glyph.index = s.end + glyph.index - s.projected - EM_SPACE.len_utf8();
            }
        }
        run.glyphs = gpui::ShapedGlyphs::from_vec(glyphs);
    }
    line
}
pub(super) fn is_sprite(p: &RenderGlyphParams) -> bool {
    p.is_emoji && p.glyph_id.0 >= BASE
}
pub(super) fn bounds(p: &RenderGlyphParams) -> Bounds<DevicePixels> {
    let side = (p.font_size.as_f32() * p.scale_factor)
        .round()
        .clamp(1., 2048.);
    let d = DevicePixels(side as i32);
    Bounds::new(
        point(DevicePixels(0), DevicePixels(-(side * 0.84).round() as i32)),
        size(d, d),
    )
}
pub(super) fn rasterize(
    p: &RenderGlyphParams,
    dimensions: gpui::Size<DevicePixels>,
) -> anyhow::Result<(gpui::Size<DevicePixels>, Vec<u8>)> {
    let id = p.glyph_id.0;
    let sheet = if id >= FALLBACK { &*TWEMOJI } else { &*NOTO };
    let (x, y) = (((id >> 8) & 255) * 34 + 1, (id & 255) * 34 + 1);
    anyhow::ensure!(
        x + 32 <= sheet.width() && y + 32 <= sheet.height(),
        "invalid emoji coordinates"
    );
    let cell = imageops::crop_imm(sheet, x, y, 32, 32);
    let mut bytes = imageops::resize(
        &*cell,
        dimensions.width.0 as u32,
        dimensions.height.0 as u32,
        imageops::FilterType::Triangle,
    )
    .into_raw();
    for c in bytes.as_chunks_mut::<4>().0 {
        c.swap(0, 2)
    }
    Ok((dimensions, bytes))
}
