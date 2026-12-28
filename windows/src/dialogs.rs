//! Native pickers run on the dialog thread. Nested message pumping while
//! holding the GPUI app borrow can re-enter caret, stream or layout callbacks.
use super::*;

impl Workspace {
    pub fn choose_document(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        let new = cmd == Cmd::New;
        let separate = cmd == Cmd::Separate;
        let mut dialog = FileDialog::new().set_parent(w).set_title(if new {
            "新建文档"
        } else if separate {
            "作为独立项目打开"
        } else {
            "打开文档"
        });
        if new {
            dialog = dialog.set_file_name("main");
            if let Some(dir) = self.current().and_then(|t| t.doc.path.parent()) {
                dialog = dialog.set_directory(dir)
            }
        } else {
            dialog = dialog.add_filter("支持的文档", &["tex", "md", "markdown"]);
        }
        if !separate {
            dialog = dialog.add_filter("LaTeX 文档", &["tex"]).add_filter(
                "Markdown 文档",
                if new {
                    &["md"][..]
                } else {
                    &["md", "markdown"][..]
                },
            );
        }
        cx.spawn_in(w, async move |this, cx| {
            let result = if new {
                dialog.save_file().await
            } else {
                dialog.pick_file().await
            };
            let Some(file) = result else { return };
            let mut path = file.path().to_owned();
            let _ = this.update_in(cx, |this, w, cx| {
                let mut open = || -> Result<()> {
                    let mut exists = false;
                    if new {
                        if path.extension().is_none() {
                            path.set_extension("tex");
                        }
                        exists = path.try_exists()?;
                        if !exists {
                            storage::create(&path)?
                        }
                    }
                    this.open(&path, separate, w, cx)?;
                    if exists {
                        this.message = "文件已存在，已保留原内容。".into()
                    }
                    Ok(())
                };
                if let Err(err) = open() {
                    this.message = format!("{err:#}")
                }
                cx.notify()
            });
        })
        .detach()
    }

    pub fn choose_export(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(t) = self.tabs.get(i) else { return };
        let Some(pdf) = &t.pdf else { return };
        let name = t.doc.path.with_extension("pdf");
        let dialog = FileDialog::new()
            .set_parent(w)
            .add_filter("PDF", &["pdf"])
            .set_file_name(name.file_name().unwrap().to_string_lossy());
        let (path, lease) = pdf.export_source();
        cx.spawn_in(w, async move |this, cx| {
            let Some(dest) = dialog.save_file().await else {
                return;
            };
            let copied = cx
                .background_spawn(async move {
                    let _lease = lease;
                    std::fs::copy(path, dest.path())
                })
                .await;
            if let Err(err) = copied {
                let _ = this.update(cx, |this, cx| {
                    this.message = format!("导出 PDF 失败。{err}");
                    cx.notify()
                });
            }
        })
        .detach()
    }
}

