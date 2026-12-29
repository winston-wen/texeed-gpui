//! Clipboard pictures are part of one annotation or a stand-alone attachment.
//! Decode off the window thread. Associate the result with the originating
//! editor and entry ID even if focus moves while encoding the PNG.
use super::*;
use anyhow::{Context as _, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::{
    Sizable,
    button::{Button, ButtonVariants},
    h_flex, v_flex,
};
use std::{cell::RefCell, collections::VecDeque, io::Cursor, sync::Arc};

const SINGLE: usize = 8 * 1024 * 1024;
const COMBINED: usize = 16 * 1024 * 1024;
const TOO_LARGE: &str = "单张图片最多 8 MB，一条批注的图片合计最多约 12 MB。";
fn decode(raw: &[u8]) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::new(Cursor::new(raw)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    Ok(reader.decode()?)
}
fn png(pic: &image::DynamicImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    pic.write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}
fn pasted(bytes: &[u8]) -> Result<Value> {
    let input = decode(bytes)?;
    let data = png(&input)?;
    ensure!(data.len() <= SINGLE, TOO_LARGE);
    Ok(json!({"ImageBase64":STANDARD.encode(data),"gpuiImageId":uid()}))
}
fn checked(s: &str) -> Result<Vec<u8>> {
    ensure!(s.len() <= SINGLE.div_ceil(3) * 4, TOO_LARGE);
    let bytes = STANDARD.decode(s)?;
    ensure!(
        bytes.len() <= SINGLE && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "图片格式无效，已保留原内容。"
    );
    Ok(bytes)
}
pub(super) fn validate(e: &Value) -> Result<()> {
    ensure!(
        e["Images"].is_null() || e["Images"].is_array(),
        "图片数据格式无效。"
    );
    let mut total = 0;
    for pic in array(&e["Images"]) {
        let s = text(&pic["ImageBase64"]);
        total += s.len();
        ensure!(total <= COMBINED, TOO_LARGE);
        checked(s)?;
    }
    Ok(())
}
fn attach(entry: &mut Value, pic: Value) -> Result<()> {
    let items = &mut entry["Images"];
    if items.is_null() {
        *items = json!([])
    }
    let queue = items.as_array_mut().context("图片数据损坏。")?;
    let total = queue
        .iter()
        .map(|p| text(&p["ImageBase64"]).len())
        .sum::<usize>();
    ensure!(
        total + text(&pic["ImageBase64"]).len() <= COMBINED,
        TOO_LARGE
    );
    queue.push(pic);
    Ok(())
}
enum Job {
    Image(Vec<u8>),
    Paths(Vec<PathBuf>),
}
impl Job {
    fn from(item: &ClipboardItem, note: bool) -> Option<Self> {
        if !note
            && let Some(paths) = item.entries().iter().find_map(|e| match e {
                ClipboardEntry::ExternalPaths(p) if !p.paths().is_empty() => Some(p.paths()),
                _ => None,
            })
        {
            return Some(Job::Paths(paths.to_vec()));
        }
        item.entries().iter().find_map(|e| match e {
            ClipboardEntry::Image(pic) => Some(Job::Image(pic.bytes().to_vec())),
            _ => None,
        })
    }
    fn run(self) -> Result<(Value, Vec<String>)> {
        let mut entry =
            json!({"Id":uid(),"EntryKind":"attachment","Selected":true,"Question":"","Files":[]});
        let mut errors = Vec::new();
        match self {
            Self::Image(data) => {
                entry["Title"] = json!("粘贴的图片");
                attach(&mut entry, pasted(&data)?)?;
            }
            Self::Paths(paths) => {
                let mut files = Vec::new();
                for path in paths {
                    let kind = if path.is_dir() {
                        attachments::Kind::Directory
                    } else {
                        attachments::Kind::Upload
                    };
                    match attachments::prepare(&attachments::root(), &path, kind) {
                        Ok(file) => files.push(file),
                        Err(e) => errors.push(format!("无法添加 {}。{e:#}", path.display())),
                    }
                }
                ensure!(!files.is_empty(), "没有可添加的文件。{}", errors.join(" "));
                entry["Title"] = json!("附件");
                entry["Files"] = Value::Array(files)
            }
        }
        Ok((entry, errors))
    }
}
fn append(header: &mut Value, id: Option<&str>, mut item: Value) -> Result<()> {
    let slot = &mut header["Entries"];
    if slot.is_null() {
        *slot = json!([])
    }
    let list = slot.as_array_mut().context("附件列表损坏。")?;
    if let Some(id) = id {
        let note = list
            .iter_mut()
            .find(|e| e["Id"] == id && e[branch::LOCK] != true)
            .context("批注已发送或移除，未添加图片。")?;
        attach(note, item["Images"][0].take())?
    } else {
        list.push(item)
    }
    Ok(())
}
#[derive(Clone)]
enum Thumb {
    Loading,
    Failed,
    Ready(Arc<RenderImage>),
}
#[derive(Default)]
pub(super) struct Thumbnails(RefCell<VecDeque<(String, Thumb)>>);
impl Session {
    pub(crate) fn release_pictures(&mut self, w: &mut Window, cx: &mut App) {
        for (_, thumb) in self.pasted.0.get_mut().drain(..) {
            if let Thumb::Ready(img) = thumb {
                cx.drop_image(img, Some(w))
            }
        }
    }
}
fn thumbnail(raw: &str) -> Result<Arc<RenderImage>> {
    Ok(render_pixels(decode(&checked(raw)?)?.thumbnail(560, 280)))
}
fn render_pixels(pic: image::DynamicImage) -> Arc<RenderImage> {
    let mut pixels = pic.to_rgba8();
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2)
    }
    Arc::new(RenderImage::new([image::Frame::new(pixels)]))
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Place {
    Pdf,
    SentPdf(usize, usize),
    Popup,
    Attachment,
    Sent,
}
impl Workspace {
    pub(crate) fn paste_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let (i, note) = if let Some((i, id)) = self
            .ai
            .notes
            .paste_target(w, cx)
            .or_else(|| self.ai.tray_editor(w, cx))
        {
            (i, Some(id))
        } else if let Some(&i) = self
            .ai
            .chats
            .keys()
            .find(|&&i| self.ai.composer_focused(i, w, cx))
        {
            (i, None)
        } else {
            return false;
        };
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let Some(job) = Job::from(&item, note.is_some()) else {
            return false;
        };
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return false;
        };
        let owner = chat.composer.entity_id();
        chat.reading += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { job.run() }).await;
            let _ = this.update(cx, |ws, cx| {
                let Some(chat) = ws
                    .ai
                    .chats
                    .get_mut(&i)
                    .filter(|c| c.composer.entity_id() == owner)
                else {
                    return;
                };
                chat.reading -= 1;
                let outcome = result.and_then(|(entry, errors)| {
                    let b = ws.ai.book.as_mut().context("项目已关闭。")?;
                    append(b.edit_header(i), note.as_deref(), entry)?;
                    ws.update_files(i, cx);
                    Ok(errors.join(" "))
                });
                ws.message = outcome.unwrap_or_else(|e| format!("粘贴失败。{e:#}"));
                cx.notify()
            });
        })
        .detach();
        true
    }
    fn remove_picture(&mut self, i: usize, id: &str, index: usize, cx: &mut Context<Self>) {
        let Some(b) = self.ai.book.as_mut() else {
            return;
        };
        let Some(entries) = b.edit_header(i)["Entries"].as_array_mut() else {
            return;
        };
        let Some(idx) = entries
            .iter()
            .position(|e| e["Id"] == id && e[branch::LOCK] != true)
        else {
            return;
        };
        let e = &mut entries[idx];
        let Some(list) = e["Images"].as_array_mut().filter(|l| index < l.len()) else {
            return;
        };
        list.remove(index);
        if list.is_empty()
            && array(&e["Files"]).is_empty()
            && text(&e["Question"]).trim().is_empty()
            && e["AnswerAnchor"].is_null()
            && !document::is_note(e)
        {
            entries.remove(idx);
        }
        self.update_files(i, cx);
        cx.notify()
    }

    fn picture(&self, pic: &Value, cx: &Context<Self>) -> Thumb {
        let raw = text(&pic["ImageBase64"]);
        if raw.is_empty() || raw.len() > SINGLE.div_ceil(3) * 4 {
            return Thumb::Failed;
        }
        let id = pic["gpuiImageId"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| marks::revision(raw));
        let mut cache = self.ai.pasted.0.borrow_mut();
        if let Some(k) = cache.iter().position(|p| p.0 == id) {
            let found = cache.remove(k).unwrap();
            let value = found.1.clone();
            cache.push_front(found);
            return value;
        }
        let bytes = raw.to_owned();
        cache.push_front((id.clone(), Thumb::Loading));
        cx.spawn(async move |this, cx| {
            let pic = cx
                .background_spawn(async move { thumbnail(&bytes) })
                .await
                .map_or(Thumb::Failed, Thumb::Ready);
            let _ = this.update(cx, |ws, cx| {
                let mut cache = ws.ai.pasted.0.borrow_mut();
                if let Some(v) = cache.iter_mut().find(|v| v.0 == id) {
                    v.1 = pic
                }
                while cache.len() > 48 {
                    if let Some((_, Thumb::Ready(img))) = cache.pop_back() {
                        cx.drop_image(img, None)
                    }
                }
                cx.notify()
            });
        })
        .detach();
        Thumb::Loading
    }
    fn open_snapshot_picture(
        &mut self,
        i: usize,
        place: Place,
        key: &str,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(book) = self.ai.book.as_ref() else {
            return;
        };
        let entry = match place {
            Place::Pdf => array(&book.header(i)["Entries"])
                .iter()
                .find(|e| e["Id"] == key),
            Place::SentPdf(n, idx) => book
                .turns(i)
                .get(n)
                .and_then(|t| array(&t["SentAnnotations"]).get(idx))
                .filter(|e| text(&e["Id"]) == key),
            _ => return,
        };
        let Some(entry) = entry else {
            return;
        };
        let pic = &entry["PdfBlocks"][index];
        let title = format!("PDF 第 {} 页", pic["Page"]);
        let raw = text(&pic["ImageBase64"]).to_owned();
        let chat = book.id(i).to_owned();
        cx.spawn_in(w, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    checked(&raw).and_then(|v| decode(&v)).map(render_pixels)
                })
                .await;
            let _ = this.update_in(cx, |ws, w, cx| {
                if ws
                    .ai
                    .book
                    .as_ref()
                    .is_none_or(|b| b.rows().get(i).is_none_or(|r| r["Header"]["Id"] != chat))
                {
                    return;
                }
                match result {
                    Ok(pic) => {
                        image_preview::open(image_preview::Picture::raster(pic), title, w, cx)
                    }
                    Err(_) => {
                        ws.message = "截图无法读取".into();
                        cx.notify()
                    }
                }
            });
        })
        .detach()
    }
    pub(super) fn pasted_images(
        &self,
        i: usize,
        e: &Value,
        place: Place,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = text(&e["Id"]).to_owned();
        let is_pdf = matches!(place, Place::Pdf | Place::SentPdf(..));
        let height = match place {
            Place::SentPdf(..) => 190.,
            Place::Popup | Place::Pdf => 140.,
            Place::Attachment => 72.,
            Place::Sent => 112.,
        };
        let images = v_flex()
            .id(SharedString::from(format!("images-{id}")))
            .gap_1()
            .w_full()
            .children(
                array(&e[if is_pdf { "PdfBlocks" } else { "Images" }])
                    .iter()
                    .enumerate()
                    .map(|(n, pic)| {
                        let key = id.clone();
                        let body = self.picture(pic, cx);
                        let preview = key.clone();
                        let row = h_flex()
                            .gap_1()
                            .w_full()
                            .h(px(height))
                            // Keep the remove button clear of the scrollbar hit area.
                            .when(place == Place::Popup, |row| row.pr(px(14.)))
                            .items_start()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(height))
                                    .overflow_hidden()
                                    .child(match body {
                                        Thumb::Ready(im) if is_pdf => {
                                            // The keyboard target and mouse hit area follow the
                                            // paper, including when it is narrower than the row.
                                            let size = im.size(0);
                                            let ratio = size.width.0 as f32 / size.height.0 as f32;
                                            let keyboard = preview.clone();
                                            div()
                                                .id(("snapshot-image", n))
                                                .relative()
                                                .w_full()
                                                .max_w(px(height * ratio))
                                                .aspect_ratio(ratio)
                                                .border_1()
                                                .border_color(self.p.line)
                                                .cursor_pointer()
                                                .tab_index(0)
                                                .focus(|d| d.border_color(self.p.accent))
                                                .on_key_down(cx.listener(
                                                    move |ws, event: &KeyDownEvent, w, cx| {
                                                        if matches!(
                                                            event.keystroke.key.as_str(),
                                                            "enter" | "space"
                                                        ) {
                                                            if !event.is_held {
                                                                ws.open_snapshot_picture(
                                                                    i, place, &keyboard, n, w, cx,
                                                                );
                                                            }
                                                            w.prevent_default();
                                                            cx.stop_propagation()
                                                        }
                                                    },
                                                ))
                                                .on_click(cx.listener(
                                                    move |ws, event: &ClickEvent, w, cx| {
                                                        if matches!(event, ClickEvent::Keyboard(_))
                                                        {
                                                            return;
                                                        }
                                                        ws.open_snapshot_picture(
                                                            i, place, &preview, n, w, cx,
                                                        );
                                                        cx.stop_propagation()
                                                    },
                                                ))
                                                .child(
                                                    img(im)
                                                        .absolute()
                                                        .inset_0()
                                                        .size_full()
                                                        .object_fit(ObjectFit::Contain),
                                                )
                                                .into_any_element()
                                        }
                                        Thumb::Ready(im) => img(im)
                                            .w(px(if place == Place::Popup {
                                                304.
                                            } else {
                                                height * 2.25
                                            }))
                                            .max_w_full()
                                            .h(px(height))
                                            .object_fit(ObjectFit::Contain)
                                            .into_any_element(),
                                        Thumb::Loading | Thumb::Failed => div()
                                            .text_color(self.p.muted)
                                            .child(match body {
                                                Thumb::Failed if is_pdf => "截图无法读取",
                                                Thumb::Failed => "图片无法读取",
                                                _ => "图片",
                                            })
                                            .into_any_element(),
                                    }),
                            )
                            .when(!is_pdf && place != Place::Sent, |d| {
                                d.child(
                                    Button::new(("remove-image", n))
                                        .small()
                                        .ghost()
                                        .label("×")
                                        .tooltip("移除此图片")
                                        .on_click(cx.listener(move |ws, _, _, cx| {
                                            ws.remove_picture(i, &key, n, cx)
                                        })),
                                )
                            });
                        v_flex()
                            .w_full()
                            .when(is_pdf, |d| {
                                d.child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(self.p.muted)
                                        .child(format!("PDF 第 {} 页 · 圈选区域快照", pic["Page"])),
                                )
                            })
                            .child(row)
                    }),
            );
        if place == Place::Popup {
            images
                .max_h(px(185.))
                .overflow_y_scrollbar()
                .into_any_element()
        } else {
            images.into_any_element()
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn image_order_in_annotations_and_rejected_payloads() {
        let pic = pasted(include_bytes!("../../assets/TeXeed.png")).unwrap();
        let mut entry = json!({"Id":"n","AnswerAnchor":{"TurnId":"t","Quote":"文字"}});
        attach(&mut entry, pic.clone()).unwrap();
        let mut header = json!({"Entries":[entry]});
        let mut second = json!({"Images":[pic]});
        second["Images"][0]["gpuiImageId"] = json!("second");
        append(&mut header, Some("n"), second).unwrap();
        let entries = array(&header["Entries"]);
        assert_eq!(entries[0]["Images"][1]["gpuiImageId"], "second");
        attachments::validate_entry(&entries[0]).unwrap();
        let message = document::pdf::message("测试".into(), entries);
        assert_eq!(array(&message["content"]).len(), 3);
        assert!(checked("eHh4").is_err());
        assert!(Job::from(&ClipboardItem::new_string("正文".into()), false).is_none())
    }
}
