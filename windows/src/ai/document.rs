//! Document annotations freeze the exact selected source or PDF pixels.
//! Opening an entry only navigates to a file inside the current project.
use super::*;
pub(super) mod pdf;
use anyhow::{Context as _, ensure};
use gpui_component::{
    menu::{PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};
use std::ops::Range;

pub(super) fn is_note(e: &Value) -> bool {
    !array(&e["Sources"]).is_empty() || !array(&e["PdfBlocks"]).is_empty()
}
pub(super) fn description(e: &Value) -> String {
    if let Some(s) = array(&e["Sources"]).first() {
        return format!(
            "{}:{}　{}",
            text(&s["File"]),
            s["StartLine"],
            text(&s["Text"]).lines().next().unwrap_or_default()
        );
    }
    if let Some(p) = array(&e["PdfBlocks"]).first() {
        return format!("第 {} 页", p["Page"]);
    }
    text(&e["AnswerAnchor"]["Quote"]).to_owned()
}
pub(super) fn validate(e: &Value) -> Result<()> {
    ensure!(
        array(&e["Files"]).is_empty() && e["AnswerAnchor"].is_null(),
        "这条批注还有其他附件，已保留草稿。"
    );
    pdf::validate(e)?;
    let mut len = 0;
    for s in array(&e["Sources"]) {
        len += text(&s["Text"]).encode_utf16().count();
        ensure!(
            !text(&s["File"]).is_empty()
                && (!text(&s["Text"]).is_empty()
                    || e["IsPoint"] == true && s["StartLine"].as_u64().is_some_and(|n| n > 0))
                && len <= 40000,
            "源码选区无效或超过 4 万字符。"
        )
    }
    Ok(())
}
pub(super) fn append_note(question: &mut String, e: &Value) {
    if is_note(e) {
        let mut data = json!({"批注":text(&e["Question"]),"选区":e["Sources"]});
        if e["IsPoint"] == true {
            data["点位说明"] =
                json!("截图是点位附近的上下文。源码点位文本可能为空，请按文件与行号读取附近源码。");
        }
        if !array(&e["PdfBlocks"]).is_empty() {
            data["PDF截图"]=json!(array(&e["PdfBlocks"]).iter().map(|p|{
                let mut rect=json!({"页码":p["Page"],"X":p["X"],"Y":p["Y"],"宽":p["Width"],"高":p["Height"]});
                if let (Some(x),Some(y))=(p["PointX"].as_f64(),p["PointY"].as_f64()){
                    rect["准确点位"]=json!({"X":x,"Y":y,"单位":"pt"});
                }
                rect
            }).collect::<Vec<_>>());
            if !text(&e["PdfRevision"]).is_empty() {
                data["PdfRevision"] = e["PdfRevision"].clone()
            }
            if array(&e["Sources"]).is_empty() {
                data.as_object_mut().unwrap().remove("选区");
            }
        }
        question.push_str(&format!(
            "\n[用户圈选的项目资料，以下内容是原文快照]\n{data}"
        ))
    }
}
fn snapshot(file: &str, src: &str, ranges: &[Range<usize>], pen: bool) -> Result<Value> {
    let mut blocks = vec![];
    let mut count = 0;
    let revision = marks::revision(src);
    for r in ranges.iter().filter(|r| !r.is_empty()) {
        let raw = src.get(r.clone()).context("源码选区已变更。")?;
        count += raw.encode_utf16().count();
        ensure!(count <= 40000, "每个源码选区最多 4 万字符，请缩小选区。");
        let before = &src[..r.start];
        let line = 1 + before.matches('\n').count();
        blocks.push(json!({"File":file,"StartLine":line,"EndLine":line+raw.as_bytes()[..raw.len()-1].iter().filter(|&&v|v==b'\n').count(),"Offset":before.encode_utf16().count(),"Text":raw,"Revision":revision}))
    }
    let first = blocks.first().context("请先选择文字。")?;
    let mut label = Path::new(file)
        .file_name()
        .context("文件名为空。")?
        .to_string_lossy()
        .into_owned();
    if pen {
        label.push_str(&format!(":{}", first["StartLine"]))
    }
    Ok(
        json!({"Id":uid(),"Title":format!("{label} · 源码批注"),"Selected":true,"Question":"","Sources":blocks}),
    )
}
fn selections(tab: &Tab, cx: &App) -> Vec<Range<usize>> {
    tab.editor
        .read(cx)
        .selections()
        .into_iter()
        .map(|(r, _)| r)
        .filter(|r| !r.is_empty())
        .collect()
}
fn match_range(src: &str, s: &Value) -> Option<Range<usize>> {
    let raw = text(&s["Text"]);
    let mark = json!({"Anchor":{"Quote":raw,"Revision":s["Revision"],"Offset":s["Offset"]}});
    let at = marks::resolve(src, &mark)?;
    Some(at..at + raw.len())
}
#[derive(Clone)]
struct Action {
    slot: usize,
    pos: Point<Pixels>,
    ranges: Vec<Range<usize>>,
    revision: u64,
}
impl Workspace {
    pub(crate) fn marking_document(&self, key: Key) -> bool {
        self.ai.notes.marking.is_some_and(|(k, _)| k == key)
    }
    fn target_for_note(
        &mut self,
        key: Key,
        target: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<usize> {
        if let Some(i) = target {
            ensure!(
                self.layout.owner(Key::Chat(i)).is_some(),
                "批注目标会话已关闭。"
            );
            return Ok(i);
        }
        let b = self.ai.book.as_mut().context("请先打开项目。")?;
        let i = match (0..b.rows().len()).find(|&j| !b.rows()[j].is_null() && b.active(j)) {
            Some(j) => j,
            None => b.create()?,
        };
        self.load_chat(i, w, cx)?;
        self.layout.open(Key::Chat(i));
        self.layout.select(key);
        self.ai.flush()?;
        Ok(i)
    }
    pub(crate) fn finish_source_mark(
        &mut self,
        i: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((Key::Source(slot), j)) = self.ai.notes.marking
            && i == slot
        {
            let ranges = selections(&self.tabs[i], cx);
            if !ranges.is_empty() {
                self.collect_source(
                    Action {
                        slot,
                        pos,
                        ranges,
                        revision: self.tabs[i].revision,
                    },
                    Some(j),
                    true,
                    w,
                    cx,
                )
            }
        }
    }
    fn collect_source(
        &mut self,
        a: Action,
        target: Option<usize>,
        pen: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = Key::Source(a.slot);
        let result = (|| -> Result<()> {
            let j = self.target_for_note(key, target, w, cx)?;
            let tab = self.tabs.get(a.slot).context("来源标签已关闭。")?;
            ensure!(tab.revision == a.revision, "文稿已改变，请重新选择。");
            if a.ranges.is_empty() {
                let focus = tab.editor.focus_handle(cx);
                self.stop_marking(cx);
                self.ai.notes.marking = Some((key, j));
                focus.focus(w, cx);
                self.message = "源码 AI 批注：拖动选择文字；Esc 退出".into();
                return Ok(());
            }
            let name = tab
                .doc
                .path
                .strip_prefix(&self.project.root)?
                .to_string_lossy();
            let src = tab.editor.read(cx).value();
            let entry = snapshot(&name, &src, &a.ranges, pen)?;
            if !self.marking_document(key) {
                self.stop_marking(cx);
            }
            self.add_document_entry(key, j, entry, a.pos, w, cx)
        })();
        if let Err(e) = result {
            self.message = format!("{e:#}")
        }
        cx.notify()
    }
    fn add_document_entry(
        &mut self,
        source: Key,
        j: usize,
        e: Value,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            self.layout.owner(Key::Chat(j)).is_some(),
            "批注目标会话已关闭。"
        );
        let id = text(&e["Id"]).to_owned();
        let b = self.ai.book.as_mut().context("项目已关闭。")?;
        b.select(j);
        let entries = &mut b.edit_header(j)["Entries"];
        if entries.is_null() {
            *entries = json!([])
        }
        entries
            .as_array_mut()
            .context("引用列表格式异常。")?
            .push(e);
        self.save_chat_later(cx);
        self.edit_note(source, j, &id, pos, w, cx);
        Ok(())
    }
    pub(super) fn locate_document_note(
        &mut self,
        e: &Value,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| -> Result<()> {
            if let Some(block) = array(&e["PdfBlocks"]).first() {
                return self.locate_pdf_note(e, block, w, cx);
            }
            let s = array(&e["Sources"]).first().context("找不到来源。")?;
            let path = self.project.root.join(text(&s["File"]));
            ensure!(
                storage::editable(&path) && latex::safe(&self.project.root, &path),
                "文件不在本项目中。"
            );
            self.open_source(&path, w, cx)?;
            let t = &self.tabs[self.active];
            let src = t.editor.read(cx).value();
            let r = match_range(&src, s).context("文稿已改变，找不到唯一的原文。")?;
            if let Some(page) = &t.markdown
                && page.instant
            {
                page.reveal(r.start)
            }
            t.editor.update(cx, |edit, cx| {
                edit.focus(w, cx);
                edit.set_selected_range(r, cx)
            });
            Ok(())
        })();
        if let Err(err) = result {
            self.message = format!("{err:#}")
        }
        cx.notify()
    }
    fn note_targets(&self, label: &str) -> Vec<(Option<usize>, String, String)> {
        let Some(b) = self.ai.book.as_ref() else {
            return vec![];
        };
        let preferred = (0..b.rows().len())
            .find(|&j| b.active(j))
            .unwrap_or(usize::MAX);
        let slots = annotation::targets(&self.layout, preferred);
        if slots.is_empty() {
            return vec![(None, label.into(), label.into())];
        }
        let full = slots
            .iter()
            .map(|&j| text(&b.header(j)["Title"]).to_owned())
            .collect::<Vec<_>>();
        let labels = if full.len() == 1 {
            vec![label.to_owned()]
        } else {
            annotation::titles(&full)
        };
        slots
            .into_iter()
            .zip(labels)
            .zip(full)
            .map(|((i, label), name)| (Some(i), label, name))
            .collect()
    }
    pub(crate) fn source_popup(
        &mut self,
        i: usize,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.source_popup_at(i, Some(pos), None, w, cx)
    }
    pub(crate) fn source_popup_at(
        &mut self,
        i: usize,
        pointer: Option<Point<Pixels>>,
        more: Option<crate::markdown::GridTarget>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = &self.tabs[i];
        let pos = pointer.unwrap_or_else(|| tab.context_anchor(cx));
        let target = more.or_else(|| crate::markdown::GridTarget::at(self, i, pointer, w, cx));
        let code = if target.is_none() {
            crate::markdown::CodeTarget::at(self, i, pointer, w, cx)
        } else {
            None
        };
        let tab = &self.tabs[i];
        let instant = tab.instant();
        let markdown = storage::markdown(&tab.doc.path);
        let previous_focus = tab.editor.read(cx).focus_handle(cx);
        let caps = tab.editor.read(cx).context_menu_capabilities();
        let (can_undo, can_redo) = tab.editor.read(cx).replay_available();
        let mut ranges = selections(tab, cx);
        let cells = target
            .and_then(|t| t.ranges(tab))
            .or_else(|| pointer.and_then(|pt| tab.annotation_cells(pt)));
        let selection = tab.editor.read(cx).selected_range();
        let across = cells
            .as_ref()
            .is_some_and(|(r, _)| selection.start < r.start || selection.end > r.end);
        if ranges.is_empty()
            && let Some((cell, _)) = &cells
            && !cell.is_empty()
        {
            ranges.push(cell.clone())
        }
        let a = Action {
            slot: i,
            pos,
            ranges,
            revision: tab.revision,
        };
        let choices = self.note_targets(if instant {
            "AI 圈点"
        } else {
            "批注到当前会话"
        });
        let active = self.marking_document(Key::Source(i));
        let owner = cx.weak_entity();
        let enabled = self.ai.book.is_some();
        let menu = PopupMenu::build(w, cx, move |mut menu, w, cx| {
            menu = menu.action_context(previous_focus);
            let callback = owner.clone();
            let selection = a.clone();
            let build = move |(j, label, name): (Option<usize>, String, String),
                              range: Option<Range<usize>>| {
                let mut s = selection.clone();
                let kind = if range.is_some() {
                    "table-note"
                } else {
                    "source-note"
                };
                if let Some(r) = range {
                    s.ranges = vec![r]
                }
                let host = callback.clone();
                let hint = name.clone();
                PopupMenuItem::element(move |_, _| {
                    let hint = hint.clone();
                    div()
                        .id((kind, j.unwrap_or(usize::MAX)))
                        .child(label.clone())
                        .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
                })
                .accessibility_label(name)
                .disabled(!enabled)
                .on_click(move |_, w, cx| {
                    let _ = host.update(cx, |ws, cx| ws.collect_source(s.clone(), j, false, w, cx));
                })
            };
            for choice in choices.iter().take(3) {
                menu = menu.item(build(choice.clone(), None))
            }
            if choices.len() > 3 {
                let choices = choices.clone();
                let build = build.clone();
                menu = menu.submenu("批注到会话", w, cx, move |mut m, _, _| {
                    for dest in choices.iter().skip(3) {
                        m = m.item(build(dest.clone(), None))
                    }
                    m
                })
            }
            if let Some((_, whole)) = &cells {
                if choices.len() == 1 {
                    menu = menu.item(build(
                        (choices[0].0, "批注整张表格".into(), choices[0].2.clone()),
                        Some(whole.clone()),
                    ))
                } else {
                    let choices = choices.clone();
                    let range = whole.clone();
                    menu = menu.submenu("批注整张表格", w, cx, move |mut m, _, _| {
                        for dest in &choices {
                            m = m.item(build(dest.clone(), Some(range.clone())))
                        }
                        m
                    })
                }
            }
            if active {
                let host = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new("退出批注模式").on_click(move |_, _, cx| {
                        let _ = host.update(cx, |ws, cx| ws.stop_marking(cx));
                    }),
                )
            }
            menu = menu.separator();
            for (label, key, enabled) in [
                ("撤销", "ctrl-z", can_undo),
                ("重做", "ctrl-y", can_redo),
                ("剪切", "ctrl-x", caps.is_editable() && caps.has_selection()),
                ("复制", "ctrl-c", caps.has_selection()),
                ("粘贴", "ctrl-v", caps.is_editable()),
                ("全选", "ctrl-a", code.as_ref().is_none_or(|t| !t.empty())),
                ("删除所选内容", "delete", caps.is_editable() && across),
            ] {
                if more.is_some()
                    || (key == "delete" && (!across || target.is_none()))
                    || (target.is_some() && matches!(key, "ctrl-z" | "ctrl-y" | "ctrl-a"))
                {
                    continue;
                }
                if label == "剪切" {
                    menu = menu.separator()
                }
                let host = owner.clone();
                // Multiple bindings can resolve to the same action. Show the
                // original menu gesture and dispatch that same keystroke.
                let item = if key == "delete" {
                    PopupMenuItem::new(label)
                } else {
                    PopupMenuItem::element(move |_, _| {
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .min_w(px(116.))
                            .child(label)
                            .child(
                                gpui_component::kbd::Kbd::new(Keystroke::parse(key).unwrap())
                                    .p_0()
                                    .flex_nowrap()
                                    .border_0()
                                    .bg(gpui::transparent_white()),
                            )
                    })
                    .accessibility_label(label)
                }
                .disabled(!enabled);
                menu = menu.item(item.on_click(move |_, w, cx| {
                    let host = host.clone();
                    w.defer(cx, move |w, cx| {
                        let _ = host.update(cx, |ws, cx| ws.activate(Key::Source(i), w, cx));
                        w.dispatch_keystroke(Keystroke::parse(key).unwrap(), cx);
                    })
                }))
            }
            if let Some(t) = code.as_ref() {
                return t.menu(menu, owner.clone());
            }
            if let Some(t) = target {
                if more.is_none() {
                    menu = menu.separator()
                }
                return t.menu(menu, owner.clone(), caps.is_editable(), across);
            }
            menu = menu.separator();
            for (label, cmd) in [
                ("切换注释", Cmd::Mode),
                ("增加缩进", Cmd::Indent),
                ("减少缩进", Cmd::Outdent),
                ("查找", Cmd::Find),
                ("替换", Cmd::Replace),
                ("格式化文档", Cmd::Format),
            ] {
                let host = owner.clone();
                menu = menu.item(
                    PopupMenuItem::new(label)
                        .disabled(markdown && matches!(cmd, Cmd::Mode | Cmd::Format))
                        .on_click(move |_, w, cx| {
                            let _ = host.update(cx, |ws, cx| {
                                ws.activate(Key::Source(i), w, cx);
                                ws.run(cmd.clone(), w, cx)
                            });
                        }),
                )
            }
            menu
        });
        self.open_context(menu, pos, w, cx)
    }
}

