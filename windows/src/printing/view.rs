use super::*;
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Disableable, Sizable,
    button::{Button, ButtonVariants},
    checkbox::Checkbox,
    h_flex,
    input::Input,
    radio::{Radio, RadioGroup},
    select::Select,
    v_flex,
};

fn row() -> Div {
    h_flex().w_full().min_w_0().gap_2().flex_none()
}
fn field(state: &Field, width: f32) -> Input {
    Input::new(state).small().w(px(width))
}
fn choice(state: &Choice) -> impl IntoElement + use<> {
    Select::new(state).small().min_w_0().flex_1()
}
fn label(s: &'static str) -> Div {
    div().w(px(64.)).flex_none().child(s)
}
fn section(s: &'static str, p: Palette) -> Div {
    row()
        .pt_1()
        .child(div().font_weight(FontWeight::MEDIUM).child(s))
        .child(div().h(px(1.)).flex_1().bg(p.line))
}
impl Panel {
    fn check(
        id: &'static str,
        value: bool,
        set: fn(&mut Self, bool),
        cx: &Context<Self>,
    ) -> Checkbox {
        Checkbox::new(id)
            .label(id)
            .checked(value)
            .on_change(cx.listener(move |s, on: &bool, w, cx| {
                set(s, *on);
                s.update(w, cx)
            }))
    }
    fn radio(
        id: &'static str,
        names: &[&'static str],
        value: usize,
        set: fn(&mut Self, usize),
        cx: &Context<Self>,
    ) -> RadioGroup {
        RadioGroup::horizontal(id)
            .children(
                names
                    .iter()
                    .enumerate()
                    .map(|(i, t)| Radio::new((id, i)).label(*t)),
            )
            .selected_index(Some(value))
            .on_change(cx.listener(move |s, v: &usize, w, cx| {
                set(s, *v);
                s.update(w, cx)
            }))
    }
    fn settings(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let custom = field(&self.percent, 82.);
        let scale = h_flex()
            .id("scale-row")
            .gap_2()
            .on_scroll(cx.listener(|s, e: &ScrollEvent, w, cx| {
                if !s.percent.read(cx).focus_handle(cx).is_focused(w) {
                    return;
                }
                let Ok(n) = num(&s.percent, "倍率", 1., 1000., cx) else {
                    return;
                };
                let step = if e.modifiers.shift { 0.1 } else { 1. };
                let d = f32::from(e.delta.pixel_delta(px(16.)).y);
                if d != 0. {
                    let next = (n + step * d.signum() as f64).clamp(1., 1000.);
                    s.percent
                        .update(cx, |f, cx| f.set_value(format!("{next:.2}"), w, cx));
                    s.scale = 3;
                    s.update(w, cx);
                    cx.stop_propagation()
                }
            }))
            .child(custom)
            .child("%")
            .child(
                Button::new("reset")
                    .small()
                    .ghost()
                    .label("↻")
                    .tooltip("刷新预览  F5")
                    .on_click(cx.listener(|s, _, w, cx| s.update(w, cx))),
            );
        let options = match self.mode {
            1 => v_flex()
                .gap_2()
                .child(
                    row()
                        .child(label("每张页数"))
                        .child(choice(&self.nup))
                        .child("排列")
                        .child(choice(&self.arrange)),
                )
                .child(Self::check(
                    "绘制页边框",
                    self.border,
                    |s, v| s.border = v,
                    cx,
                )),
            2 => v_flex()
                .gap_2()
                .child(
                    row()
                        .child(label("装订方向"))
                        .child(choice(&self.binding))
                        .child("打印面")
                        .child(choice(&self.side)),
                )
                .child(
                    div()
                        .text_color(p.muted)
                        .child("按装订顺序拼版，不足 4 页时补空白。"),
                ),
            3 => v_flex()
                .gap_2()
                .child(
                    row()
                        .child("拼接倍率")
                        .child(field(&self.poster, 72.))
                        .child("%")
                        .child("重叠边")
                        .child(field(&self.overlap, 60.))
                        .child("mm"),
                )
                .child(Self::check(
                    "绘制拼接辅助线",
                    self.cuts,
                    |s, v| s.cuts = v,
                    cx,
                )),
            _ => v_flex()
                .gap_2()
                .child(Self::radio(
                    "scale",
                    &["适合可打印区域", "实际大小", "仅缩小大页", "自定义倍率"],
                    self.scale,
                    |s, v| s.scale = v,
                    cx,
                ))
                .child(
                    row()
                        .child(div().text_color(p.muted).child("输入后即时预览"))
                        .child(div().flex_1())
                        .child(scale),
                ),
        };
        v_flex()
            .gap(px(10.))
            .pr_3()
            .w_full()
            .child(
                row()
                    .child(label("打印机"))
                    .child(choice(&self.printer))
                    .child(
                        Button::new("properties")
                            .label("打印机属性…")
                            .small()
                            .disabled(self.ticket.is_none() || self.connecting)
                            .on_click(cx.listener(|s, _, w, cx| s.properties(w, cx))),
                    ),
            )
            .child(
                row()
                    .child(label("份　数"))
                    .child(field(&self.copies, 62.))
                    .child(Self::check(
                        "逐份打印",
                        self.collate,
                        |s, v| s.collate = v,
                        cx,
                    ))
                    .child(Self::check(
                        "灰度打印",
                        self.gray,
                        |s, v| {
                            s.gray = v;
                            s.mono = false
                        },
                        cx,
                    ))
                    .child(Self::check("省墨", self.draft, |s, v| s.draft = v, cx)),
            )
            .child(section("页码范围", p))
            .child(
                RadioGroup::horizontal("range")
                    .children([
                        Radio::new("all").label("全部"),
                        Radio::new("here").label(format!("当前页 {}", self.current + 1)),
                        Radio::new("specific").label("指定页"),
                        Radio::new("region")
                            .label("当前视图区域")
                            .disabled(self.region.is_none()),
                    ])
                    .selected_index(Some(self.range))
                    .on_change(cx.listener(|s, v: &usize, w, cx| {
                        s.range = *v;
                        s.update(w, cx)
                    })),
            )
            .child(
                row()
                    .child(field(&self.range_text, 140.))
                    .child(choice(&self.parity))
                    .child(Self::check(
                        "逆序打印",
                        self.reverse,
                        |s, v| s.reverse = v,
                        cx,
                    )),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_color(p.muted)
                    .child(self.selection.clone()),
            )
            .child(section("版式与缩放", p))
            .child(
                row().children(
                    ["单页", "每张多页", "小册子", "海报"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, name)| {
                            Button::new(("layout", i))
                                .small()
                                .flex_1()
                                .label(name)
                                .when(i == self.mode, |b| b.primary())
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.mode = i;
                                    s.update(w, cx)
                                }))
                        }),
                ),
            )
            .child(options)
            .child(row().child(label("方向")).child(Self::radio(
                "rotation",
                &["自动", "纵向", "横向"],
                self.orientation,
                |s, v| s.orientation = v,
                cx,
            )))
            .child(section("输出选项", p))
            .child(
                row()
                    .child(label("双面方式"))
                    .child(choice(&self.duplex))
                    .child("打印内容")
                    .child(choice(&self.content)),
            )
            .child(
                Self::check(
                    "按 PDF 页面尺寸选择纸张",
                    self.source,
                    |s, v| s.source = v,
                    cx,
                )
                .disabled(self.mode != 0),
            )
    }
}

