//! The explorer indexes metadata only. Source buffers are loaded on demand.
pub mod priority;
use super::*;
use gpui_component::{
    Sizable,
    input::{Input, InputEvent, InputState},
};
use gpui_kit_assets::IconName;
use std::{fs, ops::Range, process::Command};

struct File {
    path: PathBuf,
    name: String,
    dir: bool,
    depth: usize,
    parent: Option<usize>,
}
fn catalog(root: &Path) -> Vec<File> {
    let mut files = vec![];
    let mut pending = vec![(root.to_owned(), None, 0)];
    while let Some((dir, parent, depth)) = pending.pop() {
        let Ok(items) = fs::read_dir(&dir) else {
            continue;
        };
        let mut items = items
            .flatten()
            .filter_map(|item| {
                let meta = item.metadata().ok()?;
                let name = item.file_name().to_string_lossy().into_owned();
                let path = item.path();
                Some((
                    File {
                        path,
                        name,
                        dir: meta.is_dir(),
                        depth,
                        parent,
                    },
                    latex::reparse(&meta),
                ))
            })
            .collect::<Vec<_>>();
        items.sort_by_cached_key(|(f, _)| (!f.dir, f.name.to_lowercase()));
        let mut dirs = vec![];
        for (file, link) in items {
            if file.dir && !link {
                dirs.push((file.path.clone(), Some(files.len()), depth + 1))
            }
            files.push(file)
        }
        pending.extend(dirs.into_iter().rev());
    }
    files
}
#[derive(Default)]
pub struct Project {
    pub monitor: Option<watch::Monitor>,
    pub index: sidebar::Index,
    pub sidebar_width: f32,
    pub root: PathBuf,
    pub name: String,
    pub rail: rail::Rail,
    pub primary: Option<usize>,
    pub active_entry: Option<usize>,
    pub priority: Vec<PathBuf>,
    files: Vec<File>,
    expanded: HashSet<PathBuf>,
    visible: Vec<usize>,
    pinned: Vec<usize>,
    query: String,
    filter: Option<Entity<InputState>>,
    subscription: Option<Subscription>,
    task: Option<Task<()>>,
    preview: Option<Task<()>>,
    scroll: UniformListScrollHandle,
}

