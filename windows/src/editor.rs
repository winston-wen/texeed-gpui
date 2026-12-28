use super::*;
use gpui_kit_assets::IconName;
pub fn icon(name: IconName) -> Svg {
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
        self.message.clear();
        let path = std::path::absolute(path)?;
        let dir = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("无效的文档路径"))?;
        let same_root = !self.tabs.is_empty()
            && (storage::same(dir, &self.project.root)
                || (!separate && path.starts_with(&self.project.root)));
        if same_root {
            if storage::markdown(&path) {
                return self.open_source(&path, w, cx);
            }
            if self.building.is_some() {
                anyhow::bail!("请等待当前编译或预览切换完成。")
            }
            let i = self.load_source(&path, w, cx)?;
            self.promote(i);
            self.layout.open(Key::Source(i));
            self.activate(Key::Preview(i), w, cx);
            if self.tabs[i].pdf.is_none() {
                self.queue_build(i, w, cx)?
            }
            return Ok(());
        }
        let doc = Document::load(&path)?;
        if !self.finish(Some((path.clone(), separate)), w, cx) {
            return Ok(());
        }
        let session = ai::Session::open(dir)?;
        self.cancel_pointer();
        self.ai = session;
        self.tabs.clear();
        self.follow = Default::default();
        self.project = project::Project::new(dir, w, cx);
        if let Err(e) = self.settings(|s| s.visit(&path)) {
            self.message = format!("{e:#}")
        }
        self.selected.clear();
        let i = self.attach(doc, w, cx);
        self.layout = Default::default();
        self.history_writable = true;
        if let Err(e) = self.restore_layout(w, cx) {
            self.history_writable = false;
            self.message = format!("无法恢复分栏，已保留原记录。{e:#}")
        }
        if storage::tex(&path) {
            let new_entry = !self.tabs[i].is_entry();
            self.promote(i);
            if self.layout.root.is_none() || new_entry {
                self.layout.open(Key::Preview(i))
            }
        }
        if self.layout.owner(Key::Source(i)).is_some() {
            self.focus_view(w, cx)
        } else {
            self.activate(Key::Source(i), w, cx)
        }
        if self.side == 1 && self.sidebar {
            self.scan_directory(cx)
        }
        if self.settings.live_preview {
            for idx in 0..self.tabs.len() {
                if self.tabs[idx].is_entry()
                    && (idx == i || self.layout.owner(Key::Preview(idx)).is_some())
                {
                    self.queue_build(idx, w, cx)?
                }
            }
        }
        Ok(())
    }
    pub fn attach(&mut self, doc: Document, w: &mut Window, cx: &mut Context<Self>) -> usize {
        let theme = &self.settings.theme_id;
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(w, cx)
                .line_number(true)
                .searchable(true)
                .auto_close(false)
                .soft_wrap(self.settings.word_wrap)
                .default_value(doc.text.clone());
            syntax::install(&mut state, &doc.path, theme, cx);
            state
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
                if let Some(page) = &mut t.markdown
                    && page.instant
                {
                    page.refresh(text.clone())
                }
                t.revision += 1;
                t.dirty = text.as_ref() != t.doc.text;
                t.items = index(&text, storage::markdown(&t.doc.path));
                w.set_window_title(&this.caption());
                if let Some(entry) = this.entry_for(i)
                    && entry != i
                {
                    this.tabs[entry].revision += 1;
                }
                this.live(i, w, cx);
                cx.notify()
            },
        );
        let items = index(&doc.text, storage::markdown(&doc.path));
        let sequence = typing::Sequence::default();
        let blur = sequence.track(&editor, w, cx);
        let mut last = (
            editor.read(cx).cursor(),
            editor.read(cx).scroll_y_f64(),
            false,
            false,
            editor.read(cx).selected_range(),
            None,
        );
        let watch = cx.observe_in(&editor, w, move |this, editor, w, cx| {
            let e = editor.read(cx);
            let search = e.search_session();
            let current = (
                e.cursor(),
                e.scroll_y_f64(),
                search.open,
                search.replace_mode,
                e.selected_range(),
                markdown::current_match(e),
            );
            if current == last {
                return;
            }
            let previous = std::mem::replace(&mut last, current.clone());
            if let Some(i) = this.tabs.iter().position(|t| t.editor == editor) {
                if this.tabs[i].instant() {
                    if previous.5 != current.5
                        && let Some(found) = &current.5
                        && let Some(page) = this.tabs[i].markdown.as_ref()
                    {
                        page.reveal(found.start)
                    }
                    if previous.2 != current.2
                        || previous.3 != current.3
                        || previous.4 != current.4
                        || previous.5 != current.5
                    {
                        cx.notify()
                    }
                    if previous.0 != current.0 {
                        this.markdown_caret(i, w, cx)
                    }
                    return;
                }
                this.source_changed(
                    i,
                    previous.0 != current.0,
                    (previous.1 - current.1).abs() > 0.01,
                    w,
                    cx,
                )
            }
        });
        let markdown = storage::markdown(&doc.path).then(|| {
            let mut page = markdown::Page::new(&doc.text);
            let target = editor.clone();
            page.focus =
                Some(
                    cx.on_focus(&editor.read(cx).focus_handle(cx), w, move |this, w, cx| {
                        if let Some(i) = this
                            .tabs
                            .iter()
                            .position(|t| t.editor == target && t.instant())
                        {
                            this.tabs[i].markdown.as_mut().unwrap().focused = true;
                            this.markdown_caret(i, w, cx)
                        }
                    }),
                );
            page
        });
        self.tabs.push(Tab {
            markdown,
            sequence,
            _blur: blur,
            doc,
            inputs: None,
            editor,
            _changes: changes,
            _watch: watch,
            timer: None,
            revision: 0,
            dirty: false,
            pdf: None,
            failed: false,
            log: String::new(),
            show_log: false,
            items,
            pages: pages::Navigation::new(w, cx),
        });
        self.tabs.len() - 1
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
        let bounds = self.project.rail.bounds.clone();
        rail = rail.relative().child(
            canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                .absolute()
                .size_full(),
        );
        for i in self.project.rail.preview(self.gesture) {
            let name = [ListTree, Files, Search, Bookmark, Tag, ListChecks][i];
            let moving = matches!(self.gesture,Some(panes::Gesture::Rail(drag)) if drag.key==i && drag.moved());
            rail = rail.child(
                div()
                    .id(("side", i))
                    .size(px(rail::SIZE))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .when(moving, |d| d.bg(p.hover).cursor_grabbing())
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
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, _| {
                            this.gesture =
                                Some(panes::Gesture::Rail(rail::Drag::begin(i, e.position)));
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                        if e.is_keyboard() {
                            this.run(Cmd::Side(i), w, cx)
                        }
                    })),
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
            return self.file_panel(cx);
        }
        {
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

    pub fn source(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let tab = &self.tabs[i];
        let p = self.p;
        let pos = tab.editor.read(cx).cursor_position();
        let md = storage::markdown(&tab.doc.path);
        let entry = self.entry_for(i).unwrap_or(i);
        let owner = &self.tabs[entry];
        let running = self
            .building
            .as_ref()
            .is_some_and(|b| b.path == owner.doc.path);
        let status = if running {
            "正在编译…"
        } else if tab.dirty {
            "已修改"
        } else if owner.failed {
            "编译失败"
        } else if owner.pdf.is_some() {
            "编译成功"
        } else {
            ""
        };
        let mut source = div().flex().flex_col().min_w_0().flex_1().min_h_0().child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .text_color(p.editor)
                .capture_any_mouse_down(cx.listener(move |this, _, _, _| this.start_source(i)))
                .relative()
                .child({
                    let weak = cx.weak_entity();
                    canvas(
                        |b, _, _| b,
                        move |_, bounds, w, _| {
                            w.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture && bounds.contains(&e.position) {
                                    let _ = weak.update(cx, |this, _| this.start_source(i));
                                }
                            })
                        },
                    )
                    .absolute()
                    .inset_0()
                })
                .child(if tab.instant() {
                    self.instant_surface(i, cx).into_any_element()
                } else {
                    Editor::new(&tab.editor)
                        .font(self.editor_font.clone())
                        .text_size(px(self.settings.font_size.clamp(10., 30.)))
                        .h(relative(1.))
                        .appearance(false)
                        .bordered(false)
                        .aria_label("源码")
                        .into_any_element()
                })
                .child(typing::input_layer(
                    tab,
                    self.settings.replace_currency_symbols,
                )),
        );
        if owner.show_log && !md {
            source = source.child(
                div()
                    .id("output")
                    .overflow_y_scroll()
                    .h(px(175.))
                    .px_3()
                    .py_2()
                    .bg(p.panel)
                    .text_size(px(12.))
                    .child(owner.log.clone()),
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
                        .when(owner.failed, |d| d.text_color(p.error))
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
                            .child(if owner.show_log && !md {
                                "⌄ 收起输出"
                            } else {
                                "⌃ 展开输出"
                            })
                            .child(
                                div()
                                    .w(px(12.))
                                    .text_color(p.accent)
                                    .child(if owner.failed { "⚠" } else { "" }),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let t = &mut this.tabs[entry];
                                t.show_log = !t.show_log;
                                cx.notify()
                            })),
                    )
                })
                .child(div().flex_1())
                .when(md, |d| {
                    d.child(self.button(
                        if tab.instant() {
                            "切换到源码"
                        } else {
                            "切换到即时编辑"
                        },
                        Cmd::Mode,
                        true,
                        cx,
                    ))
                })
                .child(format!("行 {}，列 {}", pos.line + 1, pos.character + 1)),
        )
    }
    pub fn preview(&self, i: usize, cx: &mut Context<Self>) -> Div {
        let tab = &self.tabs[i];
        let p = self.p;
        let pages = tab.pdf.as_ref().map_or(&[][..], |pdf| pdf.pages.as_slice());
        let mut preview = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(p.preview)
            .relative()
            .child({
                let weak = cx.weak_entity();
                let id = tab.editor.entity_id();
                let wheel = weak.clone();
                let last = tab.pages.zoom.last;
                let pending = tab.pages.zoom.pending.is_some() && !pages.is_empty();
                let settled = tab.pages.settled_width.clone();
                canvas(
                    move |b, w, _| {
                        let size = size(b.size.width, b.size.height - px(28.));
                        let changed = settled
                            .replace(Some(size.width))
                            .is_some_and(|old| (old - size.width).abs() > px(0.1));
                        if size.width > px(65.)
                            && size.height > px(0.)
                            && (size != last || pending || changed)
                        {
                            w.on_next_frame(move |w, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    if let Some(t) = this.tabs.get_mut(i)
                                        && t.editor.entity_id() == id
                                        && t.pages.settled_width.get() == Some(size.width)
                                    {
                                        t.pages.zoom.last = size;
                                        // Do not refit during a tab drop. The first layout establishes
                                        // a new reference width for subsequent splitter drags.
                                        if changed {
                                            t.pages.retained_width = None;
                                        }
                                        if let Some(pdf) = &t.pdf {
                                            let anchor = t.pages.zoom.pending.take();
                                            if let Some(anchor) = anchor {
                                                t.pages.restore_after_layout(
                                                    &pdf.pages,
                                                    this.settings.auto_width_maximum_cm,
                                                    anchor,
                                                );
                                            }
                                            t.pages.refresh(w, cx);
                                        }
                                        cx.notify();
                                    }
                                });
                            });
                        }
                        w.insert_hitbox(Bounds::new(b.origin, size), HitboxBehavior::Normal)
                    },
                    move |_, hit, w, _| {
                        // Native scroll is applied before div.on_scroll. Consume
                        // modified wheel events during capture, before it moves.
                        w.on_mouse_event(move |e: &ScrollEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture
                                && e.modifiers.control
                                && hit.should_handle_scroll(w)
                            {
                                let _ = wheel.update(cx, |this, cx| this.wheel(i, e, w, cx));
                            }
                        });
                    },
                )
                .absolute()
                .size_full()
            });
        let plan = tab.pages.plan(pages, self.settings.auto_width_maximum_cm);
        preview = preview.child(
            div()
                .id(("pages", i))
                .flex_1()
                .min_h_0()
                .overflow_scroll()
                .track_scroll(&tab.pages.scroll)
                .capture_any_mouse_down(
                    cx.listener(move |this, e, w, cx| this.pan_press(Key::Preview(i), e, w, cx)),
                )
                .track_focus(&tab.pages.focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.begin_paper(i, e.position);
                        if let Some(tab) = this.tabs.get(i) {
                            tab.pages.focus.focus(w, cx);
                            if e.modifiers.control
                                && let Some(hit) = tab.hit(e.position)
                            {
                                this.run(Cmd::Inverse(i, hit), w, cx);
                                cx.stop_propagation()
                            }
                        }
                    }),
                )
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                        this.paper_popup(i, e.position, cx)
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                        if !e.modifiers.modified() {
                            this.paper_click(i, e.position, w, cx)
                        }
                    }),
                )
                .on_scroll(cx.listener(move |this, _, w, cx| {
                    this.navigation = None;
                    this.paper_scroll(i, w, cx);
                    let Some(t) = this.tabs.get(i) else { return };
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
                .children(pages.iter().enumerate().map(|(n, page)| {
                    plan.paper(
                        n,
                        pages,
                        div()
                            .relative()
                            .overflow_hidden()
                            .child(pages::raster(
                                page,
                                self.settings.invert_pdf_colors ^ tab.pages.temporary_inversion,
                            ))
                            .children(tab.pages.highlight.and_then(|m| m.layer(n, page))),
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
            .child(
                div()
                    .flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .overflow_hidden()
                    .when_some(self.layout.root.as_ref(), |d, n| {
                        d.child(self.node_view(n, cx))
                    }),
            )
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
