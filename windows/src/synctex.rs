//! Explicit SyncTeX navigation. The compiler's dependency map, not arbitrary
//! filenames returned by SyncTeX, determines which buffers may be opened.
use super::*;
use anyhow::{Context as _, ensure};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, process::Command, time::Duration};
pub mod follow;
mod outline;
type Sources = HashMap<PathBuf, [u8; 32]>;

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Hit {
    pub page: usize,
    pub at: Point<f32>,
    generation: u64,
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Marker {
    pub(crate) page: usize,
    pub(crate) rect: Bounds<f32>,
}
impl Marker {
    fn mapped(self, sheet: &typeset::Page) -> Self {
        let c = sheet.crop();
        let [x, y] = c.visible([self.rect.left(), self.rect.top()]);
        let [r, b] = c.visible([self.rect.right(), self.rect.bottom()]);
        Self {
            page: self.page,
            rect: Bounds::new(point(x, y), size(r - x, b - y)),
        }
    }
    pub fn layer(self, page: usize, sheet: &typeset::Page) -> Option<Div> {
        let points = sheet.points;
        if page != self.page {
            return None;
        }
        let marker = self.mapped(sheet);
        Some(
            div()
                .absolute()
                .left(relative(marker.rect.left() / points.width))
                .top(relative(marker.rect.top() / points.height))
                .w(relative(marker.rect.size.width / points.width))
                .h(relative(marker.rect.size.height / points.height))
                .min_w(px(30.))
                .min_h(px(12.))
                .border_1()
                .border_color(rgb(0xcfa130))
                .bg(rgba(0xefc23d5f)),
        )
    }
}

#[derive(Default)]
struct CancelQuery(typeset::StopSignal);
impl Drop for CancelQuery {
    fn drop(&mut self) {
        self.0.store(true, std::sync::atomic::Ordering::Release)
    }
}
fn query(
    stop: &typeset::StopSignal,
    custom: &str,
    root: &Path,
    pdf: &Path,
    args: &[&str],
) -> Result<String> {
    let exe = if custom.is_empty() {
        engine::Tools::detect()
            .find("synctex")
            .context("未找到 synctex.exe")?
    } else {
        engine::executable(custom)?
    };
    let mut cmd = Command::new(exe);
    cmd.current_dir(root)
        .env_remove("SYNCTEX_EDITOR")
        .env_remove("SYNCTEX_VIEWER")
        .args(args);
    let result = typeset::execute(&mut cmd, stop, pdf.parent().context("PDF 路径无效")?)?;
    Ok(result)
}

fn field<'a>(output: &'a str, key: &str) -> Option<&'a str> {
    output
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

fn forward(
    stop: &typeset::StopSignal,
    custom: &str,
    root: &Path,
    pdf: &Path,
    file: &Path,
    position: Position,
) -> Result<Marker> {
    forward_optional(stop, custom, root, pdf, file, position)?
        .context("此处没有对应的 PDF 位置，请检查 SyncTeX 设置。")
}
fn forward_optional(
    stop: &typeset::StopSignal,
    custom: &str,
    root: &Path,
    pdf: &Path,
    file: &Path,
    position: Position,
) -> Result<Option<Marker>> {
    let query_text = format!(
        "{}:{}:{}",
        position.line + 1,
        position.character + 1,
        file.display()
    );
    let output = query(
        stop,
        custom,
        root,
        pdf,
        &["view", "-i", &query_text, "-o", &pdf.to_string_lossy()],
    )?;
    let missing = "此处没有对应的 PDF 位置，请检查 SyncTeX 设置。";
    if field(&output, "Page").is_none() {
        return Ok(None);
    }
    let page = field(&output, "Page")
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .context(missing)?;
    let number = |key| {
        field(&output, key)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|x| x.is_finite() && x.abs() < 1_000_000.)
    };
    let height = number("H").unwrap_or(1.).max(1.);
    let left = number("h").or_else(|| number("x")).context(missing)?;
    let top = number("v").or_else(|| number("y")).context(missing)? - height;
    Ok(Some(Marker {
        page: page - 1,
        rect: Bounds::new(
            point(left.max(0.), top.max(0.)),
            size(number("W").unwrap_or(1.).max(1.), height),
        ),
    }))
}

fn inverse(
    stop: &typeset::StopSignal,
    custom: &str,
    root: &Path,
    pdf: &Path,
    hit: Hit,
) -> Result<(PathBuf, Position)> {
    let query_text = format!(
        "{}:{:.4}:{:.4}:{}",
        hit.page + 1,
        hit.at.x,
        hit.at.y,
        pdf.display()
    );
    let output = query(stop, custom, root, pdf, &["edit", "-o", &query_text])?;
    let missing = "未找到对应源码，请检查 SyncTeX 设置。";
    let file = root.join(field(&output, "Input").context(missing)?);
    let line = field(&output, "Line")
        .and_then(|n| n.parse::<u32>().ok())
        .filter(|n| *n > 0)
        .context(missing)?;
    let col = field(&output, "Column")
        .and_then(|n| n.parse::<u32>().ok())
        .unwrap_or(1);
    Ok((file, Position::new(line - 1, col.saturating_sub(1))))
}