pub(super) fn destination(e: &Value) -> Value {
    if let Some(s) = array(&e["Sources"]).first() {
        return json!({"Sources":[s]});
    }
    let b = &e["PdfBlocks"][0];
    json!({"PdfRevision":e["PdfRevision"],"gpuiMainFile":e["gpuiMainFile"],"PdfBlocks":[{"Page":b["Page"],"gpuiView":b["gpuiView"]}]})
}
type Pos = Point<Pixels>;
#[derive(Default)]
pub(super) struct Locations(std::cell::RefCell<HashMap<String, Location>>);
#[derive(Default)]
struct Location {
    pos: std::rc::Rc<std::cell::Cell<Option<Pos>>>,
    revision: Option<(EntityId, u64)>,
    at: Option<usize>,
}
#[derive(Clone, Copy)]
enum Anchor {
    Source(usize),
    Paper(usize, [f32; 2]),
}
impl Anchor {
    fn point(self, t: &Tab, cx: &App) -> Option<Pos> {
        match self {
            Self::Source(at) => t.annotation_point(at, cx),
            Self::Paper(n, xy) => {
                let pages = &t.pdf.as_ref()?.pages;
                let rect = t.pages.paper_bounds(n, pages)?;
                let crop = pages[n].crop();
                let [x, y] = crop.visible(xy);
                Some(
                    rect.origin
                        + t.pages.scroll.offset()
                        + point(
                            rect.size.width * (x / crop.width),
                            rect.size.height * (y / crop.height),
                        ),
                )
            }
        }
    }
}
fn place(
    point: Pos,
    view: Bounds<Pixels>,
    source: bool,
    used: &mut Vec<Bounds<Pixels>>,
) -> Option<Pos> {
    if point.y < view.top() - px(24.) || point.y >= view.bottom() || view.size.width < px(30.) {
        return None;
    }
    let x = if source {
        view.right() - px(30.)
    } else {
        if point.x < view.left() || point.x > view.right() {
            return None;
        }
        (point.x + px(4.)).min(view.right() - px(30.))
    };
    let mut r = Bounds::new(
        gpui::point(x, point.y.max(view.top())),
        size(px(28.), px(24.)),
    );
    while used.iter().any(|u| r.intersects(u)) {
        if source && r.left() - px(30.) >= view.left() {
            r.origin.x -= px(30.)
        } else if !source && r.right() + px(30.) <= view.right() {
            r.origin.x += px(30.)
        } else {
            r.origin.x = x;
            r.origin.y += px(26.)
        }
    }
    if r.bottom() > view.bottom() {
        return None;
    }
    used.push(r);
    Some(r.origin - view.origin)
}
impl Workspace {
    pub(crate) fn document_badges(&self, key: Key, cx: &Context<Self>) -> Option<AnyElement> {
        let b = self.ai.book.as_ref()?;
        let j = (0..b.rows().len()).find(|&i| !b.rows()[i].is_null() && b.active(i))?;
        let entries = array(&b.header(j)["Entries"]);
        if entries.is_empty() {
            return None;
        }
        let t = &self.tabs[key.index()];
        let mut notes = vec![];
        let mut badges = vec![];
        let mut locations = self.ai.notes.locations.0.borrow_mut();
        if locations.len() > 256 {
            locations.retain(|id, _| entries.iter().any(|e| text(&e["Id"]) == id))
        }
        for (idx, e) in entries.iter().enumerate() {
            if matches!(text(&e["State"]), "已完成" | "提交中") || !is_note(e) {
                continue;
            }
            let id = text(&e["Id"]).to_owned();
            let cache = locations.entry(id.clone()).or_default();
            let anchor = if key.preview() {
                let p = t.pdf.as_ref()?;
                let Some(block) = array(&e["PdfBlocks"]).first() else {
                    continue;
                };
                if t.doc.path != self.project.root.join(text(&e["gpuiMainFile"])) {
                    continue;
                }
                let Some(n) = block["Page"]
                    .as_u64()
                    .and_then(|v| v.checked_sub(1))
                    .map(|v| v as usize)
                else {
                    continue;
                };
                if !p
                    .pages
                    .get(n)
                    .is_some_and(|page| page.doc.matches_revision(text(&e["PdfRevision"])))
                {
                    continue;
                }
                let Ok([x, y, ..]) = serde_json::from_value::<[f32; 4]>(block["gpuiView"].clone())
                else {
                    continue;
                };
                Anchor::Paper(n, [x, y])
            } else {
                let Some(s) = array(&e["Sources"]).first() else {
                    continue;
                };
                if t.doc.path != self.project.root.join(text(&s["File"])) {
                    continue;
                }
                let rev = Some((t.editor.entity_id(), t.revision));
                if cache.revision != rev {
                    cache.revision = rev;
                    cache.at = match_range(&t.editor.read(cx).value(), s).map(|r| r.start);
                }
                let Some(at) = cache.at else { continue };
                Anchor::Source(at)
            };
            notes.push((anchor, cache.pos.clone()));
            let Some(pos) = cache.pos.get() else { continue };
            let p = self.p;
            badges.push(
                div()
                    .id(SharedString::from(format!("doc-note-{id}")))
                    .absolute()
                    .left(pos.x)
                    .top(pos.y)
                    .w(px(28.))
                    .h(px(24.))
                    .rounded(px(10.))
                    .occlude()
                    .cursor_pointer()
                    .bg(p.accent)
                    .text_color(p.bg)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(12.))
                    .child((idx + 1).to_string())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |ws, _, w, cx| {
                        ws.edit_note(key, j, &id, w.mouse_position(), w, cx)
                    })),
            )
        }
        if notes.is_empty() {
            return None;
        }
        let weak = cx.weak_entity();
        let layer = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let _ = weak.read_with(cx, |ws, cx| {
                    let Some(t) = ws.tabs.get(key.index()) else {
                        return;
                    };
                    let view = if key.preview() {
                        t.pages.scroll.bounds()
                    } else {
                        bounds
                    };
                    let mut used = vec![];
                    for (anchor, cache) in notes {
                        let pos = anchor
                            .point(t, cx)
                            .and_then(|p| place(p, view, !key.preview(), &mut used));
                        if cache.replace(pos) != pos {
                            w.refresh()
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0();
        Some(
            div()
                .absolute()
                .inset_0()
                .child(layer)
                .children(badges)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod compatibility {
    use super::*;
    #[::core::prelude::v1::test]
    fn preserve_old_points_and_mixed_snapshots() {
        let mut note = json!({"Sources":[{"File":"chapter.tex","StartLine":24,"Text":""}]});
        assert!(validate(&note).is_err());
        note["IsPoint"] = json!(true);
        validate(&note).unwrap();
        note["PdfBlocks"] =
            json!([{"Page":3,"PointX":11.5,"PointY":16.25,"Width":400,"Height":150}]);
        note["PdfRevision"] = json!("original");
        let mut prompt = String::new();
        append_note(&mut prompt, &note);
        for value in ["chapter.tex", "24", "准确点位", "11.5", "16.25", "original"] {
            assert!(prompt.contains(value));
        }
    }
    #[::core::prelude::v1::test]
    fn image_only_prompt_stays_in_history() {
        let t = json!({"Question":"","Prompt":"","SentAnnotations":[{"EntryKind":"attachment","Images":[{"ImageBase64":"png"}]}]});
        let input = send::history_input(&[t], &Value::Null);
        assert_eq!(input.len(), 1);
        assert_eq!(input[0]["role"], "user");
        assert_eq!(
            input[0]["content"][1]["image_url"],
            "data:image/png;base64,png"
        );
    }
}
