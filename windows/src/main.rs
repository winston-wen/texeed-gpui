#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ai;
mod autopan;
mod crop;
mod diagnostics;
mod dock;
mod history;
mod image_preview;
mod latex;
mod markdown;
mod math;
mod pan;
mod panes;
mod pdfium;
mod printing;
mod project;
mod rail;
mod rename;
mod sidebar;
use dock::{Key, Scope};
#[cfg(feature = "window-capture")]
mod capture;
mod commands;
mod completion;
mod dialogs;
mod editor;
#[cfg(test)]
mod emoji_tests;
mod encoding;
mod engine;
mod export;
mod find;
mod menu;
mod options;
mod pages;
mod palette;
mod safe_path;
mod source;
mod storage;
mod synctex;
mod syntax;
mod title;
mod typeset;
mod typing;
mod watch;
mod welcome;
mod zoom;

use gpui::{prelude::*, *};
use gpui_component::{
    Root, TitleBar,
    input::{self, Editor, EditorState, Position},
};
use menu::{BAR, Cmd, NARROW, Navigation, Panel};
use palette::Palette;
use rfd::AsyncFileDialog as FileDialog;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};
use storage::{Document, Settings};

gpui_kit_assets::icon_assets!(
    ShellIcons,
    [
        ListTree,
        Files,
        Search,
        Bookmark,
        Tag,
        ListChecks,
        CornerRightUp,
        ListEnd,
        FileText,
        Eye,
        EyeOff,
        ChevronDown,
        ChevronRight
    ]
);
struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(data) = ShellIcons.load(path)? {
            return Ok(Some(data));
        }
        gpui_kit_assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = gpui_kit_assets::Assets.list(path)?;
        all.extend(ShellIcons.list(path)?);
        all.sort();
        all.dedup();
        Ok(all)
    }
}
fn main() {
    gpui_platform::application().with_assets(Assets).run(|cx| {
        gpui_component::init(cx);
        gpui_component::set_locale("zh-CN");
        let settings = Settings::read(&storage::home());
        let error = settings
            .as_ref()
            .err()
            .map(|e| format!("配置文件读取失败，已暂停写入。{e:#}"));
        let mut settings = settings.unwrap_or_default();
        let definition = palette::themes::load(&settings.theme_id).unwrap_or_else(|_| {
            settings.theme_id = palette::DARK.into();
            palette::themes::builtin(palette::DARK)
        });
        let p = Palette::install(definition, cx);
        let bounds = Bounds::centered(None, size(px(1440.), px(920.)), cx);
        let background =
            cfg!(debug_assertions) && std::env::var_os("TEXEED_GPUI_TEST_BACKGROUND").is_some();
        #[cfg(feature = "window-capture")]
        if background && let Ok(v) = std::env::var("TEXEED_GPUI_TEST_MOTION") {
            cx.set_reduce_motion(v == "off");
        }
        let options = WindowOptions {
            focus: !background,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(280.), px(320.))),
            ..TitleBar::window_options()
        };
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let window = cx.open_window(options, move |w, cx| {
            w.set_window_title("TeXeed");
            let view = cx.new(|cx| {
                let mut state = Workspace {
                    p,
                    editor_font: options::editor_font(&settings, cx),
                    settings,
                    writable: error.is_none(),
                    message: error.unwrap_or_default(),
                    focus: cx.focus_handle(),
                    prev: cx.focus_handle().tab_stop(true),
                    next: cx.focus_handle().tab_stop(true),
                    recents: Default::default(),
                    logo: Arc::new(Image::from_bytes(
                        ImageFormat::Png,
                        include_bytes!("../assets/TeXeed.png").to_vec(),
                    )),
                    tutorial: false,
                    selected: HashSet::new(),
                    alias: None,
                    fullscreen_hint: None,
                    nav: Navigation::default(),
                    tabs: vec![],
                    active: 0,
                    layout: Default::default(),
                    gesture: None,
                    pan: Default::default(),
                    auto: None,
                    tab_menu: None,
                    confirming: false,
                    discard: false,
                    history_writable: true,
                    frame: Default::default(),
                    project: project::Project::default(),
                    ai: Default::default(),
                    sidebar: true,
                    side: 0,
                    navigation: None,
                    follow: Default::default(),
                    building: None,
                    pending: Default::default(),
                };
                cx.observe_window_bounds(w, |this: &mut Workspace, w, cx| {
                    this.frame.observe(w);
                    if this.ai.dismiss_math() {
                        cx.notify()
                    }
                })
                .detach();
                cx.observe_window_activation(w, |this: &mut Workspace, w, cx| {
                    this.nav.alt_down = w.modifiers().alt;
                    this.nav.alt = false;
                    if !w.is_window_active() {
                        this.finish_alias(true, false, w, cx);
                        this.nav.close();
                        this.ai.dismiss_math();
                        this.cancel_pointer();
                        cx.notify()
                    }
                })
                .detach();
                w.focus(&state.focus, cx);
                if let Some(path) = std::env::args_os()
                    .skip(1)
                    .map(PathBuf::from)
                    .find(|p| storage::supported(p))
                {
                    state.run(Cmd::Visit(path), w, cx);
                }
                state
            });
            let weak = view.downgrade();
            #[cfg(feature = "window-capture")]
            if cfg!(debug_assertions)
                && (background || std::env::var_os("TEXEED_GPUI_PRIVATE_DESKTOP").is_some())
                && std::env::var("TEXEED_GPUI_CAPTURE").as_deref() == Ok("d3d")
            {
                capture::watch_frame_requests(w, cx, weak.clone());
            }
            let id = w.window_handle();
            cx.intercept_keystrokes(move |event, w, cx| {
                if id == w.window_handle() {
                    let _ = weak.update(cx, |workspace, cx| {
                        workspace.navigation = None;
                        if workspace
                            .current()
                            .is_some_and(|t| t.editor.read(cx).focus_handle(cx).is_focused(w))
                        {
                            workspace.start_source(workspace.active)
                        }
                        workspace.source_key(event, w, cx)
                    });
                }
            })
            .detach();
            let weak = view.downgrade();
            w.on_window_should_close(cx, move |w, cx| {
                weak.update(cx, |this, cx| this.finish(None, w, cx))
                    .unwrap_or(true)
            });
            cx.new(|cx| Root::new(view, w, cx))
        });
        cx.spawn(async move |cx| {
            window.await.expect("无法创建 TeXeed 窗口");
            if !background {
                cx.update(|cx| cx.activate(true));
            }
        })
        .detach();
    })
}

