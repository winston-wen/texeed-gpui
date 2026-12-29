//! A selection lives in unscrolled preview coordinates, scoped to one
//! document generation. Only visible bands are exported, in reading order.
use super::*;
use crate::{crop::Crop, pdfium::Tile, typeset::Page};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageEncoder as _, codecs::png::PngEncoder};
use std::time::Duration;
const LIMIT: usize = 8_000_000;
type Pos = Point<Pixels>;
type Rect = Bounds<Pixels>;

pub(super) fn validate(e: &Value) -> Result<()> {
    let blocks = array(&e["PdfBlocks"]);
    ensure!(blocks.len() <= 16, "PDF 区块过多。");
    let mut total = 0;
    for b in blocks {
        let data = text(&b["ImageBase64"]);
        ensure!(
            data.len() <= LIMIT * 4 / 3 + 4 && b["Page"].as_u64().unwrap_or_default() > 0,
            "PDF 选区数据无效。"
        );
        let png = STANDARD.decode(data)?;
        total += png.len();
        ensure!(
            total <= LIMIT && png.starts_with(b"\x89PNG\r\n\x1a\n"),
            "PDF 截图无效或超过 8 MB。"
        )
    }
    Ok(())
}
pub(in crate::ai) fn message(question: String, entries: &[Value]) -> Value {
    let mut images = entries
        .iter()
        .flat_map(|e| array(&e["PdfBlocks"]).iter().chain(array(&e["Images"])))
        .filter_map(|b| b["ImageBase64"].as_str())
        .peekable();
    if images.peek().is_none() {
        return json!({"role":"user","content":question});
    }
    let caption = if question.is_empty() {
        "用户粘贴的图片（资料）"
    } else {
        &question
    };
    let mut parts = vec![json!({"type":"input_text","text":caption})];
    parts.extend(images.map(
        |png| json!({"type":"input_image","image_url":format!("data:image/png;base64,{png}")}),
    ));
    json!({"role":"user","content":parts})
}
fn bands(c: &Crop, [x, y, r, b]: [f32; 4]) -> Vec<[f32; 4]> {
    let mut offset = 0.;
    let mut parts = vec![];
    for band in &c.bands {
        let next = offset + (band.end - band.start);
        let top = y.max(offset);
        let bottom = b.min(next);
        if top < bottom {
            parts.push([
                c.left + x,
                band.start + (top - offset),
                c.left + r,
                band.start + (bottom - offset),
            ])
        }
        offset = next;
    }
    parts
}
struct Region {
    page: Page,
    rect: [f32; 4],
}
fn capture(regions: Vec<Region>, file: String) -> Result<Value> {
    let first = &regions.first().context("请拖动选择一个区域。")?.page;
    let last = regions.last().unwrap().page.index;
    let revision = first.doc.fingerprint().to_owned();
    let title = format!("PDF 第 {}–{} 页 · 区域", first.index + 1, last + 1);
    let mut blocks = vec![];
    let mut total = 0;
    for Region { page, rect } in regions {
        let c = &page.geometry.full;
        let scale = 2f32.min((4_000_000. / (c.width * c.height)).sqrt());
        let width = (c.width * scale).floor().max(1.) as usize;
        let height = (c.height * scale).floor().max(1.) as usize;
        let pixels = |a: f32, b: f32, len: f32, n: usize| {
            let start = ((a / len * n as f32).floor() as usize).min(n - 1);
            let end = ((b / len * n as f32).ceil() as usize).clamp(start + 1, n);
            (start, end - start)
        };
        let (l, w) = pixels(rect[0], rect[2], c.width, width);
        let (t, h) = pixels(rect[1], rect[3], c.height, height);
        let mut rgba = page.doc.render(
            page.index,
            c,
            Tile {
                extent: [width, height],
                origin: [l, t],
                size: [w, h],
            },
        )?;
        for pixel in rgba.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2)
        }
        let mut png = vec![];
        PngEncoder::new(&mut png).write_image(
            &rgba,
            w as u32,
            h as u32,
            image::ExtendedColorType::Rgba8,
        )?;
        total += png.len();
        ensure!(total <= LIMIT, "选区截图超过 8 MB，请缩小选区。");
        let [x, y, w, h] = page.doc.page_rect(page.index, rect)?;
        blocks.push(json!({"Page":page.index+1,"X":x,"Y":y,"Width":w,"Height":h,"ImageBase64":STANDARD.encode(png),"gpuiView":rect}));
    }
    Ok(
        json!({"Id":uid(),"Title":title,"Selected":true,"Question":"","IsPoint":false,"PdfRevision":revision,"PdfBlocks":blocks,"gpuiMainFile":file}),
    )
}

