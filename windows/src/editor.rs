use super::*;
use gpui_kit_assets::IconName;
#[derive(Default)]
pub struct Project {
    pub root: PathBuf,
    pub files: Vec<PathBuf>,
}
impl Project {
    fn load(root: &Path) -> Result<Self> {
        let mut files = Vec::new();
        for entry in std::fs::read_dir(root)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_file() && storage::supported(&path) {
                files.push(path)
            }
        }
        files.sort_by_key(|p| p.to_string_lossy().to_lowercase());
        Ok(Self {
            root: root.to_owned(),
            files,
        })
    }
}
fn icon(name: IconName) -> Svg {
    svg().path(name.path()).size(px(16.))
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    line: u32,
    depth: usize,
    title: String,
    kind: usize,
}
fn index(text: &str, markdown: bool) -> Vec<Item> {
    let mut items = vec![];
    let mut fence = None;
    for (line, src) in text.lines().enumerate() {
        let s = src.trim_start();
        let mut add = |kind, depth, title: &str| {
            items.push(Item {
                line: line as u32,
                depth,
                title: title.trim().to_owned(),
                kind,
            })
        };
        if markdown {
            if let Some((c, n)) = fence {
                if s.chars().take_while(|a| *a == c).count() >= n
                    && s.trim_end_matches(c).trim().is_empty()
                {
                    fence = None
                }
                continue;
            }
            if let Some(c @ ('~' | '\x60')) = s.chars().next() {
                let n = s.chars().take_while(|a| *a == c).count();
                if n >= 3 {
                    fence = Some((c, n));
                    continue;
                }
            }
            let title = s.trim_start_matches('#');
            let n = s.len() - title.len();
            if (1..=6).contains(&n) && title.starts_with(char::is_whitespace) {
                add(0, n - 1, title)
            }
        } else {
            let code = s.split_once('%').map_or(s, |(a, b)| {
                if let Some((_, todo)) = b.split_once("TODO") {
                    add(5, 0, todo.trim_start_matches(':'))
                }
                a
            });
            for (depth, name) in [
                "part",
                "chapter",
                "section",
                "subsection",
                "subsubsection",
                "paragraph",
            ]
            .iter()
            .enumerate()
            {
                if let Some(t) = code
                    .strip_prefix('\\')
                    .and_then(|s| s.strip_prefix(name))
                    .and_then(|v| v.trim_start_matches('*').trim_start().strip_prefix('{'))
                    && let Some((title, _)) = t.split_once('}')
                {
                    add(0, depth, title)
                }
            }
            for t in code.split(r"\label{").skip(1) {
                if let Some((label, _)) = t.split_once('}') {
                    add(4, 0, label)
                }
            }
        }
    }
    if let Some(first) = items.iter().filter(|i| i.kind == 0).map(|i| i.depth).min() {
        for i in &mut items {
            i.depth = i.depth.saturating_sub(first)
        }
    }
    items
}
impl Workspace {
    pub fn open(
        &mut self,
        path: &Path,
        separate: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let path = std::path::absolute(path)?;
        let dir = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("无效的文档路径"))?;
        let same_root = !self.tabs.is_empty()
            && (storage::same(dir, &self.project.root)
                || (!separate && path.starts_with(&self.project.root)));
        if same_root
            && let Some(i) = self
                .tabs
                .iter()
                .position(|t| storage::same(&t.doc.path, &path))
        {
            self.activate(i, w, cx);
            return Ok(());
        }
        let doc = Document::load(&path)?;
        let project = Project::load(if same_root { &self.project.root } else { dir })?;
        if !same_root {
            if !self.finish(cx) {
                return Ok(());
            }
            self.tabs.clear();
        }
        self.project = project;
        if !same_root && let Err(e) = self.settings(|s| s.visit(&path)) {
            self.message = format!("{e:#}")
        }
        self.selected.clear();
        let md = storage::markdown(&path);
        let editor = cx.new(|cx| {
            EditorState::new(w, cx)
                .line_number(true)
                .language(if md { "markdown" } else { "latex" })
                .soft_wrap(self.settings.word_wrap)
                .default_value(doc.text.clone())
        });
        let changes = cx.subscribe_in(
            &editor,
            w,
            |this, editor, event: &input::InputEvent, w, cx| {
                if !matches!(event, input::InputEvent::Change) {
                    return;
                }
                let Some(i) = this.tabs.iter().position(|t| t.editor == *editor) else {
                    return;
                };
                let t = &mut this.tabs[i];
                let text = editor.read(cx).value();
                t.revision += 1;
                t.dirty = text.as_ref() != t.doc.text;
                t.items = index(&text, storage::markdown(&t.doc.path));
                w.set_window_title(&this.caption());
                this.live(i, w, cx);
                cx.notify()
            },
        );
        let items = index(&doc.text, md);
        self.tabs.push(Tab {
            doc,
            editor,
            _changes: changes,
            timer: None,
            revision: 0,
            dirty: false,
            pdf: None,
            show_pdf: !md,
            failed: false,
            log: String::new(),
            show_log: false,
            items,
            pages: pages::Navigation::new(w, cx),
        });
        self.activate(self.tabs.len() - 1, w, cx);
        if !md && self.settings.live_preview {
            self.queue_build(self.active, w, cx)?
        }
        Ok(())
    }
    pub fn activate(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.get(index) {
            self.active = index;
            t.editor.read(cx).focus_handle(cx).focus(w, cx);
            w.set_window_title(&self.caption());
            cx.notify()
        }
    }
    pub fn close_tab(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let Some(tab) = self.tabs.get_mut(i) else {
            return Ok(());
        };
        if !confirm(std::slice::from_mut(tab), cx)? {
            return Ok(());
        }
        self.pending.forget(&tab.doc.path);
        if self
            .building
            .as_ref()
            .is_some_and(|b| b.path == tab.doc.path)
        {
            self.stop_build()
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.active = 0;
            w.focus(&self.focus, cx);
            w.set_window_title("TeXeed")
        } else {
            let next = if i < self.active {
                self.active - 1
            } else {
                self.active.min(self.tabs.len() - 1)
            };
            self.activate(next, w, cx)
        }
        Ok(())
    }
    fn rail(&self, cx: &mut Context<Self>) -> Div {
        use IconName::*;
        let p = self.p;
        let mut rail = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(42.))
            .p_1()
            .gap_1()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line);
        for (i, name) in [ListTree, Files, Search, Bookmark, Tag, ListChecks]
            .into_iter()
            .enumerate()
        {
            rail = rail.child(
                div()
                    .id(("side", i))
                    .size(px(33.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded_sm()
                    .text_color(p.muted)
                    .hover(move |d| d.bg(p.hover))
                    .when(self.side == i && self.sidebar, |d| {
                        d.bg(p.selected).text_color(p.accent)
                    })
                    .child(
                        icon(name)
                            .text_color(if self.sidebar && i == self.side {
                                p.accent
                            } else {
                                p.muted
                            })
                            .size(px(18.)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.run(Cmd::Side(i), w, cx))),
            );
        }
        rail.child(div().id("rail-blank").flex_1().on_click(cx.listener(
            |this, e: &ClickEvent, w, cx| {
                if e.click_count() == 2 {
                    this.run(Cmd::Sidebar, w, cx)
                }
            },
        )))
    }
    fn side_panel(&self, tab: &Tab, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let title = ["文档大纲", "文件", "搜索", "书签", "标签与引用", "待办"][self.side];
        let panel = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w(px(252.))
            .h_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .child(
                div()
                    .px_3()
                    .py_2()
                    .text_color(p.muted)
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            );
        let mut rows = div()
            .id(("side-list", self.side))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_1();
        if self.side == 1 {
            for (i, path) in self.project.files.iter().enumerate() {
                let path = path.clone();
                let text = path.file_name().unwrap().to_string_lossy().into_owned();
                rows = rows.child(
                    div()
                        .id(("file", i))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .h(px(28.))
                        .rounded_sm()
                        .when(tab.doc.path == path, |d| d.bg(p.selected))
                        .hover(move |d| d.bg(p.hover))
                        .child(icon(IconName::FileText).text_color(p.muted))
                        .child(div().flex_1().truncate().child(text))
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if let Err(e) = this.open(&path, false, w, cx) {
                                this.message = format!("{e:#}")
                            }
                            cx.notify()
                        })),
                )
            }
        } else {
            for (i, item) in tab
                .items
                .iter()
                .filter(|it| it.kind == self.side)
                .enumerate()
            {
                let line = item.line;
                rows = rows.child(
                    div()
                        .id(("outline", i))
                        .rounded_sm()
                        .pl(px(10. + item.depth as f32 * 14.))
                        .py_1()
                        .truncate()
                        .hover(move |d| d.bg(p.hover))
                        .child(item.title.clone())
                        .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                            if e.click_count() == 2 {
                                this.run(Cmd::Jump(line), w, cx)
                            }
                        })),
                )
            }
        }
        panel.child(rows)
    }

    fn strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        div()
            .id("tabs")
            .flex()
            .flex_shrink_0()
            .overflow_x_scroll()
            .h(px(32.))
            .w_full()
            .bg(p.panel)
            .children(self.tabs.iter().enumerate().map(|(i, t)| {
                div()
                    .id(("tab", i))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h_full()
                    .border_r_1()
                    .border_color(p.line)
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .when(i == self.active, |d| d.bg(p.bg).text_color(p.ink))
                    .hover(move |d| d.text_color(p.ink))
                    .child(t.name())
                    .when(!storage::markdown(&t.doc.path), |d| {
                        d.child(
                            div()
                                .id(("eye", i))
                                .rounded_sm()
                                .hover(move |d| d.bg(p.hover))
                                .child(
                                    icon(if t.show_pdf {
                                        IconName::Eye
                                    } else {
                                        IconName::EyeOff
                                    })
                                    .size(px(14.))
                                    .text_color(p.muted),
                                )
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.activate(i, w, cx);
                                    this.run(Cmd::Preview, w, cx)
                                })),
                        )
                    })
                    .child(
                        div()
                            .id(("close", i))
                            .size(px(18.))
                            .rounded_sm()
                            .flex()
                            .justify_center()
                            .items_center()
                            .hover(move |d| d.bg(p.hover))
                            .child(if t.dirty { "●" } else { "×" })
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.run(Cmd::Close(i), w, cx)
                            })),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, w, cx| this.run(Cmd::Close(i), w, cx)),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| this.run(Cmd::Tab(i), w, cx)))
            }))
    }
    fn source(&self, tab: &Tab, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let pos = tab.editor.read(cx).cursor_position();
        let md = storage::markdown(&tab.doc.path);
        let running = self
            .building
            .as_ref()
            .is_some_and(|b| b.path == tab.doc.path);
        let status = if running {
            "正在编译…"
        } else if tab.dirty {
            "已修改"
        } else if tab.failed {
            "编译失败"
        } else if tab.pdf.is_some() {
            "编译成功"
        } else {
            ""
        };
        let mut source = div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .h_full()
            .child(self.strip(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .text_color(p.editor)
                    .child(
                        Editor::new(&tab.editor)
                            .h(relative(1.))
                            .appearance(false)
                            .bordered(false)
                            .aria_label("源码"),
                    ),
            );
        if tab.show_log {
            source = source.child(
                div()
                    .id("output")
                    .overflow_y_scroll()
                    .h(px(175.))
                    .px_3()
                    .py_2()
                    .bg(p.panel)
                    .text_size(px(12.))
                    .child(tab.log.clone()),
            )
        }
        source.child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .w_full()
                .h(px(28.))
                .px_2()
                .gap_2()
                .border_t_1()
                .border_color(p.line)
                .bg(p.panel)
                .text_color(p.muted)
                .text_size(px(12.))
                .child(
                    div()
                        .truncate()
                        .when(tab.failed, |d| d.text_color(p.error))
                        .child(status),
                )
                .when(!md, |d| {
                    d.child(
                        div()
                            .id("toggle-log")
                            .flex()
                            .items_center()
                            .gap_1()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(move |d| d.text_color(p.accent))
                            .child(if tab.show_log {
                                "⌄ 收起输出"
                            } else {
                                "⌃ 展开输出"
                            })
                            .child(div().w(px(12.)).text_color(p.accent).child(if tab.failed {
                                "⚠"
                            } else {
                                ""
                            }))
                            .on_click(cx.listener(|this, _, _, cx| {
                                let t = &mut this.tabs[this.active];
                                t.show_log = !t.show_log;
                                cx.notify()
                            })),
                    )
                })
                .child(div().flex_1())
                .when(md, |d| {
                    d.child(self.button("切换到即时编辑", Cmd::Mode, true, cx))
                })
                .child(format!("行 {}，列 {}", pos.line + 1, pos.character + 1)),
        )
    }
    fn preview(&self, tab: &Tab, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let pages = tab.pdf.as_ref().map_or(&[][..], |pdf| pdf.pages.as_slice());
        let mut preview = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .border_l_1()
            .border_color(p.line)
            .bg(p.preview)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .h(px(32.))
                    .items_center()
                    .px_3()
                    .gap_3()
                    .bg(p.panel)
                    .text_size(px(13.))
                    .child(
                        tab.doc
                            .path
                            .with_extension("pdf")
                            .file_name()
                            .unwrap()
                            .to_string_lossy()
                            .into_owned(),
                    )
                    .child(
                        div()
                            .id("close-preview")
                            .cursor_pointer()
                            .child("×")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.tabs[this.active].show_pdf = false;
                                this.tabs[this.active].pages.temporary_inversion = false;
                                cx.notify()
                            })),
                    ),
            );
        preview = preview.child(
            div()
                .id(("pages", self.active))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&tab.pages.scroll)
                .track_focus(&tab.pages.focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, w, cx| {
                        if let Some(tab) = this.current() {
                            tab.pages.focus.focus(w, cx)
                        }
                    }),
                )
                .on_scroll(cx.listener(|this, _, w, cx| {
                    let Some(t) = this.current() else { return };
                    let id = t.editor.entity_id();
                    let weak = cx.weak_entity();
                    w.on_next_frame(move |w, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            if let Some(t) =
                                this.tabs.iter_mut().find(|t| t.editor.entity_id() == id)
                            {
                                t.pages.refresh(w, cx)
                            }
                        });
                    });
                }))
                .children(pages.iter().map(|page| {
                    div().p_2().child(
                        div().w_full().aspect_ratio(page.ratio).child(
                            pages::raster(
                                page.path.clone(),
                                self.settings.invert_pdf_colors ^ tab.pages.temporary_inversion,
                            )
                            .size_full(),
                        ),
                    )
                })),
        );
        preview.child(
            div()
                .h(px(28.))
                .flex()
                .items_center()
                .px_3()
                .bg(p.panel)
                .text_color(p.muted)
                .text_size(px(12.))
                .child(tab.pages.footer(pages.len(), p, cx)),
        )
    }
    pub fn workspace(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let t = self.current().unwrap();
        div()
            .flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(self.rail(cx))
            .when(self.sidebar && width >= 545., |d| {
                d.child(self.side_panel(t, cx))
            })
            .child(self.source(t, cx))
            .when(t.show_pdf, |d| d.child(self.preview(t, cx)))
    }
}
#[::core::prelude::v1::test]
fn outline_ignores_code_and_comments() {
    let md = index("# 文档\n~~~md\n## ignore\n~~~\n## 子节", true);
    assert_eq!(md.len(), 2);
    assert_eq!(md[1].line, 4);
    assert_eq!(md[1].depth, 1);
    let tex = index(
        "% \\section{ignore}\n\\section{甲}\n\\subsection{乙}\\label{a}\n% TODO: 重读",
        false,
    );
    assert_eq!(
        tex.iter().map(|it| it.title.as_str()).collect::<Vec<_>>(),
        ["甲", "乙", "a", "重读"]
    );
}