fn verified(root: &Path, path: &Path, sources: &Sources) -> Result<Document> {
    let (file, digest) = sources
        .iter()
        .find(|(p, _)| storage::same(path, p))
        .context("定位来源不属于当前预览依赖。")?;
    ensure!(
        latex::safe(root, file) && storage::editable(file),
        "定位来源不属于当前项目。"
    );
    let doc = Document::load(file)?;
    ensure!(
        Sha256::digest(doc.text.as_bytes())[..] == digest[..],
        "源码已修改，请编译后再定位。"
    );
    Ok(doc)
}

impl Tab {
    pub fn hit(&self, p: Point<Pixels>) -> Option<Hit> {
        let pdf = self.pdf.as_ref()?;
        let scroll = &self.pages.scroll;
        let position = p - scroll.offset();
        for page in scroll.top_item()..pdf.pages.len() {
            let rect = self.pages.paper_bounds(page, &pdf.pages)?;
            if rect.top() > position.y {
                break;
            }
            if rect.contains(&position) {
                let size = pdf.pages[page].points;
                let at = point(
                    (position.x - rect.left()) / rect.size.width * size.width,
                    (position.y - rect.top()) / rect.size.height * size.height,
                );
                let [x, y] = pdf.pages[page].crop().source([at.x, at.y]);
                return Some(Hit {
                    page,
                    at: point(x, y),
                    generation: pdf.generation,
                });
            }
        }
        None
    }
    pub(crate) fn place_marker(
        &mut self,
        m: Marker,
        fraction: f32,
        center: bool,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let Some(pdf) = self.pdf.as_ref() else { return };
        let scroll = self.pages.scroll.clone();
        let Some(rect) = self.pages.paper_bounds(m.page, &pdf.pages) else {
            return;
        };

        let viewport = scroll.bounds();
        let pt = pdf.pages[m.page].points;
        let m = m.mapped(&pdf.pages[m.page]);
        let y = if fraction == 0. {
            rect.top() - px(9.)
        } else {
            let source = if center {
                m.rect.center().y
            } else {
                m.rect.top()
            };
            rect.top() + rect.size.height * (source / pt.height)
        };
        let max = scroll.max_offset();
        let offset = viewport.top() + viewport.size.height * fraction - y;
        let offset = if center {
            self.pages.allow_center(offset)
        } else {
            offset.clamp(-max.y, px(0.))
        };
        let x = rect.left() + rect.size.width * (m.rect.left() / pt.width);
        let mut left = scroll.offset().x;
        if x + left < viewport.left() || x + left > viewport.right() {
            left = (viewport.center().x - x).clamp(-max.x, px(0.));
        }
        scroll.set_offset(point(left, offset));
        self.pages.refresh(w, cx);
        cx.notify()
    }
}

enum Found {
    Paper(Marker),
    Source(Document, Position),
}

