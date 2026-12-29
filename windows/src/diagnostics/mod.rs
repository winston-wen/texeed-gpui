//! Per-entry compile output. A build replaces the data but never opens or
//! closes the panel. Only an explicitly visited transcript needs an editor.
use super::*;
mod parse;
use gpui_component::{h_flex, v_flex};
use parse::Problem;
pub use parse::problems;

#[derive(Default)]
pub struct Output {
    items: Arc<[Problem]>,
    list: Option<ListState>,
    full: bool,
    text: Option<Entity<EditorState>>,
}
impl Tab {
    pub(crate) fn replace_output(&mut self, items: Vec<Problem>, w: &mut Window, cx: &mut App) {
        self.output.items = items.into();
        self.output.list = None;
        self.output.text = None;
        if self.show_log {
            self.prepare_output(w, cx);
        }
    }
    pub(crate) fn prepare_output(&mut self, w: &mut Window, cx: &mut App) {
        if self.output.full {
            self.output.text.get_or_insert_with(|| {
                cx.new(|cx| {
                    let mut state = EditorState::new(w, cx)
                        .auto_close(false)
                        .line_number(false)
                        .soft_wrap(false)
                        .default_value(self.log.clone());
                    state.set_readonly(true, cx);
                    state
                })
            });
        } else {
            self.output.list.get_or_insert_with(|| {
                ListState::new(self.output.items.len(), ListAlignment::Top, px(100.))
            });
        }
    }
}
impl Workspace {
    fn locate_problem(
        &mut self,
        entry: usize,
        items: &Arc<[Problem]>,
        row: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .tabs
            .get(entry)
            .is_none_or(|t| !Arc::ptr_eq(items, &t.output.items))
        {
            return;
        }
        let Some(target) = items.get(row) else { return };
        if !latex::safe(&self.project.root, &target.path) {
            self.message = "诊断指向的文件不可用。".into();
            cx.notify();
            return;
        }
        self.start_source(entry);
        if let Err(error) = self.open_source(&target.path, w, cx) {
            self.message = format!("{error:#}");
            cx.notify();
            return;
        }
        self.run(Cmd::Jump(target.line.saturating_sub(1)), w, cx);
    }
    pub(crate) fn output_panel(&self, i: usize, entry: usize, cx: &mut Context<Self>) -> Div {
        let output = &self.tabs[entry].output;
        let p = self.p;
        let mut tabs = h_flex().h(px(32.)).flex_none().bg(p.panel);
        for (full, label) in [(false, "问题"), (true, "完整日志")] {
            tabs = tabs.child(
                div()
                    .id((if full { "build-log" } else { "build-issues" }, i))
                    .flex()
                    .items_center()
                    .px_3()
                    .h_full()
                    .border_b_2()
                    .border_color(transparent_black())
                    .text_color(p.muted)
                    .text_size(px(13.))
                    .cursor_pointer()
                    .hover(move |d| d.bg(p.hover))
                    .when(full == output.full, |d| {
                        d.text_color(p.ink).border_color(p.accent).bg(p.bg)
                    })
                    .child(label)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if let Some(t) = this.tabs.get_mut(entry) {
                            t.output.full = full;
                            t.prepare_output(w, cx);
                            cx.notify();
                        }
                    })),
            );
        }
        let mut panel = v_flex()
            .h(px(205.))
            .max_h(relative(0.65))
            .flex_none()
            .w_full()
            .min_w_0()
            .border_t_1()
            .border_color(p.line)
            .bg(p.bg)
            .text_color(p.ink)
            .text_size(px(12.))
            .child(tabs);
        if output.full {
            if let Some(editor) = &output.text {
                panel = panel.child(
                    div().flex_1().min_h_0().min_w_0().overflow_hidden().child(
                        Editor::new(editor)
                            .readonly(true)
                            .appearance(false)
                            .bordered(false)
                            .font(font("Consolas"))
                            .text_size(px(11.))
                            .h_full()
                            .aria_label("完整日志"),
                    ),
                );
            }
        } else if let Some(list_state) = &output.list {
            let items = output.items.clone();
            let root = self.project.root.clone();
            let weak = cx.weak_entity();
            let source = items.clone();
            panel = panel
                .child(
                    list(list_state.clone(), move |row, _, _| {
                        let item = &items[row];
                        let ws = weak.clone();
                        let source = source.clone();
                        let location = if item.path.starts_with(&root) {
                            item.path.strip_prefix(&root).unwrap().display().to_string()
                        } else {
                            String::new()
                        };
                        v_flex()
                            .id(("problem", row))
                            .w_full()
                            .px_3()
                            .py_1()
                            .cursor_pointer()
                            .hover(move |d| d.bg(p.hover))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_start()
                                    .child(
                                        div()
                                            .w(px(13.))
                                            .flex_none()
                                            .text_color(if item.warning {
                                                p.accent
                                            } else {
                                                p.error
                                            })
                                            .child(if item.warning { "⚠" } else { "●" }),
                                    )
                                    .child(div().flex_1().min_w_0().child(item.message.clone())),
                            )
                            .child(
                                div()
                                    .ml(px(21.))
                                    .text_color(p.muted)
                                    .text_size(px(11.))
                                    .truncate()
                                    .child(format!("行 {}   {location}", item.line)),
                            )
                            .on_click(move |_, w, cx| {
                                let _ = ws.update(cx, |ws, cx| {
                                    ws.locate_problem(entry, &source, row, w, cx)
                                });
                            })
                            .into_any_element()
                    })
                    .w_full()
                    .flex_1()
                    .min_h_0(),
                )
                .child(gpui_component::scroll::Scrollbar::vertical(list_state));
        }
        panel
    }
}