struct Tab {
    doc: Document,
    markdown: Option<markdown::Page>,
    inputs: Option<latex::Inputs>,
    editor: Entity<EditorState>,
    find: Option<find::Fields>,
    _changes: Subscription,
    _completion: Subscription,
    _watch: Subscription,
    sequence: typing::Sequence,
    _blur: Subscription,
    restoring: Option<Task<()>>,
    timer: Option<Task<()>>,
    revision: u64,
    dirty: bool,
    pdf: Option<typeset::Pdf>,

    failed: bool,
    log: String,
    show_log: bool,
    output: diagnostics::Output,
    pages: pages::Navigation,
}
impl Tab {
    fn is_entry(&self) -> bool {
        self.inputs.is_some()
    }
    fn name(&self) -> String {
        self.doc
            .path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }
}
enum SaveScope {
    All,
    Document(usize),
    Compile,
}
#[derive(Clone)]
enum Destination {
    Open(PathBuf, bool),
    Reload,
}
struct Workspace {
    confirming: bool,
    discard: bool,
    project: project::Project,
    ai: ai::Session,
    p: Palette,
    editor_font: Font,
    settings: Settings,
    writable: bool,
    focus: FocusHandle,
    prev: FocusHandle,
    next: FocusHandle,
    recents: welcome::Recents,
    logo: Arc<Image>,
    tutorial: bool,
    selected: HashSet<PathBuf>,
    alias: Option<title::Alias>,
    fullscreen_hint: Option<Entity<title::FullscreenHint>>,
    nav: Navigation,
    message: String,
    tabs: Vec<Tab>,
    active: usize,
    layout: dock::Layout,
    gesture: Option<panes::Gesture>,
    pan: pan::Pan,
    auto: Option<autopan::AutoScroll>,
    tab_menu: Option<panes::Popup>,
    history_writable: bool,
    frame: history::Frame,
    sidebar: bool,
    side: usize,
    navigation: Option<Task<()>>,
    follow: synctex::follow::Follow,
    building: Option<typeset::Running>,
    pending: typeset::Pending,
}

