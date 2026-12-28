use gpui::*;
use gpui_component::{Theme, ThemeMode};
use std::collections::HashMap;

pub const DARK: &str = "ristretto";
pub const LIGHT: &str = "github-light-default";

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Hsla,
    pub panel: Hsla,
    pub raised: Hsla,
    pub hover: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub heading: Hsla,
    pub line: Hsla,
    pub disabled: Hsla,
    pub selected: Hsla,
    pub editor: Hsla,
    pub error: Hsla,
    pub caret: Hsla,
    pub preview: Hsla,
    pub code: Hsla,
}
impl Palette {
    pub fn colors(id: &str) -> impl Fn(&str) -> Hsla + use<> {
        #[derive(serde::Deserialize)]
        struct Definition {
            colors: HashMap<String, String>,
        }
        let json = if id == LIGHT {
            include_str!("../assets/github-light-default.json")
        } else {
            include_str!("../assets/ristretto.json")
        };
        let theme: Definition = serde_json::from_str(json).unwrap();
        move |name: &str| {
            Hsla::from(rgb(
                u32::from_str_radix(&theme.colors[name][1..], 16).unwrap()
            ))
        }
    }
    pub fn read(id: &str) -> Self {
        let c = Self::colors(id);
        Self {
            bg: c("EditorBackground"),
            panel: c("SidebarBackground"),
            raised: c("PanelBackground"),
            hover: c("Hover"),
            ink: c("Ink"),
            muted: c("Muted"),
            accent: c("Accent"),
            heading: c("ChatHeading"),
            line: c("Line"),
            disabled: c("Disabled"),
            selected: c("Selection"),
            editor: c("EditorForeground"),
            error: c("Todo"),
            caret: c("RevisionCaret"),
            preview: c("PreviewBackground"),
            code: c("ChatQuestionBackground"),
        }
    }
    pub fn install(id: &str, cx: &mut App) -> Self {
        let p = Self::read(id);
        Theme::change(
            if id == LIGHT {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            },
            None,
            cx,
        );
        Theme::update(cx, |t| {
            t.font_family = "Microsoft YaHei UI".into();
            t.mono_font_family = "Sarasa Mono SC".into();
            t.mono_font_size = px(15.);
            t.background = p.bg;
            t.title_bar = p.panel;
            t.title_bar_border = p.line;
            t.foreground = p.ink;
            t.popover = p.raised;
            t.popover_foreground = p.ink;
            t.border = p.line;
            t.muted_foreground = p.muted;
            t.primary = p.accent;
            t.primary_foreground = p.bg;
            t.primary_hover = p.accent.opacity(0.90);
            t.primary_active = p.accent.opacity(0.78);
            t.button_primary = p.accent;
            t.button_primary_foreground = p.bg;
            t.button_primary_hover = p.accent.opacity(0.90);
            t.button_primary_active = p.accent.opacity(0.76);
            t.button_secondary = p.code;
            t.button_secondary_foreground = p.ink;
            t.button_secondary_hover = p.hover;
            t.button_secondary_active = p.selected;
            t.ring = p.accent;
            t.input = p.line;
            t.secondary = p.code;
            t.secondary_foreground = p.ink;
            t.secondary_hover = p.hover;
            let style = &mut std::sync::Arc::make_mut(&mut t.highlight_theme).style;
            style.editor_background = Some(p.bg);
            style.editor_foreground = Some(p.editor);
            style.editor_active_line = Some(p.code);
            style.editor_gutter_background = Some(p.bg);
            style.editor_line_number = Some(p.muted);
            style.editor_active_line_number = Some(p.ink);
            t.caret = p.caret;
            t.selection = p.selected;
            t.muted = p.code;
        });
        p
    }
}
#[::core::prelude::v1::test]
fn builtin_colors() {
    for (id, bg, accent) in [(DARK, 0x2c2525, 0xf9cc6c), (LIGHT, 0xffffff, 0x0969da)] {
        let p = Palette::read(id);
        assert_eq!(p.bg, Hsla::from(rgb(bg)));
        assert_eq!(p.accent, Hsla::from(rgb(accent)));
    }
}
