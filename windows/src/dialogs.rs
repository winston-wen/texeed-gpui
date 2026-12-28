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
