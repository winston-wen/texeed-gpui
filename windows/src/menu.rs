use super::*;
use palette::{DARK, LIGHT};

pub const TITLES: [&str; 6] = [
    "文件(F)",
    "编辑(E)",
    "视图(V)",
    "排版(B)",
    "帮助(H)",
    "AI(A)",
];
const ACCESS: [&str; 6] = ["f", "e", "v", "b", "h", "a"];
pub const BAR: f32 = 40.;
pub const NARROW: f32 = 684.;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Panel {
    Top,
    Group(usize),
    Recent,
    Themes,
    Export,
    Chats,
}
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    New,
    Open,
    Separate,
    Visit(PathBuf),
    Entry(PathBuf),
    File(PathBuf),
    Priority(PathBuf),
    Reveal(PathBuf),
    Rename(PathBuf),
    Save,
    Refresh,
    Print,
    Exit,
    Find,
    Replace,
    Invert,
    Mode,
    Table,
    Indent,
    Outdent,
    Format,
    Theme(&'static str),
    Wrap,
    Sidebar,
    Fullscreen,
    Build,
    Stop,
    Preview,
    Sync,
    Inverse(usize, synctex::Hit),
    Live,
    Settings,
    Help,
    About,
    Ai,
    AiSettings,
    Chat(usize),
    History,
    Page(bool),
    SelectAll,
    Clear,
    Remove,
    Panel(Panel),
    Export(usize),
    Tab(Key),
    Close(Key, Scope),
    Side(usize),
    Jump(u32),
    Back,
}
#[derive(Default)]
pub struct Navigation {
    pub alt: bool,
    pub revealed: bool,
    pub group: Option<usize>,
    pub panel: Option<Panel>,
    pub row: Option<usize>,
    pub parent_row: Option<usize>,
}
impl Navigation {
    pub fn close(&mut self) {
        *self = Self::default()
    }
    pub fn show(&mut self, panel: Panel) {
        if let Panel::Group(i) = panel {
            self.group = Some(i)
        }
        self.parent_row = self.row;
        self.panel = Some(panel);
        self.revealed = true;
        self.row = None;
    }
    fn toggle(&mut self, narrow: bool, fullscreen: bool) {
        if self.group.is_some() || self.panel.is_some() || (fullscreen && self.revealed) {
            self.close()
        } else {
            self.revealed = true;
            self.group = Some(0);
            if narrow {
                self.show(Panel::Top);
                self.row = Some(0)
            }
        }
    }
    pub fn back(&mut self, narrow: bool) {
        match self.panel {
            Some(Panel::Recent | Panel::Themes | Panel::Export | Panel::Chats) => {
                self.panel = self.group.map(Panel::Group);
                self.row = self.parent_row;
            }
            Some(Panel::Group(_)) => {
                self.panel = narrow.then_some(Panel::Top);
                self.row = self.group;
            }
            _ => self.close(),
        }
    }
}
struct Row {
    label: String,
    key: &'static str,
    cmd: Option<Cmd>,
    enabled: bool,
    checked: bool,
}
impl Row {
    fn new(label: impl Into<String>, key: &'static str, cmd: Cmd) -> Self {
        Self {
            label: label.into(),
            key,
            cmd: Some(cmd),
            enabled: true,
            checked: false,
        }
    }
    fn enabled(mut self, v: bool) -> Self {
        self.enabled = v;
        self
    }
    fn checked(mut self, v: bool) -> Self {
        self.checked = v;
        self
    }
    fn rule() -> Self {
        Self {
            label: String::new(),
            key: "",
            cmd: None,
            enabled: false,
            checked: false,
        }
    }
}

