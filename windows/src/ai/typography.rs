//! Register reading fonts once, on first use. Only the OFL face ships with
//! the application. The Chinese face is private to the user's machine.
use super::*;
use std::borrow::Cow;

const PLEX: &[u8] = include_bytes!("../../assets/fonts/IBMPlexSans-Regular.otf");
const HIRAGINO: &str = "Hiragino Sans GB";
struct ReadingFont(Font);
impl Global for ReadingFont {}

fn is_w3(bytes: &[u8]) -> bool {
    (0..ttf_parser::fonts_in_collection(bytes).unwrap_or(1)).any(|index| {
        let Ok(face) = ttf_parser::Face::parse(bytes, index) else {
            return false;
        };
        let named = |value: &str| {
            face.names()
                .into_iter()
                .any(|n| n.to_string().as_deref() == Some(value))
        };
        face.glyph_index('中').is_some() && named(HIRAGINO) && named("W3")
    })
}
fn local_cjk() -> Option<Vec<u8>> {
    let dirs = std::iter::once(storage::home())
        .chain(std::env::var_os("LOCALAPPDATA").map(|dir| PathBuf::from(dir).join("TeXeed")));
    for dir in dirs {
        let file = dir.join("fonts/Hiragino_Sans_GB.ttc");
        if file.metadata().is_ok_and(|m| m.len() <= 64 * 1024 * 1024)
            && let Ok(bytes) = std::fs::read(file)
            && is_w3(&bytes)
        {
            return Some(bytes);
        }
    }
    None
}
pub fn ensure(_w: &Window, cx: &mut App) {
    if cx.try_global::<ReadingFont>().is_some() {
        return;
    }
    let mut fonts = vec![Cow::Borrowed(PLEX)];
    let mut fallback = vec![];
    if let Some(bytes) = local_cjk() {
        fonts.push(Cow::Owned(bytes));
        fallback.push(HIRAGINO.to_owned());
    }
    fallback.push("Microsoft YaHei".into());
    let mut descriptor = font("IBM Plex Sans");
    descriptor.features = FontFeatures(Arc::new(vec![("ss04".into(), 1)]));
    descriptor.fallbacks = Some(FontFallbacks(Arc::new(fallback)));
    if let Err(e) = cx.text_system().add_fonts(fonts) {
        eprintln!("载入阅读字体失败。{e}");
        descriptor = font("Microsoft YaHei")
    }
    #[cfg(feature = "window-capture")]
    if std::env::var_os("TEXEED_GPUI_TEST_BACKGROUND").is_some() {
        probe(_w, &descriptor)
    }
    cx.set_global(ReadingFont(descriptor));
}
pub fn reading(cx: &App) -> Font {
    cx.global::<ReadingFont>().0.clone()
}

#[cfg(feature = "window-capture")]
fn probe(w: &Window, descriptor: &Font) {
    let ids = |font: Font| {
        let line = w.text_system().shape_line(
            "A0中文".into(),
            px(18.),
            &[TextRun {
                len: "A0中文".len(),
                font,
                color: black(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        line.runs
            .iter()
            .flat_map(|r| r.glyphs.iter().map(|g| g.id.0))
            .collect::<Vec<_>>()
    };
    let expected = descriptor
        .fallbacks
        .as_ref()
        .and_then(|f| f.0.first())
        .map(String::as_str)
        .unwrap_or("Microsoft YaHei");
    let mixed = ids(descriptor.clone());
    let cjk = ids(font(expected));
    let latin = ids(font("IBM Plex Sans"));
    let matched = mixed.len() == 4
        && mixed[0] == latin[0]
        && mixed[1] != latin[1]
        && mixed[2..] == cjk[2..]
        && !mixed.contains(&0);
    println!("reading font {expected} ss04 matched={matched} glyphs={mixed:?}");
}
pub fn markdown() -> gpui_component::text::TextViewStyle {
    use gpui_component::text::TextViewStyle;
    static STYLE: std::sync::LazyLock<TextViewStyle> = std::sync::LazyLock::new(|| {
        let mut table = StyleRefinement::default();
        table.overflow.x = Some(Overflow::Scroll);
        TextViewStyle {
            heading_font_size: Some(Arc::new(|_, _| px(18.))),
            table,
            ..TextViewStyle::default()
        }
    });
    STYLE.clone()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn latin_face_is_not_a_local_chinese_face() {
        let face = ttf_parser::Face::parse(PLEX, 0).unwrap();
        assert!(face.glyph_index('0').is_some());
        assert!(!is_w3(PLEX));
        assert!(!is_w3(b""));
    }
}