impl Workspace {
    fn highlight(&mut self, i: usize, m: Marker, generation: u64, cx: &mut Context<Self>) -> bool {
        let tab = &mut self.tabs[i];
        if tab.pdf.as_ref().is_none_or(|p| m.page >= p.pages.len()) {
            return false;
        }
        tab.pages.highlight = Some(m);
        tab.pages.clear_marker = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(t) = this.tabs.get_mut(i)
                    && t.pdf.as_ref().is_some_and(|p| p.generation == generation)
                {
                    t.pages.highlight = None;
                    cx.notify()
                }
            });
        }));
        true
    }
    pub fn locate(
        &mut self,
        reverse: Option<(usize, Hit)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.follow.cancel();
        if self.building.is_some() {
            return Ok(());
        }
        let source = if reverse.is_some() {
            self.active
        } else if let Some(i) = self.editor_index() {
            i
        } else {
            if !self.tabs.is_empty() {
                anyhow::bail!("请先成功编译文档，再定位 PDF。")
            }
            return Ok(());
        };
        let Some(active) = self.tabs.get(source) else {
            return Ok(());
        };
        if reverse.is_none() && storage::markdown(&active.doc.path) {
            anyhow::bail!("Markdown 文档在编辑区实时排版。")
        }
        let missing = "请先成功编译文档，再定位 PDF。";
        let i = reverse
            .map(|p| p.0)
            .or_else(|| self.entry_for(self.active))
            .context(missing)?;
        let entry = self.tabs.get(i).context(missing)?;
        let pdf = entry.pdf.as_ref().context(missing)?;
        let revision = pdf.revision;
        let generation = pdf.generation;
        if let Some((_, hit)) = reverse {
            ensure!(hit.generation == generation, "预览已更新，请重新选择位置。")
        }
        ensure!(
            entry.revision == revision && !entry.failed && (reverse.is_some() || !active.dirty),
            "源码已修改，请编译后再定位。"
        );
        let sources = entry.inputs.as_ref().context(missing)?.sources.clone();
        let file = pdf.file.clone();
        let anchor = active.editor.read(cx).cursor_position();
        let path = active.doc.path.clone();
        let root = self.project.root.clone();
        let id = active.editor.entity_id();
        let custom = self.settings.synctex_path.clone();
        let guard = CancelQuery::default();
        let stop = guard.0.clone();
        let work = cx.background_spawn(async move {
            if let Some((_, hit)) = reverse {
                let (source, position) = inverse(&stop, &custom, &root, &file, hit)?;
                Ok(Found::Source(verified(&root, &source, &sources)?, position))
            } else {
                verified(&root, &path, &sources)?;
                forward(&stop, &custom, &root, &file, &path, anchor).map(Found::Paper)
            }
        });
        self.navigation = Some(cx.spawn_in(w, async move |this, cx| {
            let _guard = guard;
            let result = work.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this.building.is_some()
                    || !this.tabs.get(i).is_some_and(|t| {
                        t.revision == revision
                            && t.pdf
                                .as_ref()
                                .is_some_and(|pdf| pdf.generation == generation)
                    })
                    || !(if reverse.is_some() {
                        this.current()
                    } else {
                        this.editor_tab()
                    })
                    .is_some_and(|t| {
                        t.editor.entity_id() == id && t.editor.read(cx).cursor_position() == anchor
                    })
                {
                    return;
                }
                match result {
                    Ok(Found::Paper(m)) => {
                        if !this.highlight(i, m, generation, cx) {
                            return;
                        }
                        if !this
                            .layout
                            .owner(Key::Preview(i))
                            .is_some_and(|(_, g)| g.active == Key::Preview(i))
                        {
                            this.activate(Key::Preview(i), w, cx);
                        }
                        let weak = cx.weak_entity();
                        w.on_next_frame(move |w, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                if this.navigation.is_some()
                                    && let Some(t) = this.tabs.get_mut(i)
                                    && t.pages.highlight == Some(m)
                                    && t.pdf.as_ref().is_some_and(|p| p.generation == generation)
                                {
                                    let center = this.settings.follow_mode == 1;
                                    t.place_marker(
                                        m,
                                        if center { 0.5 } else { 0.35 },
                                        center,
                                        w,
                                        cx,
                                    )
                                }
                            });
                        });
                    }
                    Ok(Found::Source(doc, position)) => {
                        let name = doc
                            .path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        let index = if let Some(j) = this
                            .tabs
                            .iter()
                            .position(|t| storage::same(&t.doc.path, &doc.path))
                        {
                            if this.tabs[j].dirty || this.tabs[j].doc.text != doc.text {
                                this.message = "源码已修改，请编译后再进行反向定位。".into();
                                cx.notify();
                                return;
                            }
                            j
                        } else {
                            this.attach(doc, w, cx)
                        };
                        this.activate(Key::Source(index), w, cx);
                        this.tabs[index]
                            .editor
                            .update(cx, |e, cx| e.set_cursor_position(position, w, cx));
                        this.message = format!("已定位到 {name}:{}", position.line + 1);
                    }
                    Err(e) => this.message = format!("定位失败。{e:#}"),
                }
                cx.notify()
            });
        }));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    #[ignore = "requires TeX Live and SyncTeX"]
    fn child_round_trip() -> Result<()> {
        check_child(false)?;
        check_child(true)
    }
    fn check_child(cached: bool) -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("章节 fixtures");
        std::fs::create_dir(&root)?;
        let main = root.join("main.tex");
        let part = root.join("part.tex");
        let contents = if cached {
            r"\documentclass{article}
\def\filepart{part}
\begin{document}
Start.\newpage
\input{\filepart}
\end{document}"
        } else {
            "\\documentclass{article}\n\\begin{document}\nStart.\\newpage\n\\input{part}\n\\end{document}"
        };
        std::fs::write(&main, contents)?;
        std::fs::write(&part, "% comment\r\nSecond page.")?;
        let (pdf, inputs) = if cached {
            typeset::cached_example(&root, &main, contents)?
        } else {
            (
                typeset::compile(&main, &Default::default(), 0, "")?.0,
                latex::Inputs::scan(&root, &main, contents),
            )
        };
        let m = forward(
            &Default::default(),
            "",
            &root,
            &pdf.file,
            &part,
            Position::new(1, 2),
        )?;
        assert_eq!(m.page, 1);
        let (path, pos) = inverse(
            &Default::default(),
            "",
            &root,
            &pdf.file,
            Hit {
                page: m.page,
                at: m.rect.center(),
                generation: pdf.generation,
            },
        )?;
        let doc = verified(&root, &path, &inputs.sources)?;
        assert!(storage::same(&doc.path, &part));
        assert_eq!(pos.line, 1);
        std::fs::write(&part, "changed")?;
        assert!(verified(&root, &path, &inputs.sources).is_err());
        assert!(verified(&root, &root.join("missing.tex"), &inputs.sources).is_err());
        Ok(())
    }
}
