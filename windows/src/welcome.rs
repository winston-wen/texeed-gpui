use super::*;
use gpui_base::A11yDisabledExt as _;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{text::TextView, tooltip::Tooltip};

#[derive(Default)]
pub(super) struct Recents {
    scroll: ScrollHandle,
    controls: Vec<[FocusHandle; 2]>,
    last: Option<(usize, usize)>,
}
impl Recents {
    fn prepare(&mut self, count: usize, w: &Window, cx: &App) {
        self.controls.resize_with(count, || {
            std::array::from_fn(|_| cx.focus_handle().tab_stop(true))
        });
        let focused = self
            .controls
            .iter()
            .enumerate()
            .find_map(|(i, row)| row.iter().position(|h| h.is_focused(w)).map(|j| (i, j)));
        // A wheel gesture must be able to move away from the focused row.
        if focused != self.last
            && let Some((i, _)) = focused
        {
            self.scroll.scroll_to_item(i)
        }
        self.last = focused;
    }
}

#[derive(PartialEq, Debug)]
struct Layout {
    pages: bool,
    short: bool,
    number: bool,
}
impl Layout {
    fn for_area(width: f32, height: f32) -> Self {
        Self {
            pages: width < 1040. || height < 560.,
            short: height < 420.,
            number: width >= 360.,
        }
    }
}
impl Workspace {
    pub fn welcome(&mut self, width: f32, height: f32, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = self.p;
        let layout = Layout::for_area(width, height);
        let short = layout.short;
        let selected = self.selected.len();
        let count = self.settings.recent_projects.len();
        self.recents.prepare(count, w, cx);
        let summary = if selected == 0 {
            format!("{count} 个项目")
        } else {
            format!("已选 {selected} 项")
        };
        let padding = if short {
            12.
        } else if layout.pages {
            18.
        } else {
            48.
        };
        let projects =
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(if short { 4. } else { 10. }))
                        .children(
                            [
                                ("打开文档", Cmd::Open),
                                ("新建文档", Cmd::New),
                                ("AI 设置", Cmd::AiSettings),
                            ]
                            .into_iter()
                            .map(|(label, cmd)| {
                                self.button(label, cmd, true, cx)
                                    .h(px(32.))
                                    .px(px(if short { 5. } else { 15. }))
                            }),
                        ),
                )
                .child(
                    div()
                        .mt_2()
                        .mb(px(if short { 10. } else { 24. }))
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child("也可以将 LaTeX 或 Markdown 文件拖入窗口"),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pb_2()
                        .border_b_1()
                        .border_color(p.line)
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("最近打开"),
                        )
                        .child(div().text_color(p.muted).text_size(px(12.)).child(summary)),
                )
                .child(
                    div()
                        .id("recents").track_scroll(&self.recents.scroll)
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .when(count == 0, |d| {
                            d.child(
                                div().py_4().text_color(p.muted).line_height(px(24.)).child(
                                    "还没有最近打开的项目。\n打开或新建一份文档，从这里开始。",
                                ),
                            )
                        })
                        .children(self.settings.recent_projects.iter().enumerate().map(
                            |(i, path)| {
                                let checked = self.selected.contains(path);
                                let toggle = path.clone();
                                let open = path.clone();
                                let full=path.display().to_string();
                                let hint=format!("选择记录：{full}");
                                div()
                                    .flex()
                                    .items_center()
                                    .h(px(40.))
                                    .border_b_1()
                                    .border_color(p.line)
                                    .child(
                                        div()
                                            .id(("check", i))
                                            .role(Role::CheckBox)
                                            .aria_label(hint.clone())
                                            .aria_toggled(if checked { Toggled::True } else { Toggled::False })
                                            .cursor_pointer()
                                            .track_focus(&self.recents.controls[i][0])
                                            .focus(move |s|s.bg(p.hover))
                                            .tooltip(move|w,cx|Tooltip::new(hint.clone()).build(w,cx))
                                            .w(px(30.))
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .size(px(15.))
                                                    .rounded(px(3.))
                                                    .border_1()
                                                    .border_color(if checked {
                                                        p.accent
                                                    } else {
                                                        p.disabled
                                                    })
                                                    .when(checked, |d| {
                                                        d.bg(p.accent).text_color(p.bg).child("✓")
                                                    }),
                                            )
                                            .on_click(cx.listener(move |this, event:&ClickEvent, _, cx| {
                                                if matches!(event,ClickEvent::Keyboard(e) if e.button==KeyboardButton::Enter){return}
                                                if !this.selected.remove(&toggle) {
                                                    this.selected.insert(toggle.clone());
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        div()
                                            .id(("path", i))
                                            .role(Role::Button)
                                            .aria_label(format!("打开项目：{full}"))
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .cursor_pointer()
                                            .track_focus(&self.recents.controls[i][1])
                                            .focus(move|s|s.bg(p.hover).text_color(p.accent))
                                            .tooltip(move|w,cx|Tooltip::new(full.clone()).build(w,cx))
                                            .py_2()
                                            .px_2()
                                            .rounded_sm()
                                            .hover(move |d| d.bg(p.hover))
                                            .child(path.display().to_string())
                                            .on_click(cx.listener(move |this, _, w, cx| {
                                                this.run(Cmd::Visit(open.clone()), w, cx)
                                            })),
                                    )
                            },
                        )),
                ).child(gpui_component::scroll::Scrollbar::vertical(&self.recents.scroll))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .mt_2()
                        .child(self.button("全选", Cmd::SelectAll, count > selected, cx).a11y_disabled(count <= selected))
                        .child(self.button("取消", Cmd::Clear, selected > 0, cx).a11y_disabled(selected == 0))
                        .child(self.button("删除", Cmd::Remove, selected > 0, cx).tooltip(|w,cx|Tooltip::new("仅移除选中的最近打开记录，保留磁盘上的文件").build(w,cx)).a11y_disabled(selected == 0)),
                )
                .when(!short, |d| {
                    d.child(
                        div()
                            .mt_2()
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child("删除仅移除记录，保留文件。"),
                    )
                });
        let body = div()
            .size_full()
            .max_w(px(1440.))
            .flex()
            .gap(px(if layout.pages { 0. } else { 56. }))
            .px(px(padding))
            .pt(px(if short {
                10.
            } else if layout.pages {
                18.
            } else {
                42.
            }))
            .pb(px(if short {
                8.
            } else if layout.pages {
                16.
            } else {
                32.
            }))
            .when(!layout.pages || !self.tutorial, |d| d.child(projects))
            .when(!layout.pages || self.tutorial, |d| {
                d.child(self.tutorial_page(layout.pages))
            });
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .child(
                div()
                    .flex()
                    .justify_center()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
            .when(layout.pages, |d| {
                d.child(
                    div()
                        .flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .px_3()
                        .py_2()
                        .border_t_1()
                        .border_color(p.line)
                        .child(
                            self.button("← 最近打开", Cmd::Page(false), self.tutorial, cx)
                                .when(self.tutorial, |d| d.track_focus(&self.prev))
                                .a11y_disabled(!self.tutorial),
                        )
                        .when(layout.number, |d| {
                            d.child(
                                div()
                                    .text_color(p.muted)
                                    .text_size(px(12.))
                                    .child(if self.tutorial { "2 / 2" } else { "1 / 2" }),
                            )
                        })
                        .child(
                            self.button("LaTeX 教程 →", Cmd::Page(true), !self.tutorial, cx)
                                .when(!self.tutorial, |d| d.track_focus(&self.next))
                                .a11y_disabled(self.tutorial),
                        ),
                )
            })
    }
    fn tutorial_page(&self, compact: bool) -> Div {
        let p = self.p;
        let mut page = div()
            .id("tutorial")
            .size_full()
            .overflow_y_scrollbar()
            .text_size(px(15.))
            .line_height(px(25.));
        for (i, block) in include_str!("../assets/tutorial.md")
            .split("\n\n")
            .enumerate()
        {
            let block = block.trim();
            let part =
                if block.starts_with(r"\[") {
                    let (bytes, w, h): (&[u8], f32, f32) = if block.contains("sum") {
                        (include_bytes!("../assets/Tutorial/sum.svg"), 155., 52.)
                    } else {
                        (include_bytes!("../assets/Tutorial/energy.svg"), 83., 20.)
                    };
                    div()
                        .pl_6()
                        .child(svg().data(bytes).w(px(w)).h(px(h)).text_color(p.ink))
                } else if let Some(title) = block.strip_prefix("## ") {
                    let (heading, body) = title.split_once('\n').unwrap_or((title, ""));
                    let (number, title) = heading.split_once("  ").unwrap_or(("", heading));
                    div()
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .items_center()
                                .pt_2()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(16.))
                                .child(div().text_color(p.accent).child(number))
                                .child(title),
                        )
                        .when(!body.is_empty(), |d| {
                            d.child(div().mt_2().child(
                                TextView::markdown(("tutorial-body", i), body).selectable(true),
                            ))
                        })
                } else if block.starts_with("# ") {
                    div()
                        .child(
                            div()
                                .text_size(px(22.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("LaTeX 教程"),
                        )
                        .child(div().text_color(p.muted).mt_1().child("从第一份文档开始。"))
                } else {
                    div().child(TextView::markdown(("tutorial-block", i), block).selectable(true))
                };
            page = page.child(part.mb_3());
        }
        div()
            .h_full()
            .min_w_0()
            .flex_1()
            .bg(p.panel)
            .border_1()
            .border_color(p.line)
            .rounded_md()
            .p(px(if compact { 18. } else { 28. }))
            .child(page)
    }
}
#[::core::prelude::v1::test]
fn welcome_thresholds() {
    assert!(!Layout::for_area(1040., 560.).pages);
    assert!(Layout::for_area(1039., 800.).pages);
    assert!(Layout::for_area(1200., 559.).pages);
    assert!(!Layout::for_area(360., 420.).short);
    assert!(Layout::for_area(359., 419.).short);
    assert!(!Layout::for_area(359., 419.).number);
    assert!(Layout::for_area(360., 420.).number);
}