#[derive(Clone, Copy)]
struct Drag {
    slot: usize,
    generation: u64,
    start: Pos,
    end: Pos,
    cursor: Pos,
    dragging: bool,
}
impl Drag {
    fn rect(self) -> Option<Rect> {
        let a = self.start;
        let b = self.end;
        let s = size((a.x - b.x).abs(), (a.y - b.y).abs());
        (s.width >= px(2.) && s.height >= px(2.))
            .then(|| Bounds::new(point(a.x.min(b.x), a.y.min(b.y)), s))
    }
    fn valid(self, t: &Tab) -> bool {
        t.pdf
            .as_ref()
            .is_some_and(|p| p.generation == self.generation)
    }
    fn update(&mut self, t: &Tab, pos: Pos) {
        let scroll = &t.pages.scroll;
        let pt = pos - scroll.offset();
        let start = self.start;
        let bounds = scroll.bounds();
        let max = scroll.max_offset();
        self.end = point(
            pt.x.clamp(start.x - px(1600.), start.x + px(1600.))
                .clamp(bounds.left(), bounds.right() + max.x),
            pt.y.clamp(start.y - px(2400.), start.y + px(2400.))
                .clamp(bounds.top(), bounds.bottom() + max.y),
        );
        self.cursor = pos
    }
    fn regions(self, t: &Tab) -> Result<Vec<Region>> {
        ensure!(self.valid(t), "PDF 已更新，请重新圈选。");
        let pages = &t.pdf.as_ref().unwrap().pages;
        let area = self.rect().context("请拖动选择一个区域。")?;
        let mut parts = vec![];
        let mut count = 0;
        for (n, page) in pages.iter().enumerate() {
            let Some(paper) = t.pages.paper_bounds(n, pages) else {
                continue;
            };
            if paper.top() > area.bottom() {
                break;
            }
            let part = area.intersect(&paper);
            if part.size.width < px(2.) || part.size.height < px(2.) {
                continue;
            }
            count += 1;
            let crop = page.crop();
            let x = |v: Pixels| (v - paper.left()) / paper.size.width * crop.width;
            let y = |v: Pixels| (v - paper.top()) / paper.size.height * crop.height;
            for rect in bands(
                crop,
                [
                    x(part.left()),
                    y(part.top()),
                    x(part.right()),
                    y(part.bottom()),
                ],
            ) {
                ensure!(
                    count <= 3 && parts.len() < 16,
                    "选区最多跨 3 页、16 个压缩区块，请缩小范围后重选。"
                );
                parts.push(Region {
                    page: page.clone(),
                    rect,
                })
            }
        }
        ensure!(!parts.is_empty(), "请在页面内选择一个区域。");
        Ok(parts)
    }
}
#[derive(Default)]
pub(in crate::ai) struct Selection {
    drag: Option<Drag>,
    scroll: Option<Task<()>>,
    pending: Option<(usize, u64, String)>,
}