impl Workspace {
    pub fn information(&self, about: bool, w: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::{WindowExt, h_flex, scroll::ScrollableElement, v_flex};
        let p = self.p;
        const NOTES: [&str; 3] = [
            "编辑器字体可在排版设置中选择。PDF 预览栏可选择跟随光标、跟随视图、双向跟随或不跟随，选择会自动保存。",
            "开启实时预览后，修改 TeX 会在短暂延迟后自动保存并编译。编译需要 TeX Live 或 MiKTeX，也支持配置 Tectonic。中文文档建议使用 ctex 宏包和 XeLaTeX。",
            "动态生成的文件路径、外部目录引用需要手动整理到主文件目录内。",
        ];
        w.open_alert_dialog(cx, move |dialog, w, _| {
            let d = dialog.ok_text("确定").on_ok(|_, _, _| true);
            if about {
                return d.title("关于 TeXeed").width(px(430.)).child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(18.))
                                .child(format!("TeXeed {}", env!("CARGO_PKG_VERSION"))),
                        )
                        .child("原生 Windows LaTeX 工作区")
                        .child(div().h(px(1.)).bg(p.line).my_1())
                        .child(
                            div()
                                .text_color(p.muted)
                                .child("Rust · GPUI · GPUI Component · PDFium"),
                        ),
                );
            }
            let height = (w.viewport_size().height - px(200.)).clamp(px(96.), px(550.));
            let wide = w.viewport_size().width >= px(975.);
            let mut left = v_flex().min_w_0().flex_1();
            let mut right = v_flex().min_w_0().flex_1();
            let mut help = v_flex()
                .w_full()
                .pr_2()
                .text_size(px(13.))
                .child(div().mb_2().line_height(px(21.)).child(
                "打开主 .tex 文件会自动加载项目依赖。打开 .md 或 .markdown 文件可边看排版边编辑。",
            ));
            for (section, items) in [
                (
                    "窗口与分栏",
                    &[
                        ("Alt", "激活菜单"),
                        ("F11", "进入或退出全屏"),
                        ("Ctrl+B", "折叠或展开工作区"),
                        ("Ctrl+Tab / Ctrl+Shift+Tab", "切换当前分栏的下一或上一标签"),
                    ][..],
                ),
                (
                    "编辑与编译",
                    &[
                        ("Ctrl+S", "保存 Markdown，或保存 TeX 并编译"),
                        ("Ctrl+Enter", "编译 TeX 文档"),
                        ("Ctrl+Space", "自动补全命令、标签和文献引用"),
                        ("Ctrl+/", "切换 Markdown 源码视图或 TeX 注释"),
                        ("Tab / Shift+Tab", "缩进或取消缩进"),
                        ("Ctrl+Shift+F", "格式化文档"),
                        ("Ctrl+F / Ctrl+H", "文件内查找或替换"),
                        ("Alt+左键单击", "添加光标"),
                        ("Alt+左键拖动", "列框选"),
                        ("Esc", "返回单光标"),
                    ][..],
                ),
                (
                    "PDF 预览",
                    &[
                        ("Ctrl+J", "按源码光标定位 PDF"),
                        ("Ctrl+左键", "跳转到源码，也可使用 PDF 右键菜单"),
                        ("Ctrl+I", "临时切换页面配色，再按一次还原"),
                        ("Ctrl+滚轮", "以鼠标下的内容为中心缩放"),
                        ("Ctrl+P", "打印与预览"),
                    ][..],
                ),
            ] {
                let mut group = v_flex().flex_none().w_full();
                group = group.child(
                    h_flex()
                        .flex_none()
                        .gap_2()
                        .h(px(32.))
                        .text_color(p.accent)
                        .child(section)
                        .child(div().h(px(1.)).flex_1().bg(p.line)),
                );
                for &(key, action) in items {
                    group = group.child(
                        h_flex()
                            .flex_none()
                            .min_h(px(26.))
                            .line_height(px(21.))
                            .items_start()
                            .child(
                                div()
                                    .w(if wide {
                                        px(183.)
                                    } else {
                                        (w.viewport_size().width * 0.35).min(px(198.))
                                    })
                                    .flex_none()
                                    .text_color(p.muted)
                                    .child(key),
                            )
                            .child(div().min_w_0().flex_1().child(action)),
                    )
                }
                if wide {
                    if section == "编辑与编译" {
                        right = right.child(group)
                    } else {
                        left = left.child(group)
                    }
                } else {
                    help = help.child(group)
                }
            }
            if wide {
                help = help.child(
                    h_flex()
                        .items_start()
                        .gap_6()
                        .w_full()
                        .flex_none()
                        .child(left)
                        .child(right),
                )
            }
            help = help.child(div().h(px(1.)).bg(p.line).mt_3());
            for note in NOTES {
                help = help.child(
                    div()
                        .flex_none()
                        .mt_2()
                        .line_height(px(21.))
                        .text_color(p.muted)
                        .child(note),
                )
            }
            d.title("TeXeed 使用说明")
                .width(if wide { px(920.) } else { px(610.) })
                .child(
                    div()
                        .id("help-content")
                        .max_h(height)
                        .child(help)
                        .overflow_y_scrollbar(),
                )
        });
    }
}
