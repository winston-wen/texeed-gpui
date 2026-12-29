use super::*;
use gpui_kit_assets::IconName;
pub fn icon(name: IconName) -> Svg {
    svg().path(name.path()).size(px(16.))
}
impl Workspace {
    pub fn open(
        &mut self,
        path: &Path,
        separate: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.switch(Destination::Open(path.to_path_buf(), separate), w, cx)
    }
    pub(super) fn switch(
        &mut self,
        target: Destination,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.message.clear();
        let reload = matches!(target, Destination::Reload);
        let (path, separate) = match &target {
            Destination::Open(path, separate) => (std::path::absolute(path)?, *separate),
            Destination::Reload => {
                let Some(tab) = self.tabs.get(self.primary_entry().unwrap_or(0)) else {
                    return Ok(());
                };
                (tab.doc.path.clone(), true)
            }
        };
        let dir = path
            .parent()
            .ok_or_else(|| anyhow::anyhow!("无效的文档路径"))?;
        let previous_root = self.project.root.clone();
        let dir = if reload {
            anyhow::ensure!(
                latex::safe(&previous_root, &path),
                "项目入口已失效或包含目录链接。"
            );
            previous_root.as_path()
        } else {
            dir
        };
        let same_root = !self.tabs.is_empty()
            && (storage::same(dir, &self.project.root)
                || (!separate && path.starts_with(&self.project.root)));
        if same_root && !reload {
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
                self.restore_preview(i, w, cx);
            }
            return Ok(());
        }
        let doc = Document::load(&path)?;
        if !self.finish(Some(target), w, cx) {
            return Ok(());
        }
        if !reload {
            let session = ai::Session::open(dir)?;
            self.ai.release_pictures(w, cx);
            self.ai = session;
        }
        self.cancel_pointer();
        self.navigation = None;
        self.active = 0;
        self.tabs.clear();
        self.follow = Default::default();
        self.project = project::Project::new(dir, w, cx);
        match watch::Monitor::start(dir, w, cx) {
            Ok(monitor) => self.project.monitor = Some(monitor),
            Err(e) => self.message = format!("无法监视项目文件。{e:#}"),
        }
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
        match project::priority::load(dir) {
            Ok(Some(priority)) => self.project.priority = priority,
            Ok(None) => {}
            Err(e) => self.message = format!("无法读取优先显示设置。{e:#}"),
        }
        if storage::tex(&path) {
            let new_entry = !self.tabs[i].is_entry();
            if new_entry || !reload {
                self.promote(i);
            }
            if self.layout.root.is_none() || new_entry {
                self.layout.open(Key::Preview(i))
            }
        }
        if self.layout.owner(Key::Source(i)).is_some() || (reload && self.layout.focused.is_some())
        {
            self.focus_view(w, cx)
        } else {
            self.activate(Key::Source(i), w, cx)
        }
        if self.side == 1 && self.sidebar {
            self.scan_directory(cx)
        }
        for idx in 0..self.tabs.len() {
            if self.tabs[idx].is_entry() {
                self.restore_preview(idx, w, cx);
            }
        }
        Ok(())
    }
    pub fn attach(&mut self, doc: Document, w: &mut Window, cx: &mut Context<Self>) -> usize {
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(w, cx)
                .line_number(true)
                .searchable(true)
                .auto_close(false)
                .soft_wrap(self.settings.word_wrap)
                .default_value(doc.text.clone());
            syntax::install(&mut state, &doc.path, cx);
            state.lsp_mut().completion_menu.max_width = px(360.);
            state
        });
        if self.ai.shell.is_some() {
            editor.update(cx, |e, cx| e.set_readonly(true, cx));
        }
        let completion = self.completion_watch(&editor, w, cx);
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
                t.sequence.changed(editor, cx);
                let text = editor.read(cx).value();
                if let Some(page) = &mut t.markdown
                    && page.instant
                {
                    page.refresh_editor(editor.read(cx), text.clone());
                    // The cursor observer may run against the preceding layout.
                    if page.focused && editor.read(cx).is_editable() {
                        page.follow_edit(editor.read(cx).cursor(), this.pan.grabbing());
                    }
                }
                t.dirty = text.as_ref() != t.doc.text;
                this.project.index.dirty = true;
                w.set_window_title(&this.caption());
                this.invalidate_source(i);
                this.live(i, w, cx);
                cx.notify()
            },
        );
        self.project.index.dirty = true;
        let sequence = typing::Sequence::default();
        let blur = sequence.track(&editor, w, cx);
        let mut last = (
            editor.read(cx).cursor(),
            editor.read(cx).scroll_y_f64(),
            false,
            false,
            editor.read(cx).selected_range(),
            None,
            None,
        );
        let watch = cx.observe_in(&editor, w, move |this, editor, w, cx| {
            let e = editor.read(cx);
            let search = e.search_session();
            let current = (
                e.cursor(),
                e.scroll_y_f64(),
                search.is_active(),
                search.replace_mode,
                e.selected_range(),
                markdown::current_match(e),
                search.replacement_result,
            );
            if current == last {
                return;
            }
            let previous = std::mem::replace(&mut last, current.clone());
            if let Some(i) = this.tabs.iter().position(|t| t.editor == editor) {
                if previous.2 != current.2 || previous.3 != current.3 || previous.6 != current.6 {
                    cx.notify();
                }
                if this.tabs[i].instant() {
                    if previous.5 != current.5
                        && let Some(found) = &current.5
                        && let Some(page) = this.tabs[i].markdown.as_ref()
                    {
                        page.reveal(found.start)
                    }
                    if previous.4 != current.4 || previous.5 != current.5 {
                        cx.notify()
                    }
                    if previous.0 != current.0 {
                        this.markdown_caret(i, w, cx)
                    }
                    return;
                }
                if this.sidebar && matches!(this.side, 0 | 3) && this.active == i {
                    cx.notify();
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
            find: None,
            markdown,
            sequence,
            _blur: blur,
            doc,
            inputs: None,
            editor,
            _changes: changes,
            _completion: completion,
            _watch: watch,
            restoring: None,
            timer: None,
            revision: 0,
            dirty: false,
            pdf: None,
            failed: false,
            log: String::new(),
            show_log: false,
            output: Default::default(),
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
        let readonly = md && tab.editor.read(cx).presentation().is_readonly();
        let search = tab.editor.read(cx).search_session();
        let replacing = search.is_active() && search.replace_mode;
        let feedback = if replacing {
            Some(match search.replacement_result {
                Some(Ok(0)) => "已选中下一处匹配，点击“替换当前”进行替换。".to_owned(),
                Some(Ok(n)) => format!("已替换 {n} 处。"),
                Some(Err(error)) => error.to_owned(),
                None => "仅替换当前文件 · Ctrl+Z 撤销".to_owned(),
            })
        } else {
            None
        };
        let status = if running {
            "正在编译…"
        } else if tab.dirty {
            "已修改"
        } else if owner.failed {
            "编译失败"
        } else if owner.restoring.is_some() {
            "正在检查本地预览…"
        } else if owner
            .pdf
            .as_ref()
            .is_some_and(|pdf| pdf.revision != owner.revision)
        {
            "已恢复上次预览 · 可手动编译更新"
        } else if owner.pdf.as_ref().is_some_and(|pdf| pdf.cached) {
            "已加载本地编译缓存 · 无需重新编译"
        } else if owner.pdf.is_some() {
            "编译成功"
        } else {
            ""
        };
        let mut source = div()
            .flex()
            .flex_col()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .children(self.search_bar(i, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .text_color(p.editor)
                    .when(self.marking_document(Key::Source(i)), |d| {
                        d.cursor_crosshair()
                    })
                    .capture_any_mouse_down(cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.start_source(i);
                        if this.multi_press(i, e, w, cx) {
                            cx.stop_propagation();
                            w.prevent_default();
                            return;
                        }
                        if e.button == MouseButton::Right {
                            this.pan_press(Key::Source(i), e, w, cx);
                            w.prevent_default();
                            cx.stop_propagation()
                        }
                    }))
                    .capture_any_mouse_up(cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                        if e.button == MouseButton::Right {
                            this.source_popup(i, e.position, w, cx);
                            w.prevent_default();
                            cx.stop_propagation();
                        } else if e.button == MouseButton::Left
                            && !e.modifiers.modified()
                            && this.marking_document(Key::Source(i))
                        {
                            let pos = e.position;
                            let weak = cx.weak_entity();
                            w.defer(cx, move |w, cx| {
                                let _ =
                                    weak.update(cx, |ws, cx| ws.finish_source_mark(i, pos, w, cx));
                            })
                        }
                    }))
                    .relative()
                    .child({
                        let weak = cx.weak_entity();
                        canvas(
                            |b, _, _| b,
                            move |_, bounds, w, _| {
                                w.on_mouse_event(move |e: &ScrollEvent, phase, _, cx| {
                                    if phase == DispatchPhase::Capture
                                        && bounds.contains(&e.position)
                                    {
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
                            .readonly(tab.editor.read(cx).presentation().is_readonly())
                            .font(self.editor_font.clone())
                            .text_size(px(self.settings.font_size.clamp(10., 30.)))
                            .h(relative(1.))
                            .appearance(false)
                            .bordered(false)
                            .aria_label("源码")
                            .into_any_element()
                    })
                    .when(md && !readonly, |el| self.image_drop_target(i, el, cx))
                    .child(typing::input_layer(
                        tab,
                        self.settings.replace_currency_symbols,
                    ))
                    .children(self.document_badges(Key::Source(i), cx)),
            );
        if owner.show_log && !md {
            source = source.child(self.output_panel(i, entry, cx));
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
                        .min_w_0()
                        .when(owner.failed, |d| d.text_color(p.error))
                        .map(|d| {
                            if !running
                                && !replacing
                                && let Some(label) = self.preview_status()
                            {
                                d.id(("preview-status", i))
                                    .child(label.clone())
                                    .tooltip(move |w, cx| {
                                        gpui_component::tooltip::Tooltip::new(label.clone())
                                            .build(w, cx)
                                    })
                                    .into_any_element()
                            } else {
                                d.child(status).into_any_element()
                            }
                        }),
                )
                .when_some(feedback, |bar, message| {
                    bar.child(div().truncate().child(message))
                })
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
                            .on_click(cx.listener(move |this, _, w, cx| {
                                let t = &mut this.tabs[entry];
                                t.show_log = !t.show_log;
                                if t.show_log {
                                    t.prepare_output(w, cx);
                                }
                                cx.notify()
                            })),
                    )
                })
                .child(div().flex_1())
                .when(md, |d| {
                    use gpui_base::A11yDisabledExt as _;
                    let action = if readonly {
                        "只读预览"
                    } else if tab.instant() {
                        "切换到源码"
                    } else {
                        "切换到即时编辑"
                    };
                    d.child(
                        self.button(action, Cmd::Mode, !readonly, cx)
                            .id(("md-mode", i))
                            .when(readonly, |d| {
                                d.text_color(if p.bg.l > 0.5 { p.heading } else { p.accent })
                            })
                            .when(!readonly, |d| {
                                d.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, w, cx| {
                                        this.activate(Key::Source(i), w, cx)
                                    }),
                                )
                            })
                            .tooltip(move |w, cx| {
                                gpui_component::tooltip::Tooltip::new(if readonly {
                                    "AI 正在处理文件，仍可阅读和滚动".to_owned()
                                } else {
                                    format!("{action}（Ctrl+/）")
                                })
                                .build(w, cx)
                            })
                            .a11y_disabled(readonly),
                    )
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
                let visible = weak.clone();
                let thumb = tab.pages.thumb_moved.clone();
                let last = tab.pages.zoom.last;
                // The cache can finish before the window has reached its final
                // size. Capture the old paper point before GPUI relays out the
                // scroll children, then map it using their new page dimensions.
                let before = tab.pages.remember(pages);
                let offset = tab.pages.scroll.offset();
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
                                            let anchor =
                                                t.pages.zoom.pending.take().or_else(|| {
                                                    (size != last
                                                        && t.pages.scroll.offset() == offset)
                                                        .then_some(before)
                                                        .flatten()
                                                });
                                            if let Some(anchor) = anchor {
                                                t.pages.restore_after_layout(
                                                    &pdf.pages,
                                                    this.settings.auto_width_maximum_cm,
                                                    anchor,
                                                );
                                                // This frame's children were sized using the old
                                                // viewport width. Apply the same anchor once to
                                                // their measured, pixel-rounded bounds.
                                                if size != last || changed {
                                                    t.pages.zoom.pending = Some(anchor);
                                                }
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
                    move |_, hit, w, cx| {
                        // Cropping, zoom and scrollbar drags can all change the
                        // nearest page without generating a wheel event. Query
                        // the measured children, not the previous frame.
                        let different = visible
                            .read_with(cx, |ws, _| {
                                ws.tabs
                                    .get(i)
                                    .filter(|t| t.editor.entity_id() == id)
                                    .is_some_and(|t| {
                                        t.visible_pdf_page().is_some_and(|n| n != t.pages.current)
                                    })
                            })
                            .unwrap_or(false);
                        let dragged = thumb.replace(false);
                        if different || dragged {
                            w.on_next_frame(move |w, cx| {
                                let _ = visible.update(cx, |ws, cx| {
                                    if dragged
                                        && ws
                                            .tabs
                                            .get(i)
                                            .is_some_and(|t| t.editor.entity_id() == id)
                                        && ws.shown(Key::Preview(i))
                                    {
                                        ws.navigation = None;
                                        ws.paper_scroll(i, w, cx);
                                    }
                                    if let Some(t) = ws.tabs.get_mut(i)
                                        && t.editor.entity_id() == id
                                        && let Some(n) = t.visible_pdf_page()
                                    {
                                        t.pages.set_visible(n, w, cx);
                                    }
                                });
                            });
                        }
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
                .when(self.marking_document(Key::Preview(i)), |d| {
                    d.cursor_crosshair()
                })
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |ws, e, w, cx| ws.auto_start(Key::Preview(i), e, w, cx)),
                )
                .capture_any_mouse_down(
                    cx.listener(move |this, e, w, cx| this.pan_press(Key::Preview(i), e, w, cx)),
                )
                .track_focus(&tab.pages.focus)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.begin_paper(i, e.position);
                        this.begin_pdf_drag(i, e, cx);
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
                    cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                        this.paper_popup(i, e.position, w, cx)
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
        preview
            .when(!pages.is_empty(), |d| d.child(tab.pages.scrollbar(i)))
            .children(self.pdf_outline(i))
            .children(self.document_badges(Key::Preview(i), cx))
            .child(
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
        div()
            .flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .child(self.rail(cx))
            .when(self.sidebar && width >= 545., |d| {
                d.child(self.sidebar_panel(width, cx))
            })
            .child(
                div()
                    .flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .overflow_hidden()
                    .when_some(self.layout.root.as_ref(), |d, n| {
                        d.child(self.node_view(n, width - self.sidebar_width(width), cx))
                    }),
            )
    }
}
