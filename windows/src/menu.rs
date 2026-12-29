use super::*;
use palette::themes;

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
    Mode,
    Table,
    Indent,
    Outdent,
    Format,
    Theme(Option<String>),
    ThemeFolder,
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
    Export(usize, Option<std::sync::Arc<export::Version>>),
    Tab(Key),
    Close(Key, Scope),
    Side(usize),
    Jump(u32),
    Back,
}
#[derive(Default)]
pub struct Navigation {
    pub alt: bool,
    pub alt_down: bool,
    compact: bool,
    pub revealed: bool,
    pub group: Option<usize>,
    pub panel: Option<Panel>,
    pub row: Option<usize>,
    pub parent_row: Option<usize>,
    scroll: [ScrollHandle; 2],
    exports: std::cell::OnceCell<Vec<Row>>,
    themes: std::cell::OnceCell<Vec<(String, String)>>,
}
impl Navigation {
    pub fn close(&mut self) {
        *self = Self {
            alt_down: self.alt_down,
            compact: self.compact,
            ..Self::default()
        }
    }
    pub fn adapt(&mut self, compact: bool) {
        if self.compact != compact {
            self.compact = compact;
            if self.panel.is_some() || self.group.is_some() {
                self.close()
            }
        }
    }
    // Releasing a chord one key at a time must never re-arm Alt.
    fn change_modifiers(&mut self, m: Modifiers) -> bool {
        let held = std::mem::replace(&mut self.alt_down, m.alt);
        let released = std::mem::take(&mut self.alt) && !m.modified() && !m.shift;
        self.alt = m.alt && !held && !m.shift && !m.control && !m.platform;
        released
    }
    pub fn show(&mut self, panel: Panel) {
        if let Panel::Group(i) = panel {
            self.group = Some(i)
        }
        if self.panel != Some(panel) {
            if panel == Panel::Export {
                self.exports.take();
            }
            if panel == Panel::Themes {
                self.themes.take();
            }
            self.scroll[usize::from(panel.sub())] = ScrollHandle::default();
            self.parent_row = self.row;
        }
        self.panel = Some(panel);
        self.revealed = true;
        self.row = self.compact.then_some(0);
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
impl Panel {
    fn sub(self) -> bool {
        matches!(
            self,
            Self::Themes | Self::Recent | Self::Export | Self::Chats
        )
    }
}
#[derive(Clone, Copy, Debug)]
struct Sheet {
    x: f32,
    y: f32,
    width: f32,
    parent: bool,
}
impl Sheet {
    fn cascade(self, width: f32, height: f32, wanted: f32, offset: f32, content: f32) -> Self {
        let right = width - self.x - self.width - 6.;
        let left = self.x - 6.;
        let flip = right < wanted && left > right;
        let span = if flip { left } else { right };
        let size = wanted.min(span);
        Self {
            x: if flip {
                self.x - size
            } else {
                self.x + self.width
            },
            y: (BAR + offset).min(height - content - 6.).max(BAR),
            width: size,
            parent: false,
        }
    }
}
#[derive(Clone)]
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
        let editor = self
            .editor_tab()
            .or_else(|| self.last_source().and_then(|i| self.tabs.get(i)));
        let md = editor.is_some_and(|t| storage::markdown(&t.doc.path));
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
                r(
                    if md || (!self.tabs.is_empty() && self.primary_entry().is_none()) {
                        "保存"
                    } else {
                        "保存并编译"
                    },
                    "Ctrl+S",
                    Save,
                ),
                r("重新加载项目", "", Refresh),
                r("导出 PDF", "", Panel(P::Export)).enabled(self.primary_entry().is_some()),
                r("打印与预览…", "Ctrl+P", Print),
                Row::rule(),
                r("退出", "", Exit),
            ],
            P::Group(1) => {
                let mut rows = vec![r("查找", "Ctrl+F", Find), r("替换", "Ctrl+H", Replace)];
                let readonly =
                    md && editor.is_some_and(|t| t.editor.read(cx).presentation().is_readonly());
                if !readonly && editor.is_some_and(|t| t.instant()) {
                    rows.push(r("插入表格", "Ctrl+T", Table))
                }
                rows.extend([
                    r(
                        if readonly {
                            "只读预览"
                        } else if md {
                            if editor.is_some_and(|t| t.instant()) {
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
            P::Themes => self
                .nav
                .themes
                .get_or_init(themes::list)
                .iter()
                .map(|(id, name)| r(name, "", Theme(Some(id.clone()))).checked(s.theme_id == *id))
                .chain([
                    Row::rule(),
                    r("重新加载当前主题", "", Theme(None)),
                    r("打开主题文件夹", "", ThemeFolder),
                ])
                .collect(),
            P::Recent => s
                .recent_projects
                .iter()
                .map(|p| Row::new(p.display().to_string(), "", Visit(p.clone())))
                .collect(),
            P::Export => self
                .nav
                .exports
                .get_or_init(|| {
                    let mut entries = self
                        .tabs
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| t.is_entry())
                        .map(|(i, t)| {
                            let relative = t
                                .doc
                                .path
                                .strip_prefix(&self.project.root)
                                .unwrap_or(&t.doc.path)
                                .display()
                                .to_string();
                            let version = t.export_version();
                            (
                                relative.to_lowercase(),
                                Row::new(
                                    export::entry_label(&relative, version),
                                    "",
                                    Export(i, version.map(std::sync::Arc::new)),
                                )
                                .enabled(version.is_some()),
                            )
                        })
                        .collect::<Vec<_>>();
                    entries.sort_by(|a, b| a.0.cmp(&b.0));
                    entries.into_iter().map(|(_, r)| r).collect()
                })
                .clone(),
        }
    }

    pub(super) fn open_panel(&mut self, panel: Panel, w: &Window, cx: &App) {
        self.nav.show(panel);
        if self.nav.compact && panel.sub() {
            self.nav.row = self
                .rows(panel, w.is_fullscreen(), cx)
                .iter()
                .position(|r| r.enabled);
        }
    }
    pub fn modifiers(
        &mut self,
        event: &ModifiersChangedEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.nav.change_modifiers(event.modifiers) {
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
                    if let Some(panel) = self.nav.panel {
                        self.nav.scroll[usize::from(panel.sub())].scroll_to_item(choices[next]);
                    }
                }
            }
            "right" if matches!(action, Some(Cmd::Panel(_))) => {
                if let Some(Cmd::Panel(p)) = action {
                    self.nav.show(p);
                    self.nav.row = self.rows(p, full, cx).iter().position(|row| row.enabled)
                }
            }
            "left" if narrow && self.nav.panel == Some(Panel::Top) => {}
            "right" if narrow => {}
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
            _ if !narrow && self.nav.panel.is_none() && ACCESS.contains(&key) => {
                let index = ACCESS.iter().position(|k| *k == key).unwrap();
                self.nav.show(Panel::Group(index));
                self.nav.row = Some(0);
            }
            _ if key.len() == 1 || matches!(key, "backspace" | "delete" | "tab") => {}
            _ => return false,
        }
        true
    }
    pub(crate) fn emphasis_key(&self, key: &Keystroke, w: &Window, cx: &App) -> bool {
        key.modifiers == Modifiers::control()
            && matches!(key.key.as_str(), "b" | "i" | "u")
            && self.current().is_some_and(Tab::instant)
            && self.markdown_focused(w, cx)
    }
    pub fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.ai.end_press();
        self.nav.alt = false;
        if self.alias.is_some() {
            match event.keystroke.key.as_str() {
                "enter" | "escape" => {
                    self.finish_alias(event.keystroke.key == "enter", true, w, cx);
                    cx.stop_propagation();
                    w.prevent_default()
                }
                _ => {}
            }
            return;
        }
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
        } else if k == "escape"
            && !self.nav.revealed
            && (self.clear_filter(w, cx) || self.close_snapshot(w, cx))
        {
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
            && let Some(i) = self.ai.focused_chat(w, cx)
        {
            if !self.ai.composer_focused(i, w, cx) {
                // Ctrl+Enter in an embedded answer belongs to that control.
                return;
            }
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
            if self.emphasis_key(&event.keystroke, w, cx) {
                if !event.is_held && !self.tabs[self.active].sequence.multiple() {
                    self.markdown_key(&event.keystroke, w, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
                return;
            }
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
                ("i", false) => {
                    let Some(i) = self.focused_pdf(w, cx) else {
                        return;
                    };
                    if !event.is_held {
                        let pages = &mut self.tabs[i].pages;
                        pages.temporary_inversion = !pages.temporary_inversion;
                        cx.notify()
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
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
                ("b", false)
                    if !(self.current().is_some_and(Tab::instant)
                        && self.markdown_focused(w, cx)) =>
                {
                    Cmd::Sidebar
                }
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
            && matches!(
                k,
                "home" | "end" | "left" | "right" | "up" | "down" | "pageup" | "pagedown"
            )
            && let Some(i) = self.focused_pdf(w, cx)
            && self.tabs[i].pages.key(k, w, cx)
        {
            self.paper_scroll(i, w, cx);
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
    fn title_contents<B: ParentElement>(&self, bar: B, narrow: bool, cx: &mut Context<Self>) -> B {
        let p = self.p;
        let mut bar = bar.child(
            div()
                .on_mouse_up(MouseButton::Right, cx.listener(Self::system_menu))
                .child(img(self.logo.clone()).size(px(24.))),
        );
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
                    .when(
                        if narrow {
                            self.nav.panel.is_some()
                        } else {
                            self.nav.group == Some(i)
                        },
                        |d| d.bg(p.hover).text_color(p.ink),
                    )
                    .hover(move |d| d.bg(p.hover).text_color(p.ink))
                    .child(if narrow { "☰" } else { *name })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.nav.panel == Some(panel) || (narrow && this.nav.panel.is_some()) {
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
        bar.child(self.caption_view(cx))
    }
    pub fn title(&self, narrow: bool, fullscreen: bool, cx: &mut Context<Self>) -> AnyElement {
        let p = self.p;
        if fullscreen {
            // In fullscreen all caption actions are client input. Native
            // HTMAXBUTTON would zoom the HWND without leaving fullscreen.
            return div()
                .flex()
                .items_center()
                .pl(px(12.))
                .h(px(BAR))
                .flex_none()
                .bg(p.panel)
                .border_b_1()
                .border_color(p.line)
                .map(|bar| self.title_contents(bar, narrow, cx))
                .child(self.fullscreen_buttons(cx))
                .into_any_element();
        }
        let bar = TitleBar::new()
            .h(px(BAR))
            .bg(p.panel)
            .on_close_window(cx.listener(|this, _, w, cx| this.run(Cmd::Exit, w, cx)));
        self.title_contents(bar, narrow, cx).into_any_element()
    }
    pub fn popup(&self, panel: Panel, w: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let width = f32::from(w.viewport_size().width);
        let narrow = width < NARROW;
        let group = self.nav.group.unwrap_or_default();
        let paired = !narrow && panel.sub();
        let size = if narrow {
            420.0_f32.min(width - 12.)
        } else {
            260.
        };
        let base = Sheet {
            x: if narrow {
                6.
            } else {
                (36. + 70. * group as f32).min(width - size - 6.)
            },
            y: BAR,
            width: size,
            parent: paired,
        };
        let rows = self.rows(panel, w.is_fullscreen(), cx);
        let mut layers = vec![];
        let mut target = base;
        if paired {
            let parent = Panel::Group(group);
            let list = self.rows(parent, w.is_fullscreen(), cx);
            let height = |r: &Row| if r.cmd.is_none() { 9. } else { 28. };
            let offset = list
                .iter()
                .take_while(|r| r.cmd != Some(Cmd::Panel(panel)))
                .map(height)
                .sum::<f32>()
                + f32::from(self.nav.scroll[0].offset().y);
            target = base.cascade(
                width,
                f32::from(w.viewport_size().height),
                if panel == Panel::Recent { 560. } else { 260. },
                offset,
                10. + rows.iter().map(height).sum::<f32>(),
            );
            layers.push(self.sheet(parent, list, base, w, cx).into_any_element());
        }
        layers.push(self.sheet(panel, rows, target, w, cx).into_any_element());
        layers
    }
    fn sheet(
        &self,
        panel: Panel,
        rows: Vec<Row>,
        placement: Sheet,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = self.p;
        let narrow = w.viewport_size().width < px(NARROW);
        let selected = if placement.parent {
            self.nav.parent_row
        } else {
            self.nav.row
        };
        let depth = usize::from(panel.sub());
        let back = narrow && panel != Panel::Top;
        div()
            .absolute()
            .top(px(placement.y))
            .left(px(placement.x))
            .w(px(placement.width))
            .occlude()
            .shadow_lg()
            .border_1()
            .border_color(p.line)
            .bg(p.panel)
            .rounded_md()
            .p_1()
            .when(back, |d| {
                let label = match panel {
                    Panel::Top => unreachable!(),
                    Panel::Group(i) => TITLES[i].split('(').next().unwrap(),
                    Panel::Recent => "最近打开",
                    Panel::Themes => "主题",
                    Panel::Chats => "其他",
                    Panel::Export => "导出 PDF",
                };
                d.child(
                    div()
                        .id("menu-back")
                        .flex()
                        .items_center()
                        .gap_2()
                        .h(px(28.))
                        .px_2()
                        .rounded_sm()
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(move |s| s.text_color(p.accent))
                        .child(div().text_size(px(18.)).child("‹"))
                        .child(label)
                        .on_click(cx.listener(|this, _, w, cx| this.run(Cmd::Back, w, cx))),
                )
            })
            .child(
                div()
                    .id(("menu-list", depth))
                    .track_scroll(&self.nav.scroll[depth])
                    .max_h(w.viewport_size().height - px(BAR + 16. + if back { 28. } else { 0. }))
                    .overflow_y_scroll()
                    .children(rows.into_iter().enumerate().map(|(i, r)| {
                        let Some(cmd) = r.cmd else {
                            return div().h(px(1.)).my_1().bg(p.line).into_any_element();
                        };
                        let enabled = r.enabled;
                        let hint = match &cmd {
                            Cmd::Live => Some("修改后自动保存并编译".to_owned()),
                            Cmd::Visit(path) => Some(path.display().to_string()),
                            Cmd::Chat(index) => self.ai.recent_hint(*index),
                            Cmd::Export(index, version) => self.tabs.get(*index).map(|t| {
                                let relative = t
                                    .doc
                                    .path
                                    .strip_prefix(&self.project.root)
                                    .unwrap_or(&t.doc.path);
                                export::entry_hint(
                                    &relative.display().to_string(),
                                    version.as_deref().copied(),
                                )
                            }),
                            _ => None,
                        };
                        let key = if matches!(cmd, Cmd::Panel(_)) {
                            "›"
                        } else {
                            r.key
                        };
                        div()
                            .id(("item", i))
                            .when_some(hint, |d, hint| {
                                d.tooltip(move |w, cx| {
                                    gpui_component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                                })
                            })
                            .flex()
                            .items_center()
                            .h(px(28.))
                            .px_2()
                            .rounded_sm()
                            .text_color(if enabled { p.ink } else { p.disabled })
                            .when(selected == Some(i) && enabled, |d| d.bg(p.hover))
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
                                let submenu = match &cmd {
                                    Cmd::Panel(sub) if !narrow && sub.sub() => Some(*sub),
                                    _ => None,
                                };
                                // A compact menu replaces its parent at the same position.
                                // Repainting a new row under a stationary pointer must not
                                // steal the initial or restored keyboard selection.
                                d.when(narrow, |d| {
                                    d.on_mouse_move(cx.listener(move |this, _, _, cx| {
                                        if this.nav.row != Some(i) {
                                            this.nav.row = Some(i);
                                            cx.notify()
                                        }
                                    }))
                                })
                                .when(!narrow, |d| {
                                    d.on_hover(cx.listener(move |this, over, _, cx| {
                                        if !*over {
                                            return;
                                        }
                                        if let Some(sub) = submenu {
                                            if this.nav.panel != Some(sub) {
                                                this.nav.row = Some(i);
                                                this.nav.show(sub);
                                                cx.notify()
                                            }
                                        } else {
                                            if placement.parent {
                                                this.nav.back(false)
                                            }
                                            if placement.parent || this.nav.row != Some(i) {
                                                this.nav.row = Some(i);
                                                cx.notify()
                                            }
                                        }
                                    }))
                                })
                                .on_click(
                                    cx.listener(move |this, _, w, cx| this.run(cmd.clone(), w, cx)),
                                )
                            })
                            .into_any_element()
                    })),
            )
            .child(
                gpui_component::scroll::Scrollbar::vertical(&self.nav.scroll[depth])
                    .id(("menu-scroll", depth)),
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

#[::core::prelude::v1::test]
fn only_an_uninterrupted_alt_gesture_can_toggle_the_menu() {
    let mut nav = Navigation::default();
    let alt = Modifiers {
        alt: true,
        ..Default::default()
    };
    let empty = Modifiers::default();
    for second in [
        Modifiers { shift: true, ..alt },
        Modifiers {
            control: true,
            ..alt
        },
        Modifiers {
            platform: true,
            ..alt
        },
    ] {
        for m in [alt, second, alt, empty, second, alt, empty] {
            assert!(!nav.change_modifiers(m))
        }
    }
    assert!(!nav.change_modifiers(alt));
    nav.close();
    assert!(!nav.change_modifiers(empty));
    assert!(!nav.change_modifiers(alt));
    assert!(nav.change_modifiers(empty));
}