impl Project {
    pub fn label(&self) -> std::borrow::Cow<'_, str> {
        if self.name.is_empty() {
            self.root.file_name().unwrap_or_default().to_string_lossy()
        } else {
            self.name.as_str().into()
        }
    }
    fn load_name(root: &Path) -> Option<String> {
        let path = storage::project_file(root, "project.json").ok()?;
        if fs::metadata(&path).ok()?.len() > 16384 {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        let data: serde_json::Value =
            serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))
                .ok()?;
        Some(data.get("Name")?.as_str()?.trim().into())
    }
    pub fn new(root: &Path, w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let filter = cx.new(|cx| InputState::new(w, cx).placeholder("搜索文件名…"));
        let subscription = cx.subscribe(&filter, |this, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) && this.project.filter.as_ref() == Some(&field) {
                this.project.query = field.read(cx).value().trim().to_lowercase();
                this.project.rebuild();
                this.project.scroll.scroll_to_item(0, ScrollStrategy::Top);
                cx.notify()
            }
        });
        let mut project = Self {
            root: root.to_owned(),
            name: Self::load_name(root).unwrap_or_default(),
            rail: rail::Rail::open(root),
            index: sidebar::Index::new(w, cx),
            sidebar_width: sidebar::DEFAULT_WIDTH,
            filter: Some(filter),
            ..Default::default()
        };
        project.subscription = Some(subscription);
        project
    }
    fn rebuild(&mut self) {
        self.visible.clear();
        let mut children = vec![vec![]; self.files.len() + 1];
        let mut selected = vec![false; self.files.len()];
        for (i, f) in self.files.iter().enumerate() {
            children[f.parent.unwrap_or(self.files.len())].push(i);
            if !self.query.is_empty() && !f.dir && f.name.to_lowercase().contains(&self.query) {
                let mut cur = Some(i);
                while let Some(idx) = cur {
                    if selected[idx] {
                        break;
                    }
                    selected[idx] = true;
                    cur = self.files[idx].parent;
                }
            }
        }
        self.pinned.clear();
        if !self.priority.is_empty() {
            let by_path = self
                .files
                .iter()
                .enumerate()
                .filter(|(_, f)| !f.dir)
                .map(|(i, f)| (f.path.to_string_lossy().to_lowercase(), i))
                .collect::<std::collections::HashMap<_, _>>();
            for path in &self.priority {
                if let Some(&i) =
                    by_path.get(&self.root.join(path).to_string_lossy().to_lowercase())
                {
                    self.pinned.push(i)
                }
            }
        }
        let mut pending = children
            .last()
            .unwrap()
            .iter()
            .copied()
            .rev()
            .collect::<Vec<_>>();
        while let Some(i) = pending.pop() {
            let file = &self.files[i];
            if !self.query.is_empty() && !selected[i] {
                continue;
            }
            self.visible.push(i);
            if file.dir && (!self.query.is_empty() || self.expanded.contains(&file.path)) {
                pending.extend(children[i].iter().rev())
            }
        }
    }
    fn priority(&self, p: &Path) -> bool {
        self.priority
            .iter()
            .any(|file| storage::same(&self.root.join(file), p))
    }
}
pub fn reveal(path: &Path) -> Result<()> {
    anyhow::ensure!(path.exists(), "文件或文件夹已不存在");
    let exe = PathBuf::from(
        std::env::var_os("WINDIR").ok_or_else(|| anyhow::anyhow!("找不到 Windows 目录"))?,
    )
    .join("explorer.exe");
    Command::new(exe).arg("/select,").arg(path).spawn()?;
    Ok(())
}
impl Workspace {
    pub fn promote(&mut self, i: usize) {
        let t = &mut self.tabs[i];
        if t.inputs.is_none() {
            t.inputs = Some(latex::Inputs::scan(
                &self.project.root,
                &t.doc.path,
                &t.doc.text,
            ));
        }
        self.project.primary.get_or_insert(i);
        self.project.active_entry = Some(i);
    }
    pub fn primary_entry(&self) -> Option<usize> {
        self.project.primary
    }
    pub fn entry_for(&self, i: usize) -> Option<usize> {
        let t = self.tabs.get(i)?;
        if t.is_entry() {
            return Some(i);
        }
        let includes = |tab: &Tab| {
            tab.inputs
                .as_ref()
                .is_some_and(|set| set.contains(&t.doc.path))
        };
        self.project
            .active_entry
            .filter(|&n| includes(&self.tabs[n]))
            .or_else(|| self.tabs.iter().position(includes))
            .or_else(|| {
                if storage::markdown(&t.doc.path) {
                    return None;
                }
                self.project.active_entry.or(self.project.primary)
            })
    }
    /// An edit can invalidate several PDFs even though only one is targeted
    /// by live typesetting. Include macro inputs from the last recorder.
    pub(crate) fn invalidate_source(&mut self, slot: usize) {
        let fallback = self.entry_for(slot);
        let (left, rest) = self.tabs.split_at_mut(slot);
        let Some((source, right)) = rest.split_first_mut() else {
            return;
        };
        source.revision += 1;
        for (i, tab) in left.iter_mut().enumerate().chain((slot + 1..).zip(right)) {
            if Some(i) == fallback
                || tab
                    .inputs
                    .as_ref()
                    .is_some_and(|set| set.contains(&source.doc.path))
            {
                tab.revision += 1;
            }
        }
    }
    pub fn load_source(
        &mut self,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| storage::same(&t.doc.path, path))
        {
            return Ok(i);
        }
        anyhow::ensure!(
            latex::safe(&self.project.root, path),
            "文件不在项目目录内或路径中包含符号链接"
        );
        let doc = Document::load(path)?;
        Ok(self.attach(doc, w, cx))
    }
    pub fn open_source(
        &mut self,
        path: &Path,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let name = path.strip_prefix(&self.project.root)?;
        // A later file click or closing the project cancels an outstanding preview.
        self.project.preview = None;
        if path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("svg"))
        {
            anyhow::ensure!(
                latex::safe(&self.project.root, path),
                "文件不在项目目录内或路径中包含符号链接"
            );
            let title = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let load =
                image_preview::Decoded::load(image_preview::Location::Local(path.to_owned()), cx);
            let work = cx.background_spawn(load);
            self.project.preview = Some(cx.spawn_in(w, async move |this, cx| {
                let picture = work.await;
                let _ = this.update_in(cx, |this, w, cx| {
                    if let Some(picture) = picture {
                        image_preview::open(picture, title, w, cx)
                    } else {
                        this.message = format!("无法预览 SVG：{title}");
                        cx.notify()
                    }
                });
            }));
            return Ok(());
        }
        if !storage::editable(path) {
            self.message = format!("项目资源：{}", name.display());
            return Ok(());
        }
        anyhow::ensure!(
            !name
                .components()
                .any(|s| s.as_os_str().to_string_lossy().starts_with('.')),
            "无法打开项目中的隐藏文件"
        );
        let i = self.load_source(path, w, cx)?;
        self.activate(Key::Source(i), w, cx);
        Ok(())
    }
    pub fn scan_directory(&mut self, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            return;
        }
        let root = self.project.root.clone();
        let work = cx.background_spawn(async move { catalog(&root) });
        self.project.task = Some(cx.spawn(async move |weak, cx| {
            let files = work.await;
            let _ = weak.update(cx, |this, cx| {
                this.tab_menu = None;
                this.project.files = files;
                this.project.rebuild();
                this.project.task = None;
                cx.notify()
            });
        }));
    }
    pub fn file_commands(&self, i: Option<usize>) -> Vec<(&'static str, Cmd, bool)> {
        let mut items = vec![];
        let file = i.and_then(|idx| self.project.files.get(idx));
        let path = file.map_or(&self.project.root, |f| &f.path);
        if let Some(f) = file
            && !f.dir
        {
            if storage::tex(path) {
                items.push(("作为主文件打开", Cmd::Entry(path.clone()), true))
            }
            items.push(("重命名", Cmd::Rename(path.clone()), path.is_file()));
            items.push((
                if self.project.priority(path) {
                    "取消优先显示"
                } else {
                    "优先显示"
                },
                Cmd::Priority(path.clone()),
                path.is_file(),
            ));
        }
        items.push((
            "在资源管理器中显示",
            Cmd::Reveal(path.clone()),
            path.exists(),
        ));
        items
    }
    fn file_row(&self, i: usize, priority: bool, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.p;
        let f = &self.project.files[i];
        let path = f.path.clone();
        let active = self
            .current()
            .is_some_and(|t| storage::same(&path, &t.doc.path));
        let directory = f.dir;
        let is_primary = self
            .primary_entry()
            .is_some_and(|n| storage::same(&self.tabs[n].doc.path, &path));
        let icon = if directory {
            if !self.project.query.is_empty() || self.project.expanded.contains(&path) {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            }
        } else if priority {
            IconName::Bookmark
        } else {
            IconName::FileText
        };
        div()
            .id(("path", i * 2 + usize::from(priority)))
            .when(!directory && !priority, |d| {
                d.on_drag(
                    priority::Link(path.clone(), p, Point::default()),
                    |link, offset, _, cx| {
                        cx.new(|_| priority::Link(link.0.clone(), link.1, offset))
                    },
                )
            })
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .pl(px(8. + if priority { 0. } else { f.depth as f32 * 14. }))
            .pr_1()
            .h(px(28.))
            .rounded_sm()
            .when(active, |d| d.bg(p.selected))
            .hover(move |d| d.bg(p.hover))
            .child(editor::icon(icon).text_color(if priority { p.accent } else { p.muted }))
            .child(div().flex_1().truncate().child(f.name.clone()))
            .when(is_primary, |d| {
                d.child(div().text_size(px(11.)).text_color(p.muted).child("主文件"))
            })
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                    this.file_popup(Some(i), e.position, cx)
                }),
            )
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                if directory {
                    if !this.project.expanded.remove(&path) {
                        this.project.expanded.insert(path.clone());
                    }
                    this.project.rebuild();
                    cx.notify()
                } else {
                    this.run(Cmd::File(path.clone()), w, cx)
                }
            }))
    }
    pub fn clear_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.side == 3 && self.project.index.clear_bookmark_filter(w, cx) {
            return true;
        }
        let Some(filter) = &self.project.filter else {
            return false;
        };
        if !filter.read(cx).focus_handle(cx).is_focused(w) || filter.read(cx).value().is_empty() {
            return false;
        }
        self.reset_filter(w, cx);
        true
    }
    fn reset_filter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(field) = &self.project.filter {
            field.update(cx, |f, cx| {
                f.set_value("", w, cx);
                f.focus(w, cx)
            });
            self.project.query.clear();
            self.project.rebuild();
            self.project.scroll.scroll_to_item(0, ScrollStrategy::Top);
            cx.notify()
        }
    }
    pub fn file_panel(&self, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let title = self.project.label().into_owned();
        let filter = self.project.filter.as_ref().unwrap();
        let mut header = div().flex().items_center().h(px(36.)).px_2().gap_1().child(
            div()
                .id("project-root")
                .truncate()
                .flex_1()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title)
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(|this, e: &MouseUpEvent, _, cx| {
                        this.file_popup(None, e.position, cx)
                    }),
                ),
        );
        for (id, label, expand) in [("expand", "﹀", true), ("collapse", "︿", false)] {
            header = header.child(
                div()
                    .id(id)
                    .size(px(22.))
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(p.muted)
                    .hover(move |d| d.bg(p.hover))
                    .child(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let project = &mut this.project;
                        project.expanded.clear();
                        if expand {
                            project.expanded.extend(
                                project
                                    .files
                                    .iter()
                                    .filter(|f| f.dir)
                                    .map(|f| f.path.clone()),
                            )
                        }
                        project.rebuild();
                        cx.notify()
                    })),
            )
        }
        let rows = self.project.visible.len();
        let search = div()
            .flex()
            .items_center()
            .h(px(28.))
            .px_1()
            .mb_1()
            .rounded_sm()
            .border_1()
            .border_color(p.line)
            .bg(p.bg)
            .child(editor::icon(IconName::Search).text_color(p.muted))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(filter)
                        .small()
                        .bordered(false)
                        .appearance(false)
                        .aria_label("搜索文件名"),
                ),
            )
            .when(!filter.read(cx).value().is_empty(), |d| {
                d.child(
                    div()
                        .id("clear-filter")
                        .px_1()
                        .child("×")
                        .hover(move |d| d.bg(p.hover))
                        .on_click(cx.listener(|this, _, w, cx| this.reset_filter(w, cx))),
                )
            });
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .h_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .px_1()
            .child(header)
            .child(search)
            .child(self.priority_panel(cx))
            .when(rows == 0, |d| {
                d.child(
                    div()
                        .p_2()
                        .text_color(p.muted)
                        .child(if self.project.task.is_some() {
                            "正在读取目录…"
                        } else if self.project.query.is_empty() {
                            "目录为空"
                        } else {
                            "没有匹配的文件"
                        }),
                )
            })
            .child(
                uniform_list(
                    "files",
                    rows,
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range
                            .map(|row| this.file_row(this.project.visible[row], false, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.project.scroll)
                .flex_1()
                .min_h_0(),
            )
            .child(gpui_component::scroll::Scrollbar::vertical(
                &self.project.scroll,
            ))
    }
}