impl Workspace {
    fn rows(&self, panel: Panel, fullscreen: bool, cx: &App) -> Vec<Row> {
        use self::Panel as P;
        use Cmd::*;
        let r = |label: &str, key: &'static str, cmd| Row::new(label, key, cmd);
        let md = self
            .current()
            .is_some_and(|t| storage::markdown(&t.doc.path));
        let s = &self.settings;
        match panel {
            P::Top => TITLES
                .iter()
                .enumerate()
                .map(|(i, name)| r(name, "", Panel(P::Group(i))))
                .collect(),
            P::Group(0) => vec![
                r("新建文档…", "Ctrl+N", New),
                r("打开文档…", "Ctrl+O", Open),
                r("作为独立项目打开…", "", Separate),
                r("最近打开", "", Panel(P::Recent)).enabled(!s.recent_projects.is_empty()),
                Row::rule(),
                r(if md { "保存" } else { "保存并编译" }, "Ctrl+S", Save),
                r("重新加载项目", "", Refresh),
                r("导出 PDF", "", Panel(P::Export))
                    .enabled(self.tabs.iter().any(super::Tab::is_entry)),
                r("打印与预览…", "Ctrl+P", Print),
                Row::rule(),
                r("退出", "", Exit),
            ],
            P::Group(1) => {
                let mut rows = vec![r("查找", "Ctrl+F", Find), r("替换", "Ctrl+H", Replace)];
                let readonly = md
                    && self
                        .current()
                        .is_some_and(|t| t.editor.read(cx).presentation().is_readonly());
                if !readonly && self.current().is_some_and(|t| t.instant()) {
                    rows.push(r("插入表格", "Ctrl+T", Table))
                }
                rows.extend([
                    r(
                        if readonly {
                            "只读预览"
                        } else if md {
                            if self.current().is_some_and(|t| t.instant()) {
                                "切换到源码"
                            } else {
                                "切换到即时编辑"
                            }
                        } else {
                            "切换注释"
                        },
                        "Ctrl+/",
                        Mode,
                    )
                    .enabled(!readonly),
                    r("增加缩进", "", Indent),
                    r("减少缩进", "", Outdent),
                    r("格式化文档", "Ctrl+Shift+F", Format).enabled(!md),
                ]);
                rows
            }
            P::Group(2) => vec![
                r("主题", "", Panel(P::Themes)),
                r("自动换行", "Alt+Z", Wrap).checked(s.word_wrap),
                r("工作区", "Ctrl+B", Sidebar).checked(self.sidebar),
                r("全屏", "F11", Fullscreen).checked(fullscreen),
            ],
            P::Group(3) => vec![
                r("编译文档", "Ctrl+Enter", Build),
                r("停止编译", "", Stop).enabled(self.building.is_some()),
                r("显示项目主文件预览", "", Preview),
                r("定位到 PDF", "Ctrl+J", Sync),
                Row::rule(),
                r("实时预览", "", Live).checked(s.live_preview),
                r("设置…", "", Settings),
            ],
            P::Group(4) => vec![r("快捷键与使用说明", "", Help), r("关于 TeXeed", "", About)],
            P::Group(5) => {
                let recent = self.ai.recent();
                let mut rows = vec![
                    r("AI 对话", "", Ai),
                    r("AI 设置", "", AiSettings),
                    Row::rule(),
                ];
                rows.extend(
                    recent
                        .iter()
                        .take(5)
                        .map(|&i| Row::new(self.ai.title(i), "", Chat(i))),
                );
                rows.push(r("其他", "", Panel(P::Chats)).enabled(recent.len() > 5));
                rows.push(r("管理 AI 会话历史", "", History));
                rows
            }
            P::Chats => self
                .ai
                .recent()
                .into_iter()
                .skip(5)
                .map(|i| Row::new(self.ai.title(i), "", Chat(i)))
                .collect(),
            P::Group(_) => vec![],
            P::Themes => vec![
                r("One Dark Pro Ristretto", "", Theme(DARK)).checked(s.theme_id == DARK),
                r("GitHub Light Default", "", Theme(LIGHT)).checked(s.theme_id == LIGHT),
            ],
            P::Recent => s
                .recent_projects
                .iter()
                .map(|p| Row::new(p.display().to_string(), "", Visit(p.clone())))
                .collect(),
            P::Export => self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.is_entry())
                .map(|(i, t)| {
                    let suffix = if t.pdf.is_none() {
                        "（无 PDF）"
                    } else if t.failed {
                        "（上次成功版本）"
                    } else {
                        ""
                    };
                    let relative = t
                        .doc
                        .path
                        .strip_prefix(&self.project.root)
                        .unwrap_or(&t.doc.path);
                    Row::new(format!("{}{suffix}", relative.display()), "", Export(i))
                        .enabled(t.pdf.is_some())
                })
                .collect(),
        }
    }

    pub fn modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let m = event.modifiers;
        if m.alt {
            self.nav.alt = !m.shift && !m.control && !m.platform
        } else if std::mem::take(&mut self.nav.alt) && !m.modified() {
            self.nav
                .toggle(w.viewport_size().width < px(NARROW), w.is_fullscreen());
            cx.notify()
        }
    }
    fn menu_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let narrow = w.viewport_size().width < px(NARROW);
        let full = w.is_fullscreen();
        let group = self.nav.group.unwrap_or(0);
        let rows = self
            .nav
            .panel
            .map(|p| self.rows(p, full, cx))
            .unwrap_or_default();
        let action = self
            .nav
            .row
            .and_then(|i| rows.get(i))
            .filter(|r| r.enabled)
            .and_then(|r| r.cmd.clone());
        match key {
            "escape" => self.nav.back(narrow),
            "down" | "up" | "enter" | "space" if self.nav.panel.is_none() => {
                self.nav.show(Panel::Group(group));
                self.nav.row = Some(0);
            }
            "up" | "down" | "home" | "end" => {
                let choices: Vec<_> = rows
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| r.enabled.then_some(i))
                    .collect();
                let len = choices.len();
                if len > 0 {
                    let cur = choices.iter().position(|i| Some(*i) == self.nav.row);
                    let next = match key {
                        "home" => 0,
                        "end" => len - 1,
                        "down" => cur.map_or(0, |i| (i + 1) % len),
                        _ => cur.map_or(len - 1, |i| (i + len - 1) % len),
                    };
                    self.nav.row = Some(choices[next]);
                }
            }
            "right" if matches!(action, Some(Cmd::Panel(_))) => {
                if let Some(Cmd::Panel(p)) = action {
                    self.nav.show(p);
                    self.nav.row = Some(0)
                }
            }
            "left"
                if narrow
                    || matches!(
                        self.nav.panel,
                        Some(Panel::Recent | Panel::Themes | Panel::Export | Panel::Chats)
                    ) =>
            {
                self.nav.back(narrow)
            }
            "left" | "right" => {
                let next = (group + if key == "right" { 1 } else { 5 }) % 6;
                self.nav.group = Some(next);
                if self.nav.panel.is_some() {
                    self.nav.show(Panel::Group(next));
                    self.nav.row = Some(0)
                }
            }
            "enter" | "space" => {
                if let Some(cmd) = action {
                    self.run(cmd, w, cx)
                }
            }
            _ => return false,
        }
        true
    }
    pub fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.ai.end_press();
        self.nav.alt = false;
        if self.annotation_key(&event.keystroke, w, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if event.keystroke.key == "escape" && self.ai.dismiss_math() {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if matches!(
            event.keystroke.key.as_str(),
            "up" | "down" | "pageup" | "pagedown" | "home" | "end"
        ) && self.ai.dismiss_math()
        {
            cx.notify()
        }
        if self.ai.has_popup() {
            return;
        }
        let m = event.keystroke.modifiers;
        let k = event.keystroke.key.as_str();
        #[cfg(debug_assertions)]
        if matches!(k, "home" | "end") && std::env::var_os("TEXEED_GPUI_TEST_BACKGROUND").is_some()
        {
            println!(
                "navigation {k} modified={} preview={}",
                m.modified(),
                self.current().is_some_and(|t| t.pages.focus.is_focused(w))
            );
        }
        let mut cmd = None;
        if k == "escape" && cx.stop_active_drag(w) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if k == "escape" && (self.gesture.is_some() || self.tab_menu.is_some()) {
            self.cancel_pointer();
        } else if !m.modified()
            && self.layout.focused == Some(Key::Relations)
            && self.tab_menu.is_none()
            && self.nav.group.is_none()
            && self.nav.panel.is_none()
            && self.graph_key(k, w, cx)
        {
            cx.stop_propagation();
            w.prevent_default();
            return;
        } else if k == "escape" && self.clear_filter(w, cx) {
        } else if self.tab_menu.is_some() {
            if !event.is_held || matches!(k, "up" | "down") {
                self.popup_key(k, w, cx)
            }
        } else if !m.modified()
            && (self.nav.group.is_some()
                || self.nav.panel.is_some()
                || (self.nav.revealed && k == "escape"))
            && self.menu_key(k, w, cx)
        {
        } else if m.alt && !m.control && !m.shift && !m.platform {
            if let Some(i) = ACCESS.iter().position(|key| *key == k) {
                self.nav.show(Panel::Group(i));
                self.nav.row = Some(0)
            } else if k == "z" {
                cmd = Some(Cmd::Wrap)
            } else {
                return;
            }
        } else if k == "enter"
            && m.control
            && !m.alt
            && !m.shift
            && !m.platform
            && let Some(Key::Chat(i)) = self.layout.focused
            && self.ai.composer_focused(i, w, cx)
        {
            if !event.is_held {
                self.submit(i, None, w, cx)
            }
        } else if m.control
            && !m.alt
            && !m.shift
            && !m.platform
            && k == "space"
            && self.complete_command(w, cx)
        {
        } else if m.control && !m.alt && !m.platform {
            cmd = Some(match (k, m.shift) {
                ("t", false)
                    if self.current().is_some_and(|t| t.instant())
                        && self.markdown_focused(w, cx) =>
                {
                    Cmd::Table
                }
                ("o", false) => Cmd::Open,
                ("n", false) => Cmd::New,
                ("s", false) => Cmd::Save,
                ("enter", false) if self.current().is_some_and(Tab::editing_cell) => return,
                ("enter", false) => Cmd::Build,
                ("j", false) => Cmd::Sync,
                ("i", false) if self.current().is_some_and(|t| t.pages.focused(w, cx)) => {
                    Cmd::Invert
                }
                ("p", _) => Cmd::Print,
                ("h", false) => Cmd::Replace,
                ("f", true)
                    if self.current().is_some_and(|t| {
                        !storage::markdown(&t.doc.path)
                            && t.editor.read(cx).focus_handle(cx).is_focused(w)
                    }) =>
                {
                    Cmd::Format
                }
                ("/", false)
                    if self
                        .current()
                        .is_some_and(|t| t.editor.read(cx).focus_handle(cx).is_focused(w)) =>
                {
                    Cmd::Mode
                }
                ("b", false) if !self.markdown_focused(w, cx) => Cmd::Sidebar,
                ("f4", false) => {
                    let Some(key) = self.layout.focused else {
                        return;
                    };
                    Cmd::Close(key, Scope::One)
                }
                ("tab", reverse) => {
                    let Some(key) = self.layout.cycle(reverse) else {
                        return;
                    };
                    Cmd::Tab(key)
                }
                _ => return,
            });
        } else if !m.modified()
            && self
                .tabs
                .get_mut(self.active)
                .is_some_and(|t| t.pages.key(k, w, cx))
        {
            self.paper_scroll(self.active, w, cx);
        } else if k == "f11" && !m.modified() {
            cmd = Some(Cmd::Fullscreen)
        } else {
            return;
        }
        if !event.is_held
            && let Some(cmd) = cmd
        {
            self.run(cmd, w, cx)
        }
        w.prevent_default();
        cx.stop_propagation();
        cx.notify()
    }
    pub fn title(&self, narrow: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let mut bar = TitleBar::new()
            .h(px(BAR))
            .bg(p.panel)
            .on_close_window(cx.listener(|this, _, w, cx| this.run(Cmd::Exit, w, cx)))
            .child(img(self.logo.clone()).size(px(24.)));
        for (i, name) in TITLES.iter().enumerate() {
            if narrow && i > 0 {
                break;
            }
            let panel = if narrow { Panel::Top } else { Panel::Group(i) };
            bar = bar.child(
                div()
                    .id(("menu", i))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(if narrow { 36. } else { 70. }))
                    .h(px(28.))
                    .rounded_sm()
                    .text_color(p.muted)
                    .when(self.nav.group == Some(i), |d| {
                        d.bg(p.hover).text_color(p.ink)
                    })
                    .hover(move |d| d.bg(p.hover).text_color(p.ink))
                    .child(if narrow { "☰" } else { *name })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.nav.panel == Some(panel) {
                            this.nav.close()
                        } else {
                            this.nav.show(panel)
                        }
                        cx.notify()
                    }))
                    .on_hover(cx.listener(move |this, hover, _, cx| {
                        if *hover
                            && !narrow
                            && this.nav.panel.is_some()
                            && this.nav.group != Some(i)
                        {
                            this.nav.show(panel);
                            cx.notify()
                        }
                    })),
            );
        }
        bar.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_center()
                .text_size(px(13.))
                .text_color(p.muted)
                .child(self.caption()),
        )
    }
    pub fn popup(&self, panel: Panel, w: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let width: f32 = w.viewport_size().width.into();
        let narrow = width < NARROW;
        let size: f32 = if narrow {
            420.
        } else if panel == Panel::Recent {
            560.
        } else {
            260.
        };
        let size = size.min(width - 12.);
        let left = if narrow {
            6.
        } else {
            (36. + 70. * self.nav.group.unwrap_or_default() as f32).min(width - size - 6.)
        };
        let rows = self.rows(panel, w.is_fullscreen(), cx);
        let sub = matches!(
            panel,
            Panel::Themes | Panel::Recent | Panel::Export | Panel::Chats
        );
        div()
            .absolute()
            .top(px(BAR))
            .left(px(left))
            .w(px(size))
            .occlude()
            .shadow_lg()
            .border_1()
            .border_color(p.line)
            .bg(p.panel)
            .rounded_md()
            .p_1()
            .child(
                div()
                    .id("menu-list")
                    .max_h(w.viewport_size().height - px(BAR + 16.))
                    .overflow_y_scroll()
                    .when(sub || (narrow && panel != Panel::Top), |d| {
                        d.child(self.button("← 返回", Cmd::Back, true, cx))
                    })
                    .children(rows.into_iter().enumerate().map(|(i, r)| {
                        let Some(cmd) = r.cmd else {
                            return div().h(px(1.)).my_1().bg(p.line).into_any_element();
                        };
                        let enabled = r.enabled;
                        let key = if matches!(cmd, Cmd::Panel(_)) {
                            "›"
                        } else {
                            r.key
                        };
                        div()
                            .id(("item", i))
                            .flex()
                            .items_center()
                            .h(px(28.))
                            .px_2()
                            .rounded_sm()
                            .text_color(if enabled { p.ink } else { p.disabled })
                            .when(self.nav.row == Some(i) && enabled, |d| d.bg(p.hover))
                            .child(div().w(px(22.)).text_color(p.accent).child(if r.checked {
                                "✓"
                            } else {
                                ""
                            }))
                            .child(div().flex_1().min_w_0().truncate().child(r.label))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(if enabled { p.muted } else { p.disabled })
                                    .child(key),
                            )
                            .when(enabled, |d| {
                                d.on_hover(cx.listener(move |this, over, _, cx| {
                                    if *over {
                                        this.nav.row = Some(i);
                                        cx.notify()
                                    }
                                }))
                                .on_click(
                                    cx.listener(move |this, _, w, cx| this.run(cmd.clone(), w, cx)),
                                )
                            })
                            .into_any_element()
                    })),
            )
    }
}
#[::core::prelude::v1::test]
fn alt_navigation() {
    let mut nav = Navigation::default();
    nav.toggle(false, true);
    assert!(nav.revealed && nav.panel.is_none());
    nav.toggle(false, true);
    assert!(!nav.revealed);
    nav.toggle(true, false);
    nav.show(Panel::Group(2));
    nav.show(Panel::Themes);
    nav.back(true);
    assert_eq!(nav.panel, Some(Panel::Group(2)));
    nav.back(true);
    assert_eq!(nav.panel, Some(Panel::Top));
    nav.back(true);
    assert_eq!(nav.panel, None);
}