impl Panel {
    fn open_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        self.error.clear();
        self.page = page;
        if page == Page::Preview {
            self.main_zoom = self.zoom.take()
        }
        if page == Page::Setup {
            self.setup_orientation = self.orientation;
            self.hardware = self.margins.is_none();
            self.preset = [[210., 297.], [297., 420.], [215.9, 279.4]]
                .iter()
                .position(|size| {
                    (self.paper[0] / MM - size[0]).abs() < 0.2
                        && (self.paper[1] / MM - size[1]).abs() < 0.2
                })
                .unwrap_or(3);
            for (field, n) in self.setup.iter().zip(
                self.paper
                    .into_iter()
                    .chain(self.margins.unwrap_or([24.; 4])),
            ) {
                field.update(cx, |e, cx| e.set_value(format!("{:.2}", n / MM), w, cx))
            }
        } else if page == Page::Advanced {
            self.resolution = [150, 300, 600, 1200]
                .iter()
                .position(|n| *n == self.dpi)
                .unwrap_or(1);
            self.color = if self.mono { 2 } else { usize::from(self.gray) };
        }
        cx.notify()
    }
    fn accept(&mut self, cx: &App) -> Result<()> {
        if self.page == Page::Setup {
            let dim = |i| num(&self.setup[i], "纸张尺寸 (mm)", 25., 2000., cx).map(|n| n * MM);
            let paper = [dim(0)?, dim(1)?];
            let margins = if self.hardware {
                None
            } else {
                let margin = |i| num(&self.setup[i], "页边距 (mm)", 0., 500., cx).map(|n| n * MM);
                let m = [margin(2)?, margin(3)?, margin(4)?, margin(5)?];
                ensure!(
                    m[0] + m[2] < paper[0] && m[1] + m[3] < paper[1],
                    "页边距之和不能超过纸张尺寸。"
                );
                Some(m)
            };
            self.paper = paper;
            self.orientation = self.setup_orientation;
            self.margins = margins;
        } else if self.page == Page::Advanced {
            self.dpi = [150, 300, 600, 1200][self.resolution];
            self.gray = self.color != 0;
            self.mono = self.color == 2
        }
        Ok(())
    }
    fn extra(&self, cx: &Context<Self>) -> Div {
        let body = v_flex().w_full().gap_3().pr_3();
        match self.page {
            Page::Setup => body
                .child(section("页面设置", self.p))
                .child(
                    RadioGroup::horizontal("sizes")
                        .children(
                            ["A4", "A3", "Letter", "自定义"]
                                .into_iter()
                                .enumerate()
                                .map(|(n, name)| Radio::new(("size", n)).label(name)),
                        )
                        .selected_index(Some(self.preset))
                        .on_change(cx.listener(|s, i: &usize, w, cx| {
                            s.preset = *i;
                            if let Some(dims) = [[210., 297.], [297., 420.], [215.9, 279.4]].get(*i)
                            {
                                for (field, value) in s.setup.iter().zip(dims) {
                                    field.update(cx, |e, cx| e.set_value(value.to_string(), w, cx))
                                }
                            }
                            cx.notify()
                        })),
                )
                .child(
                    row()
                        .child("宽度 (mm)")
                        .child(field(&self.setup[0], 84.).disabled(self.preset != 3))
                        .child("高度 (mm)")
                        .child(field(&self.setup[1], 84.).disabled(self.preset != 3)),
                )
                .child(
                    RadioGroup::horizontal("setup-rotation")
                        .children([
                            Radio::new("rotate-auto").label("自动"),
                            Radio::new("portrait").label("纵向"),
                            Radio::new("landscape").label("横向"),
                        ])
                        .selected_index(Some(self.setup_orientation))
                        .on_change(cx.listener(|s, v: &usize, _, cx| {
                            s.setup_orientation = *v;
                            cx.notify()
                        })),
                )
                .child(
                    Checkbox::new("hardware")
                        .label("使用打印机最小页边距")
                        .checked(self.hardware)
                        .on_change(cx.listener(|s, v: &bool, _, cx| {
                            s.hardware = *v;
                            cx.notify()
                        })),
                )
                .children(
                    ["左边距", "上边距", "右边距", "下边距"]
                        .into_iter()
                        .enumerate()
                        .map(|(n, name)| {
                            row()
                                .child(label(name))
                                .child(field(&self.setup[n + 2], 90.).disabled(self.hardware))
                                .child("mm")
                        }),
                ),
            Page::Advanced => body
                .child(section("高级设置", self.p))
                .child("分辨率")
                .child(
                    RadioGroup::horizontal("resolution")
                        .children(
                            [150, 300, 600, 1200]
                                .into_iter()
                                .map(|n| Radio::new(("dpi", n as usize)).label(format!("{n} dpi"))),
                        )
                        .selected_index(Some(self.resolution))
                        .on_change(cx.listener(|s, v: &usize, _, cx| {
                            s.resolution = *v;
                            cx.notify()
                        })),
                )
                .child("输出颜色")
                .child(
                    RadioGroup::horizontal("color")
                        .children([
                            Radio::new("rgb").label("彩色"),
                            Radio::new("gray").label("灰度"),
                            Radio::new("mono").label("黑白"),
                        ])
                        .selected_index(Some(self.color))
                        .on_change(cx.listener(|s, v: &usize, _, cx| {
                            s.color = *v;
                            cx.notify()
                        })),
                )
                .child(
                    div()
                        .text_color(self.p.muted)
                        .line_height(px(23.))
                        .child(concat!(
                            "PDFium 按页面生成图像。每面图像上限为 32 MP，",
                            "大纸张会自动降低分辨率。省墨和纸张来源由驱动控制。"
                        )),
                ),
            Page::Manual => body
                .child(section("手动双面 · 放回纸张", self.p))
                .child(format!(
                    concat!(
                        "等待正面打印完毕。将 {} 张纸沿{}翻转，",
                        "按打印机的进纸方向放回纸盒。"
                    ),
                    self.backs.len(),
                    if idx(&self.duplex, cx) == 2 {
                        "短边"
                    } else {
                        "长边"
                    }
                ))
                .child(
                    Checkbox::new("flip-order")
                        .label("逆序提交背面")
                        .checked(self.back_reverse)
                        .on_change(cx.listener(|s, v: &bool, _, cx| {
                            s.back_reverse = *v;
                            cx.notify()
                        })),
                )
                .child(
                    Checkbox::new("flip-angle")
                        .label("背面旋转 180°")
                        .checked(self.back_rotate)
                        .on_change(cx.listener(|s, v: &bool, _, cx| {
                            s.back_rotate = *v;
                            cx.notify()
                        })),
                ),
            _ => body,
        }
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        // Focus can move inside a non-activating owner without the platform
        // sending a separate text-input focus event.
        let focused = self.page == Page::Main
            && self.mode == 0
            && self.percent.read(cx).focus_handle(cx).is_focused(w);
        if focused && !self.percent_focused && self.scale != 3 && !self.busy {
            self.scale = 3;
            self.update(w, cx)
        }
        self.percent_focused = focused;
        let expanded = self.page == Page::Preview;
        let wide = w.viewport_size().width >= px(880.);
        let height = (w.viewport_size().height - px(208.)).max(px(140.));
        let available = (w.viewport_size().width - px(96.)).min(px(1024.));
        let side = if wide && !expanded { px(444.) } else { px(0.) };
        let preview_w = (available - side - px(18.)).max(px(110.));
        let preview_h = if wide || expanded {
            height - px(42.)
        } else {
            height * 0.4
        };
        let paper = self
            .ready
            .as_ref()
            .and_then(|r| r.faces.get(self.face))
            .map_or(A4, |f| f.paper.size);
        let fit = ((f32::from(preview_w) - 64.) / paper[0] as f32)
            .min((f32::from(preview_h) - 64.) / paper[1] as f32)
            .max(0.05);
        let zoom = self.zoom.unwrap_or(fit);
        let [pw, ph] = paper.map(|d| px(d as f32 * zoom));
        let count = self.ready.as_ref().map_or(0, |r| r.faces.len());
        let preview = v_flex()
            .gap_2()
            .min_w_0()
            .flex_1()
            .child(
                row()
                    .child(
                        Button::new("prev")
                            .label("‹")
                            .small()
                            .disabled(self.face == 0 || count == 0 || self.busy)
                            .on_click(
                                cx.listener(|s, _, w, cx| s.jump(s.face.saturating_sub(1), w, cx)),
                            ),
                    )
                    .child(field(&self.number, 52.).disabled(self.busy))
                    .child(format!("/ {count}"))
                    .child(
                        Button::new("next")
                            .label("›")
                            .small()
                            .disabled(self.face + 1 >= count || self.busy)
                            .on_click(cx.listener(|s, _, w, cx| s.jump(s.face + 1, w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("minus")
                            .small()
                            .label("−")
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.zoom = Some((zoom / 1.2).max(0.1));
                                cx.notify()
                            })),
                    )
                    .child(
                        Button::new("fit")
                            .small()
                            .label(if expanded {
                                "自动倍率"
                            } else {
                                "适合窗口"
                            })
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.zoom = None;
                                cx.notify()
                            })),
                    )
                    .when(expanded, |r| r.child(format!("{:.0}%", zoom * 100.)))
                    .child(Button::new("plus").small().label("+").on_click(cx.listener(
                        move |s, _, _, cx| {
                            s.zoom = Some((zoom * 1.2).min(5.));
                            cx.notify()
                        },
                    ))),
            )
            .child(
                div()
                    .id("proof")
                    .w_full()
                    .h(preview_h)
                    .bg(p.panel)
                    .rounded_md()
                    .border_1()
                    .border_color(p.line)
                    .overflow_scroll()
                    .child(
                        div()
                            .min_w_full()
                            .min_h_full()
                            .w(pw + px(48.))
                            .h(ph + px(48.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when_some(self.image.clone(), |d, image| {
                                d.child(
                                    div()
                                        .id("sheet")
                                        .w(pw)
                                        .h(ph)
                                        .flex_none()
                                        .bg(white())
                                        .shadow_md()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                                if e.click_count == 2
                                                    && matches!(s.page, Page::Main | Page::Preview)
                                                    && !s.busy
                                                {
                                                    if expanded {
                                                        s.dismiss(w, cx);
                                                    } else {
                                                        s.open_page(Page::Preview, w, cx)
                                                    }
                                                }
                                            }),
                                        )
                                        .child(img(image).size_full()),
                                )
                            }),
                    ),
            );
        let body = div()
            .flex()
            .w_full()
            .h(height)
            .gap_3()
            .when(!wide && !expanded, |d| d.flex_col())
            .when(!expanded, |d| {
                d.child(
                    div()
                        .id("print-settings")
                        .when(wide, |d| d.w(side).h_full().flex_none())
                        .when(!wide, |d| d.w_full().h(height * 0.6 - px(54.)))
                        .overflow_y_scrollbar()
                        .child(if self.busy {
                            v_flex().p_4().child(self.note.clone())
                        } else if self.page == Page::Main {
                            self.settings(cx)
                        } else {
                            self.extra(cx)
                        }),
                )
            })
            .child(preview);
        let main = self.page == Page::Main;
        let manual = self.page == Page::Manual;
        let sub = matches!(self.page, Page::Setup | Page::Advanced);
        let controls = row()
            .flex_wrap()
            .when(main && !self.busy, |r| {
                r.child(
                    Button::new("setup")
                        .label("页面设置…")
                        .small()
                        .on_click(cx.listener(|s, _, w, cx| s.open_page(Page::Setup, w, cx))),
                )
                .child(
                    Button::new("advanced")
                        .label("高级设置…")
                        .small()
                        .on_click(cx.listener(|s, _, w, cx| s.open_page(Page::Advanced, w, cx))),
                )
                .child(
                    Button::new("proof-details")
                        .label("打印预览")
                        .small()
                        .on_click(cx.listener(|s, _, w, cx| s.open_page(Page::Preview, w, cx))),
                )
            })
            .child(div().flex_1())
            .when(self.busy, |r| {
                r.child(Button::new("stop").label("取消提交").on_click(cx.listener(
                    |s, _, _, cx| {
                        s.cancel.store(true, Ordering::Relaxed);
                        s.note = "正在取消…".into();
                        cx.notify()
                    },
                )))
            })
            .when(!self.busy, |r| {
                r.child(
                    Button::new("cancel")
                        .label(if expanded { "返回" } else { "取消" })
                        .on_click(cx.listener(move |s, _, w, cx| {
                            if s.dismiss(w, cx) {
                                w.close_dialog(cx)
                            }
                        })),
                )
            })
            .when(!expanded && !self.busy, |r| {
                r.child(
                    Button::new("print")
                        .primary()
                        .label(if sub {
                            "确定"
                        } else if manual {
                            "提交背面"
                        } else {
                            "打印"
                        })
                        .disabled(
                            !sub && (self.ticket.is_none()
                                || self.ready.is_none()
                                || self.connecting),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            if sub {
                                match s.accept(cx) {
                                    Ok(()) => {
                                        s.page = Page::Main;
                                        s.update(w, cx)
                                    }
                                    Err(e) => {
                                        s.error = e.to_string();
                                        cx.notify()
                                    }
                                }
                            } else {
                                s.submit(w, cx)
                            }
                        })),
                )
            });
        v_flex()
            .w_full()
            .gap_2()
            .text_size(px(13.))
            .capture_key_down(cx.listener(Self::shortcut))
            .child(body)
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_color(if self.error.is_empty() {
                        p.muted
                    } else {
                        p.error
                    })
                    .child(if self.error.is_empty() {
                        self.note.clone()
                    } else {
                        self.error.clone()
                    }),
            )
            .child(controls)
    }
}
