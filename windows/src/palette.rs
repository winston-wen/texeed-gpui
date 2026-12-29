use gpui::*;
use gpui_component::{Theme, ThemeMode};
use std::collections::HashMap;

// Windows RepeatButton derives the initial delay and rate from the keyboard.
fn track_repeat() -> (std::time::Duration, std::time::Duration) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETKEYBOARDDELAY, SPI_GETKEYBOARDSPEED, SystemParametersInfoW,
    };
    let mut delay = 1u32;
    let mut speed = 31u32;
    unsafe {
        SystemParametersInfoW(SPI_GETKEYBOARDDELAY, 0, (&raw mut delay).cast(), 0);
        SystemParametersInfoW(SPI_GETKEYBOARDSPEED, 0, (&raw mut speed).cast(), 0);
    }
    (
        std::time::Duration::from_millis(250 * (1 + delay.min(3) as u64)),
        std::time::Duration::from_millis(1000 / (2 + speed.min(31) as u64 * 28 / 31)),
    )
}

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
pub(crate) mod themes;
impl Palette {
    pub(crate) fn read(def: &themes::Definition) -> Self {
        let c = |name: &str| def.colors[name];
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
    pub fn install(def: themes::Definition, cx: &mut App) -> Self {
        let p = Self::read(&def);
        let dark = def.dark;
        let current_line = def.colors["CurrentLine"];
        cx.set_global(crate::markdown::ink::Colors::new(&def));
        let thumb = def.colors["ScrollThumb"];
        let track = def.colors["ScrollTrack"];
        let hover = def.colors["ScrollThumbHover"];
        cx.set_global(gpui_base::ScrollbarActivity {
            color: thumb.opacity(if dark { 0.75 } else { 0.58 }),
            idle: std::time::Duration::from_millis(500),
            repeat: track_repeat(),
        });
        cx.set_global(def);
        Theme::change(
            if !dark {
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
            t.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Always;
            t.scrollbar = track.opacity(0.25);
            t.scrollbar_thumb = thumb.opacity(if dark { 0.35 } else { 0.82 });
            t.scrollbar_thumb_hover = hover.opacity(if dark { 0.55 } else { 0.70 });
            t.background = p.bg;
            t.title_bar = p.panel;
            t.title_bar_border = p.line;
            t.foreground = p.ink;
            t.table_head = p.panel;
            t.table_head_foreground = p.ink;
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
            style.editor_active_line = Some(current_line);
            style.editor_gutter_background = Some(p.code);
            style.editor_line_number = Some(p.muted);
            style.editor_active_line_number = Some(p.ink);
            t.caret = p.caret;
            t.cursor_blink =
                gpui_base::input::CursorBlink::blinking(std::time::Duration::from_millis(250));
            t.selection = p.selected;
            t.muted = p.code;
        });
        p
    }
}
#[::core::prelude::v1::test]
fn builtin_colors() {
    for (id, bg, accent) in [(DARK, 0x2c2525, 0xf9cc6c), (LIGHT, 0xffffff, 0x0969da)] {
        let p = Palette::read(&themes::builtin(id));
        assert_eq!(p.bg, Hsla::from(rgb(bg)));
        assert_eq!(p.accent, Hsla::from(rgb(accent)));
    }
}
