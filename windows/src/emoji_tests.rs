//! Exercise the Windows adapter without requiring an active desktop.
#[path = "../vendor/gpui_platform_windows/src/emoji.rs"]
mod emoji;
use gpui::{FontId, FontRun, GlyphId, LineLayout, RenderGlyphParams, ShapedGlyph, ShapedRun, px};

fn shape(text: &str) -> LineLayout {
    // Force style boundaries inside multi-scalar clusters.
    let runs = text
        .chars()
        .enumerate()
        .map(|(i, c)| FontRun {
            len: c.len_utf8(),
            font_id: FontId(i),
        })
        .collect::<Vec<_>>();
    emoji::layout(text, &runs, |s, fonts| {
        assert_eq!(fonts.iter().map(|r| r.len).sum::<usize>(), s.len());
        let glyphs = s
            .char_indices()
            .map(|(index, _)| ShapedGlyph {
                id: GlyphId(1),
                index,
                position: Default::default(),
                is_emoji: false,
            })
            .collect();
        LineLayout {
            len: s.len(),
            runs: vec![ShapedRun {
                font_id: FontId(1),
                glyphs,
            }],
            ..Default::default()
        }
    })
}

#[test]
fn all_indexed_sequences_map_to_one_glyph_and_preserve_offsets() {
    let index: std::collections::HashMap<String, [u8; 3]> =
        serde_json::from_str(include_str!("../assets/emoji/index.json")).unwrap();
    assert_eq!(index.len(), 4809);
    for (cluster, [x, y, sheet]) in index {
        // A bare skin-tone modifier combines with a preceding letter.
        // Start at a grapheme boundary even for standalone modifiers.
        let text = format!("{cluster}B");
        let line = shape(&text);
        let glyphs = &line.runs[0].glyphs;
        assert_eq!(line.len, text.len());
        assert_eq!(glyphs.len(), 2, "{cluster}");
        assert!(glyphs[0].is_emoji, "{cluster}");
        assert_eq!(
            glyphs[0].id.0,
            ((sheet as u32 + 1) << 16) | ((x as u32) << 8) | y as u32
        );
        assert_eq!(glyphs[0].index, 0);
        assert_eq!(glyphs[1].index, text.len() - 1);
    }
    let text = "🙂🇨🇳1️⃣👩🏽‍💻普通文字❤︎";
    let line = shape(text);
    let glyphs = &line.runs[0].glyphs;
    assert_eq!(glyphs.iter().filter(|g| g.is_emoji).count(), 4);
    assert_eq!(glyphs[4].index, text.find('普').unwrap());
}
#[test]
fn both_sheets_render_in_color_at_two_dpi_scales() {
    let glyph = shape("🙂").runs[0].glyphs[0].id;
    for (sheet, scale) in [(1, 1.), (2, 2.)] {
        let p = RenderGlyphParams {
            font_id: FontId(1),
            glyph_id: GlyphId((sheet << 16) | (glyph.0 & 0xffff)),
            font_size: px(18.),
            subpixel_variant: Default::default(),
            scale_factor: scale,
            is_emoji: true,
            subpixel_rendering: false,
            dilation: 0,
        };
        assert!(emoji::is_sprite(&p));
        let bounds = emoji::bounds(&p);
        let (size, data) = emoji::rasterize(&p, bounds.size).unwrap();
        let n = (18. * scale) as i32;
        assert_eq!(size.width.0, n);
        assert_eq!(size.height.0, n);
        assert_eq!(bounds.origin.y.0, -(0.84 * n as f32).round() as i32);
        assert!(
            data.as_chunks::<4>()
                .0
                .iter()
                .any(|c| c[3] > 200 && c[2] > 200 && c[0] < 150)
        );
    }
}