impl Workspace {
    pub(crate) fn clear_pdf_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let s = &mut self.ai.notes.pdf;
        s.scroll = None;
        let had = s.drag.take().is_some();
        if had {
            cx.notify()
        }
        had
    }
    pub(crate) fn begin_pdf_drag(&mut self, i: usize, e: &MouseDownEvent, cx: &mut Context<Self>) {
        self.clear_pdf_drag(cx);
        if e.modifiers.modified() || self.ai.notes.pdf.pending.is_some() {
            return;
        }
        let t = &self.tabs[i];
        let Some(pdf) = &t.pdf else { return };
        let start = e.position - t.pages.scroll.offset();
        self.ai.notes.pdf.drag = Some(Drag {
            slot: i,
            generation: pdf.generation,
            start,
            end: start,
            cursor: e.position,
            dragging: true,
        })
    }
    pub(crate) fn move_pdf_drag(&mut self, pos: Pos, cx: &mut Context<Self>) {
        let s = &mut self.ai.notes.pdf;
        let Some(d) = s.drag.as_mut().filter(|d| d.dragging) else {
            return;
        };
        let Some(t) = self.tabs.get(d.slot).filter(|t| d.valid(t)) else {
            self.clear_pdf_drag(cx);
            return;
        };
        d.update(t, pos);
        if d.rect().is_some() && s.scroll.is_none() {
            s.scroll = Some(cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(40))
                        .await;
                    if !weak
                        .update(cx, |ws, cx| {
                            let Some(d) = ws.ai.notes.pdf.drag.as_mut().filter(|d| d.dragging)
                            else {
                                return false;
                            };
                            let Some(t) = ws.tabs.get(d.slot).filter(|t| d.valid(t)) else {
                                return false;
                            };
                            let scroll = &t.pages.scroll;
                            let bounds = scroll.bounds();
                            let dy = if d.cursor.y < bounds.top() + px(32.) {
                                24.
                            } else if d.cursor.y > bounds.bottom() - px(32.) {
                                -24.
                            } else {
                                return true;
                            };
                            let mut offset = scroll.offset();
                            offset.y = (offset.y + px(dy)).clamp(-scroll.max_offset().y, px(0.));
                            if scroll.offset() != offset {
                                scroll.set_offset(offset);
                                d.update(t, d.cursor);
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            }))
        }
        cx.notify()
    }
    pub(crate) fn finish_pdf_drag(
        &mut self,
        pos: Pos,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let s = &mut self.ai.notes.pdf;
        s.scroll = None;
        let Some(mut d) = s.drag.take() else {
            return false;
        };
        if !d.dragging {
            s.drag = Some(d);
            return false;
        }
        let Some(t) = self.tabs.get(d.slot).filter(|t| d.valid(t)) else {
            return true;
        };
        d.update(t, pos);
        d.dragging = false;
        let target = self
            .ai
            .notes
            .marking
            .filter(|(key, _)| *key == Key::Preview(d.slot));
        if d.rect().is_none() {
            if target.is_some() {
                self.message = "请拖动选择一个区域。".into();
                cx.notify()
            }
            return target.is_some();
        }
        s.drag = Some(d);
        if let Some((_, j)) = target {
            self.collect_pdf(d.slot, Some(j), pos, w, cx)
        }
        cx.notify();
        true
    }
    pub(crate) fn pdf_outline(&self, i: usize) -> Option<Div> {
        let d = self.ai.notes.pdf.drag?;
        let t = self.tabs.get(i)?;
        if i != d.slot || !d.valid(t) {
            return None;
        }
        let mut r = d.rect()?;
        let scroll = &t.pages.scroll;
        r.origin += scroll.offset();
        let view = scroll.bounds();
        let r = r.intersect(&view);
        if r.size.width <= px(0.) || r.size.height <= px(0.) {
            return None;
        }
        Some(
            div()
                .absolute()
                .left(r.left() - view.left())
                .top(r.top() - view.top())
                .w(r.size.width)
                .h(r.size.height)
                .bg(rgba(0xffd26428))
                .border_2()
                .border_color(rgb(0xdaa520)),
        )
    }
    fn collect_pdf(
        &mut self,
        i: usize,
        target: Option<usize>,
        pos: Pos,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ai.notes.pdf.pending.is_some() {
            return;
        }
        let key = Key::Preview(i);
        let result = (|| -> Result<()> {
            let j = self.target_for_note(key, target, w, cx)?;
            let tab = self.tabs.get(i).context("PDF 已关闭。")?;
            ensure!(tab.pdf.is_some(), "预览尚未生成。");
            let Some(d) = self.ai.notes.pdf.drag.filter(|d| d.slot == i) else {
                self.stop_marking(cx);
                self.ai.notes.marking = Some((key, j));
                self.message = "PDF AI 圈点：拖动选择区域；Esc 退出".into();
                return Ok(());
            };
            let regions = d.regions(tab)?;
            let file = tab
                .doc
                .path
                .strip_prefix(&self.project.root)?
                .to_string_lossy()
                .into_owned();
            let stamp = (i, d.generation, uid());
            self.ai.notes.pdf.pending = Some(stamp.clone());
            let work = cx.background_spawn(async move { capture(regions, file) });
            cx.spawn_in(w, async move |ws, cx| {
                let result = work.await;
                let _ = ws.update_in(cx, |ws, w, cx| {
                    if ws.ai.notes.pdf.pending.as_ref() != Some(&stamp) {
                        return;
                    }
                    ws.ai.notes.pdf.pending = None;
                    if ws.ai.notes.pdf.drag.is_none() {
                        return;
                    }
                    ws.clear_pdf_drag(cx);
                    if !ws.tabs.get(i).is_some_and(|t| d.valid(t)) {
                        ws.message = "PDF 已更新，请重新圈选。".into();
                        return;
                    }
                    if let Err(err) =
                        result.and_then(|entry| ws.add_document_entry(key, j, entry, pos, w, cx))
                    {
                        ws.message = format!("AI 框选失败：{err:#}")
                    }
                });
            })
            .detach();
            Ok(())
        })();
        if let Err(err) = result {
            self.clear_pdf_drag(cx);
            self.message = format!("AI 框选失败：{err:#}")
        }
        cx.notify()
    }
    pub(crate) fn paper_popup(
        &mut self,
        i: usize,
        pos: Pos,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nav.close();
        let t = &self.tabs[i];
        let hit = t.hit(pos);
        let point = pos - t.pages.scroll.offset();
        let has_pdf = t.pdf.is_some();
        let version = t.export_version();
        let label = crate::export::label(version);
        let active = self.marking_document(Key::Preview(i));
        let selection = self.ai.notes.pdf.drag.is_some_and(|d| {
            d.slot == i && d.valid(t) && d.rect().is_some_and(|r| r.contains(&point))
        });
        let pending = self.ai.notes.pdf.pending.is_some();
        if !selection && !pending {
            self.clear_pdf_drag(cx);
        }
        let enabled = has_pdf && !pending && (!active || selection);
        let choices = self.note_targets("AI 圈点");
        let owner = cx.weak_entity();
        let menu = PopupMenu::build(w, cx, move |mut menu, w, cx| {
            let host = owner.clone();
            menu = menu.item(
                PopupMenuItem::new("跳转到源码")
                    .disabled(hit.is_none())
                    .on_click(move |_, w, cx| {
                        if let Some(hit) = hit {
                            let _ = host.update(cx, |ws, cx| ws.run(Cmd::Inverse(i, hit), w, cx));
                        }
                    }),
            );
            let host = owner.clone();
            let build = move |(j, label, name): (Option<usize>, String, String)| {
                let host = host.clone();
                let hint = name.clone();
                PopupMenuItem::element(move |_, _| {
                    let hint = hint.clone();
                    div()
                        .id(("pdf-note", j.unwrap_or(usize::MAX)))
                        .child(label.clone())
                        .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                })
                .accessibility_label(name)
                .disabled(!enabled)
                .on_click(move |_, w, cx| {
                    let _ = host.update(cx, |ws, cx| ws.collect_pdf(i, j, pos, w, cx));
                })
            };
            for dest in choices.iter().take(3) {
                menu = menu.item(build(dest.clone()))
            }
            if choices.len() > 3 {
                menu = menu.submenu("批注到会话", w, cx, move |mut m, _, _| {
                    for dest in choices.iter().skip(3) {
                        m = m.item(build(dest.clone()))
                    }
                    m
                })
            }
            if active {
                let host = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new("结束 AI 圈点").on_click(move |_, _, cx| {
                        let _ = host.update(cx, |ws, cx| ws.stop_marking(cx));
                    }),
                )
            }
            menu.item(
                PopupMenuItem::new(label)
                    .disabled(version.is_none())
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |ws, cx| {
                            ws.run(Cmd::Export(i, version.map(std::sync::Arc::new)), w, cx)
                        });
                    }),
            )
        });
        self.open_context(menu, pos, w, cx)
    }
}