impl Workspace {
    fn save_sources(&mut self, scope: SaveScope, cx: &App) -> Result<()> {
        let mut batch = vec![];
        for (i, t) in self.tabs.iter().enumerate() {
            if !t.dirty {
                continue;
            }
            let include = match scope {
                SaveScope::All => true,
                SaveScope::Document(n) => i == n,
                SaveScope::Compile => {
                    !storage::markdown(&t.doc.path)
                        || self.tabs.iter().any(|e| {
                            e.inputs
                                .as_ref()
                                .is_some_and(|set| set.contains(&t.doc.path))
                        })
                }
            };
            if include {
                batch.push(i)
            }
        }
        let mut edits = vec![];
        let mut next = batch.iter().copied().peekable();
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if next.next_if_eq(&i).is_some() {
                edits.push((&mut t.doc, t.editor.read(cx).value().to_string()))
            }
        }
        storage::save_batch(&self.project.root, edits)?;
        for i in batch {
            self.tabs[i].dirty = false
        }
        Ok(())
    }
    fn caption(&self) -> String {
        if self.tabs.is_empty() {
            return "TeXeed".into();
        }
        let name = self.project.label();
        format!(
            "{}{name} — TeXeed",
            if self.tabs.iter().any(|t| t.dirty) {
                "● "
            } else {
                ""
            }
        )
    }
    fn editor_index(&self) -> Option<usize> {
        self.layout.visible_editor(self.last_source())
    }
    fn editor_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.editor_index()?)
    }
    fn current(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }
    fn markdown_focused(&self, w: &Window, cx: &App) -> bool {
        self.current().is_some_and(|t| {
            storage::markdown(&t.doc.path) && t.editor.read(cx).focus_handle(cx).is_focused(w)
        })
    }
    // A synchronous Win32 dialog would pump nested GPUI tasks while the
    // application is mutably borrowed (e.g. a blinking text cursor).
    fn confirm_changes(
        &mut self,
        target: Option<Destination>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_component::{
            WindowExt,
            button::{Button, ButtonVariants},
            h_flex,
        };
        self.confirming = true;
        let view = cx.weak_entity();
        w.open_dialog(cx, move |d, _, _| {
            let owner = view.clone();
            let mut choices = h_flex().gap_2().justify_end();
            for (idx, label) in ["取消", "不保存", "保存"].into_iter().enumerate() {
                let view = view.clone();
                let next = target.clone();
                choices = choices.child(
                    Button::new(label)
                        .label(label)
                        .when(idx == 2, |b| b.primary())
                        .on_click(move |_, w, cx| {
                            w.close_dialog(cx);
                            let _ = view.update(cx, |this, cx| {
                                this.confirming = false;
                                if idx == 0 {
                                    return;
                                }
                                if idx == 2
                                    && let Err(e) = this.save_sources(SaveScope::All, cx)
                                {
                                    this.message = format!("无法保存。{e:#}");
                                    cx.notify();
                                    return;
                                }
                                this.discard = idx == 1;
                                if let Some(target) = &next {
                                    if let Err(e) = this.switch(target.clone(), w, cx) {
                                        this.message = format!("{e:#}")
                                    }
                                } else if this.finish(None, w, cx) {
                                    w.remove_window()
                                }
                                this.discard = false;
                                cx.notify()
                            });
                        }),
                );
            }
            d.title("未保存的修改")
                .width(px(420.))
                .overlay_closable(false)
                .child("保存当前工作区中的修改？")
                .child(choices)
                .on_close(move |_, _, cx| {
                    let _ = owner.update(cx, |this, _| this.confirming = false);
                })
        });
    }
    fn finish(
        &mut self,
        target: Option<Destination>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.finish_alias(true, false, w, cx);
        if !self.finish_history_rename(cx) {
            return false;
        }
        if matches!(target, Some(Destination::Reload)) && self.ai.shell.is_some() {
            self.message = "请等待项目命令结束后再重新加载。".into();
            cx.notify();
            return false;
        }
        self.ai.save_positions(cx);
        if let Err(e) = self.ai.flush() {
            self.message = format!("会话草稿未能保存。{e:#}");
            cx.notify();
            return false;
        }
        self.stop_build();
        if !self.discard && self.tabs.iter().any(|t| t.dirty) {
            if !self.confirming {
                self.confirm_changes(target, w, cx)
            }
            return false;
        }
        self.frame.observe(w);
        if let Err(e) = self.save_layout(cx) {
            self.history_writable = false;
            self.message = format!("保存分栏失败。{e:#} 再次退出将跳过布局保存。");
            cx.notify();
            return false;
        }
        if let Some((_, stop)) = &self.ai.shell {
            stop.store(true, std::sync::atomic::Ordering::Release);
        }
        self.cancel_pointer();
        true
    }
    fn settings(&mut self, edit: impl FnOnce(&mut Settings)) -> Result<()> {
        anyhow::ensure!(self.writable, "配置文件读取失败，无法保存");
        let mut next = self.settings.clone();
        edit(&mut next);
        next.save(&storage::home())?;
        self.settings = next;
        Ok(())
    }
    fn run(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        self.tab_menu = None;
        if let Cmd::Panel(panel) = cmd {
            self.nav.show(panel)
        } else if cmd == Cmd::Back {
            self.nav.back(w.viewport_size().width < px(NARROW))
        } else {
            self.nav.close();
            self.message.clear();
            if let Err(e) = self.perform(cmd, w, cx) {
                self.message = format!("{e:#}")
            }
        }
        cx.notify()
    }
    fn perform(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        match cmd {
            Cmd::Page(tutorial) => {
                self.tutorial = tutorial;
                w.focus(if tutorial { &self.prev } else { &self.next }, cx)
            }
            Cmd::SelectAll => {
                self.selected = self.settings.recent_projects.iter().cloned().collect()
            }
            Cmd::Clear => self.selected.clear(),
            Cmd::Remove => {
                let selected = self.selected.clone();
                self.settings(|s| s.remove(&selected))?;
                self.selected.clear()
            }
            Cmd::Theme(selection) => {
                let was_inverted = self.settings.invert_pdf_colors;
                let change_pdf = selection.is_some();
                let id = selection.unwrap_or_else(|| self.settings.theme_id.clone());
                let theme = palette::themes::load(&id)?;
                self.settings(|s| {
                    s.theme_id = id;
                    if change_pdf {
                        s.invert_pdf_colors = theme.dark
                    }
                })?;
                self.message = format!("主题：{}", theme.name);
                self.p = Palette::install(theme, cx);
                for t in &mut self.tabs {
                    t.editor
                        .update(cx, |e, cx| syntax::install(e, &t.doc.path, cx));
                    if was_inverted != self.settings.invert_pdf_colors {
                        t.pages.temporary_inversion = false;
                    }
                }
                self.editor_font = options::editor_font(&self.settings, cx);
                self.update_profile_palette(cx)
            }
            Cmd::ThemeFolder => {
                let path = palette::themes::directory()?;
                std::fs::create_dir_all(&path)?;
                std::process::Command::new("explorer.exe")
                    .arg(path)
                    .spawn()?;
            }
            Cmd::Wrap => {
                self.settings(|s| s.word_wrap = !s.word_wrap)?;
                for t in &self.tabs {
                    t.editor
                        .update(cx, |e, cx| e.set_soft_wrap(self.settings.word_wrap, w, cx))
                }
            }
            Cmd::Sidebar => self.sidebar = !self.sidebar,
            Cmd::Side(i) => {
                self.sidebar = self.side != i || !self.sidebar;
                self.side = i;
                if i == 2 && self.sidebar {
                    self.project.index.focus_query(w, cx)
                }
                if i == 1 && self.sidebar {
                    self.scan_directory(cx)
                }
            }
            Cmd::Fullscreen => self.toggle_fullscreen(w, cx),
            Cmd::Live => {
                self.settings(|s| s.live_preview = !s.live_preview)?;
                self.pending.cancel_auto();
                for t in &mut self.tabs {
                    t.timer = None
                }
                if self.settings.live_preview {
                    self.live_project(w, cx)
                }
            }
            Cmd::New | Cmd::Open | Cmd::Separate => self.choose_document(cmd, w, cx),
            Cmd::Visit(path) => self.open(&path, true, w, cx)?,
            Cmd::File(path) => self.open_source(&path, w, cx)?,
            Cmd::Entry(path) => self.open(&path, false, w, cx)?,
            Cmd::Refresh => self.switch(Destination::Reload, w, cx)?,
            Cmd::Reveal(path) => project::reveal(&path)?,
            Cmd::Rename(path) => self.rename_prompt(path, w, cx),
            Cmd::Priority(path) => self.toggle_priority(path, cx)?,
            Cmd::Tab(key) => self.activate(key, w, cx),
            Cmd::Close(key, scope) => self.close_views(key, scope, w, cx),
            Cmd::Exit => {
                if self.finish(None, w, cx) {
                    w.remove_window()
                }
            }
            Cmd::Save | Cmd::Build => self.save_or_compile(cmd == Cmd::Save, w, cx)?,
            Cmd::Stop => {
                let preview = self.building.as_mut().and_then(|task| task.preview.take());
                self.stop_build();
                self.finish_preview(preview, w, cx);
                self.message = "编译已取消".into()
            }
            Cmd::Export(i, version) => {
                if let Some(v) = version {
                    self.choose_export(i, *v, w, cx)
                }
            }
            Cmd::Preview => {
                if let Some(i) = self.primary_entry() {
                    self.activate(Key::Preview(i), w, cx)
                } else if self.tabs.is_empty() {
                    anyhow::bail!("请先打开项目。")
                } else {
                    anyhow::bail!("Markdown 文档在编辑区实时排版。")
                }
            }
            Cmd::Sync => self.locate(None, w, cx)?,
            Cmd::Inverse(i, hit) => self.locate(Some((i, hit)), w, cx)?,
            Cmd::Jump(line) => {
                if let Some(t) = self.current() {
                    t.editor.update(cx, |e, cx| {
                        e.focus(w, cx);
                        e.set_cursor_position(Position::new(line, 0), w, cx)
                    })
                }
            }
            Cmd::Find
            | Cmd::Replace
            | Cmd::Indent
            | Cmd::Outdent
            | Cmd::Mode
            | Cmd::Format
            | Cmd::Table => {
                if let Some(i) = self.editor_index() {
                    if self.layout.focused != Some(Key::Source(i)) {
                        self.activate(Key::Source(i), w, cx)
                    }
                    let t = &self.tabs[i];
                    if cmd == Cmd::Mode && storage::markdown(&t.doc.path) {
                        self.toggle_markdown(self.active, w, cx);
                        return Ok(());
                    }
                    t.editor.read(cx).focus_handle(cx).focus(w, cx);
                    match cmd {
                        Cmd::Table => self.insert_table(w, cx),
                        Cmd::Find | Cmd::Replace => self.find_document(cmd == Cmd::Replace, w, cx),
                        Cmd::Format if storage::markdown(&t.doc.path) => (),
                        _ => t
                            .editor
                            .update(cx, |editor, cx| source::apply(editor, &cmd, w, cx)),
                    }
                }
            }
            Cmd::Ai => self.new_chat(w, cx)?,
            Cmd::Settings => self.options(w, cx),
            Cmd::AiSettings => self.show_ai_settings(w, cx)?,
            Cmd::History => {
                self.load_library(w, cx)?;
                self.activate(Key::History, w, cx)
            }
            Cmd::Chat(i) => self.open_chat(i, w, cx)?,
            Cmd::About | Cmd::Help => self.information(cmd == Cmd::About, w, cx),
            Cmd::Print => self.print_dialog(w, cx)?,
            Cmd::Panel(_) | Cmd::Back => unreachable!("navigation handled in run"),
        }
        Ok(())
    }
    fn button(
        &self,
        label: &'static str,
        cmd: Cmd,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.p;
        let primary = cmd == Cmd::Open;
        div()
            .id(label)
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .h(px(28.))
            .px(px(10.))
            .rounded(px(4.))
            .border_1()
            .border_color(if primary { p.accent } else { p.line })
            .bg(if primary { p.accent } else { p.panel })
            .text_color(if !enabled {
                p.disabled
            } else if primary {
                p.bg
            } else {
                p.ink
            })
            .child(label)
            .when(enabled, |d| {
                // The compact Back row disappears after activation. Keep
                // keyboard input routed to the existing workspace focus.
                d.when(cmd != Cmd::Back, |d| {
                    d.tab_index(0)
                        .focus(move |d| d.border_color(if primary { p.ink } else { p.accent }))
                })
                .cursor_pointer()
                .hover(move |d| {
                    if primary {
                        d.opacity(0.9)
                    } else {
                        d.bg(p.hover)
                    }
                })
                .active(|d| d.opacity(0.7))
                .on_click(cx.listener(move |this, _, w, cx| this.run(cmd.clone(), w, cx)))
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_index(cx);
        self.resume_external(cx);
        let auto = self.auto_layer(w, cx);
        let size = w.viewport_size();
        let width: f32 = size.width.into();
        let narrow = width < NARROW;
        let bar = !w.is_fullscreen() || self.nav.revealed;
        let height = f32::from(size.height) - if bar { BAR } else { 0. };
        let p = self.p;
        let contents = if self.tabs.is_empty() && self.has_settings() {
            self.settings_view(cx)
        } else if self.tabs.is_empty() {
            self.welcome(width, height, w, cx)
        } else {
            self.workspace(width, cx)
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(p.bg)
            .text_color(p.ink)
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .track_focus(&self.focus)
            .tab_group()
            .capture_key_down(cx.listener(Self::key))
            .on_modifiers_changed(cx.listener(Self::modifiers))
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, w, cx| {
                if this.stop_auto(cx) {
                    this.pan.cancel_click(e.button);
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
                this.ai.end_press();
                if this.ai.dismiss_math() {
                    cx.notify()
                }
                this.navigation = None;
                this.nav.alt = false;
                if let Some(t) = this.current() {
                    t.sequence.stop(&t.editor, cx)
                }
            }))
            .capture_any_mouse_up(cx.listener(Self::release_pointer))
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    if this.pan.release(MouseButton::Right) {
                        cx.notify()
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.pan.release(MouseButton::Left) || this.gesture.take().is_some() {
                        cx.notify()
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, w, cx| {
                if e.pressed_button.is_some() && this.multi_move(e.position, None, cx) {
                    cx.stop_propagation();
                    return;
                }
                this.move_fold(e, w, cx);
                if e.dragging() {
                    this.move_pdf_drag(e.position, cx);
                }
                if this.pan.grabbing() {
                    this.pan_move(e.position, w, cx);
                    return;
                }
                if this.gesture.is_some() {
                    this.move_pointer(e, cx);
                    return;
                }
                if w.is_fullscreen()
                    && !this.nav.revealed
                    && e.pressed_button.is_none()
                    && e.position.y >= px(0.)
                    && e.position.y <= px(3.)
                {
                    this.nav.revealed = true;
                    if narrow {
                        this.nav.show(Panel::Top)
                    }
                    cx.notify()
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, w, cx| {
                if let Some(path) = paths.paths().iter().find(|p| storage::supported(p)) {
                    this.run(Cmd::Visit(path.clone()), w, cx)
                }
            }))
            .when(bar, |d| d.child(self.title(narrow, w.is_fullscreen(), cx)))
            .child(contents.on_any_mouse_down(cx.listener(|this, _, _, cx| {
                if this.nav.revealed || this.nav.panel.is_some() {
                    this.nav.close();
                    cx.notify()
                }
            })))
            .when(!self.message.is_empty(), |d| {
                d.child(
                    div()
                        .id("notice")
                        .flex()
                        .items_center()
                        .px_3()
                        .py_2()
                        .bg(p.raised)
                        .child(div().flex_1().child(self.message.clone()))
                        .child("×")
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.message.clear();
                            cx.notify()
                        })),
                )
            })
            .children(self.annotation_layer(cx))
            .children(self.ai.popup_layer())
            .children(self.ai.equation_layer(p, w, cx))
            .when_some(self.nav.panel, |d, panel| {
                d.children(self.popup(panel, w, cx))
            })
            .when_some(self.tab_menu, |d, popup| {
                d.child(self.tab_popup(popup, w, cx))
            })
            .children(self.fullscreen_hint.clone())
            .when_some(self.drag_overlay(w), |d, layer| d.child(layer))
            .children(auto)
            .when(self.pan.grabbing(), |d| {
                d.child(div().absolute().inset_0().cursor(CursorStyle::ClosedHand))
            })
    }
}