impl Workspace {
    pub(super) fn locate_pdf_note(
        &mut self,
        e: &Value,
        block: &Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let name = text(&e["gpuiMainFile"]);
        let id = text(&e["PdfRevision"]).to_owned();
        let n = block["Page"]
            .as_u64()
            .and_then(|n| n.checked_sub(1))
            .context("页码无效。")? as usize;
        let (i, page) = self
            .tabs
            .iter()
            .enumerate()
            .find_map(|(i, t)| {
                let p = t.pdf.as_ref()?.pages.get(n)?;
                let same = if name.is_empty() {
                    p.doc.matches_revision(&id)
                } else {
                    t.doc.path == self.project.root.join(name)
                };
                same.then_some((i, p.clone()))
            })
            .context("未找到对应的 PDF 预览。")?;
        let rect = serde_json::from_value::<[f32; 4]>(block["gpuiView"].clone()).ok();
        let generation = page.generation;
        let work = cx.background_spawn(async move { page.doc.fingerprint() == id });
        self.navigation = Some(cx.spawn_in(w, async move |this, cx| {
            let same = work.await;
            let _ = this.update_in(cx, |ws, w, cx| {
                if !same
                    || !ws
                        .tabs
                        .get(i)
                        .and_then(|t| t.pdf.as_ref())
                        .is_some_and(|p| p.generation == generation)
                {
                    ws.message = "PDF 已更新，原截图仍在批注中。".into();
                    cx.notify();
                    return;
                }
                ws.activate(Key::Preview(i), w, cx);
                let weak = cx.weak_entity();
                w.on_next_frame(move |w, cx| {
                    let _ = weak.update(cx, |ws, cx| {
                        if ws.navigation.is_none() || ws.layout.focused != Some(Key::Preview(i)) {
                            return;
                        }
                        let Some(t) = ws
                            .tabs
                            .get_mut(i)
                            .filter(|t| t.pdf.as_ref().is_some_and(|p| p.generation == generation))
                        else {
                            return;
                        };
                        if let Some([x, y, r, b]) = rect {
                            let m = crate::synctex::Marker {
                                page: n,
                                rect: Bounds::new(point(x, y), size(r - x, b - y)),
                            };
                            t.pages.highlight = Some(m);
                            t.place_marker(m, 0.5, true, w, cx);
                            t.pages.clear_marker = Some(cx.spawn(async move |this, cx| {
                                cx.background_executor().timer(Duration::from_secs(2)).await;
                                let _ = this.update(cx, |ws, cx| {
                                    if let Some(t) = ws.tabs.get_mut(i)
                                        && t.pages.highlight == Some(m)
                                    {
                                        t.pages.highlight = None;
                                        cx.notify()
                                    }
                                });
                            }));
                        } else {
                            t.pages.scroll.scroll_to_top_of_item(n);
                            t.pages.refresh(w, cx)
                        }
                        cx.notify()
                    });
                })
            });
        }));
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn compressed_bands_skip_hidden_content() {
        let c = Crop {
            left: 30.,
            width: 240.,
            height: 100.,
            bands: vec![10.0..50.0, 200.0..260.0],
        };
        assert_eq!(
            bands(&c, [2., 25., 20., 70.]),
            vec![[32., 35., 50., 50.], [32., 200., 50., 230.]]
        );
        assert_eq!(bands(&c, [1., 0., 10., 40.]), vec![[31., 10., 40., 50.]]);
    }
    #[::core::prelude::v1::test]
    fn screenshot_order_and_invalid_payload() {
        let entry =
            json!({"PdfBlocks":[{"Page":1,"ImageBase64":"ABC"},{"Page":2,"ImageBase64":"DEF"}]});
        assert!(validate(&entry).is_err());
        let payload = message("截图".to_owned(), &[entry]);
        assert_eq!(payload["content"][0]["text"], "截图");
        assert_eq!(
            payload["content"][1]["image_url"],
            "data:image/png;base64,ABC"
        );
        assert_eq!(
            payload["content"][2]["image_url"],
            "data:image/png;base64,DEF"
        );
    }
}
