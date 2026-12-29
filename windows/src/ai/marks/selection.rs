//! Keep GPUI's Markdown selection and hit testing. Map its parser offsets
//! through the private math tokens to the original segment before saving.
use super::*;
use gpui_base::text::CaretAffinity;
use gpui_component::text::{MarkdownExtensions, TextView, TextViewState};
use sha2::{Digest, Sha256};
use std::rc::Rc;
type Spans = Vec<(Range<usize>, Range<usize>)>;
use crate::math::Projection;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::ai) struct Region {
    pub i: usize,
    pub n: usize,
    pub s: Option<usize>,
}
impl Region {
    pub(in crate::ai) fn answer(i: usize, n: usize, s: usize) -> Self {
        Self { i, n, s: Some(s) }
    }
    pub(in crate::ai) fn source(self, ws: &Workspace) -> Option<&str> {
        let chat = ws.ai.chats.get(&self.i)?;
        Some(match self.s {
            None => text(&ws.ai.book.as_ref()?.turns(self.i).get(self.n)?["Question"]),
            Some(s) => &chat.rows.get(self.n)?.form.segments.get(s)?.text,
        })
    }
    fn capture(self, ws: &Workspace, r: Range<usize>, quote: String) -> Option<Capture> {
        let b = ws.ai.book.as_ref()?;
        let turn = b.turns(self.i).get(self.n)?;
        let chat = ws.ai.chats.get(&self.i)?;
        let source = self.source(ws)?;
        let raw = source.get(r.clone())?;
        let quote = if quote.is_empty() {
            image_preview::label(raw).unwrap_or_else(|| raw.to_owned())
        } else {
            quote
        };
        if quote.trim().is_empty() || quote.encode_utf16().count() > 40000 || raw.is_empty() {
            return None;
        }
        let segment = self.s.map(|s| &chat.rows[self.n].form.segments[s]);
        let id = segment.map_or("@question:0", |s| s.id.as_str());
        let offset = source[..r.start].encode_utf16().count();
        let mut before = source[..r.start].chars().rev().take(64).collect::<Vec<_>>();
        before.reverse();
        let after = source[r.end..].chars().take(64).collect::<String>();
        let folds = segment
            .iter()
            .flat_map(|s| {
                s.headings
                    .iter()
                    .filter(|h| h.start <= r.start && r.start < h.end)
                    .map(|h| &h.key)
            })
            .collect::<Vec<_>>();
        let mark = json!({
            "Id":uid(),"Anchor":{"TurnId":turn["Id"],"SegmentId":id,"Offset":offset,"TextOffset":offset,
                "Length":raw.encode_utf16().count(),"Quote":quote,"Revision":revision(source),"gpuiSource":raw},
            "ContextBefore":before.into_iter().collect::<String>(),"ContextAfter":after,"FoldKeys":folds
        });
        Some(Capture {
            region: self,
            conversation: b.id(self.i).to_owned(),
            mark,
        })
    }
}
pub(in crate::ai) fn revision(s: &str) -> String {
    {
        use std::fmt::Write;
        let mut result = String::with_capacity(64);
        for byte in Sha256::digest(s.as_bytes()) {
            write!(result, "{byte:02X}").unwrap()
        }
        result
    }
}
#[derive(Clone)]
pub(in crate::ai) struct Capture {
    pub region: Region,
    pub conversation: String,
    pub mark: Value,
}
#[derive(Default)]
pub(super) struct Mapping {
    first: usize,
    trim: usize,
    spans: Spans,
}
impl Mapping {
    pub(super) fn original(&self, at: usize, end: bool) -> usize {
        let offset = at + self.trim;
        let mut dest = self.first;
        let mut src = 0;
        for (token, original) in &self.spans {
            if offset <= token.start {
                break;
            }
            if offset < token.end {
                return if end { original.end } else { original.start };
            }
            src = token.end;
            dest = original.end;
        }
        dest + offset - src
    }
    pub(super) fn display(&self, at: usize) -> usize {
        let (mut src, mut dest) = (self.first, 0);
        for (token, original) in &self.spans {
            if at < original.start {
                break;
            }
            if at < original.end {
                return token.start.saturating_sub(self.trim);
            }
            src = original.end;
            dest = token.end;
        }
        (dest + at.saturating_sub(src)).saturating_sub(self.trim)
    }
}
#[derive(IntoElement)]
pub(in crate::ai) struct Rich {
    owner: WeakEntity<Workspace>,
    region: Region,
    kind: &'static str,
    range: Range<usize>,
    source: String,
    map: Mapping,
    extensions: Option<MarkdownExtensions>,
    selectable: bool,
}
impl Rich {
    pub(in crate::ai) fn question(
        owner: WeakEntity<Workspace>,
        i: usize,
        n: usize,
        text: &str,
    ) -> Self {
        Self::new(
            owner,
            Region { i, n, s: None },
            "question",
            text,
            0..text.len(),
            None,
        )
    }
    pub(in crate::ai) fn new(
        owner: WeakEntity<Workspace>,
        region: Region,
        kind: &'static str,
        text: &str,
        range: Range<usize>,
        projected: Option<Projection>,
    ) -> Self {
        let (source, spans, extensions) = match projected {
            Some((s, m, e)) => (s, m, Some(e)),
            None => (text[range.clone()].to_owned(), vec![], None),
        };
        let trim = source.len() - source.trim_start().len();
        let map = Mapping {
            first: range.start,
            trim,
            spans,
        };
        Self {
            owner,
            region,
            kind,
            range,
            source,
            map,
            extensions,
            selectable: true,
        }
    }
    pub(in crate::ai) fn selectable(mut self, yes: bool) -> Self {
        self.selectable = yes;
        self
    }
}
impl Rich {
    pub(in crate::ai) fn add_links(&mut self, links: std::sync::Arc<branch_links::Links>) {
        let plugin = branch_links::Plugin {
            owner: self.owner.clone(),
            links: links.clone(),
        };
        let mut added = false;
        for (ix, end) in links.insertions(self.region, &self.range) {
            let pos = self.map.display(end) + self.map.trim;
            if !self.source.is_char_boundary(pos) {
                continue;
            }
            let bytes = self.source.as_bytes();
            let token = plugin.token(
                ix,
                pos.checked_sub(1).and_then(|p| bytes.get(p).copied()),
                bytes.get(pos).copied(),
            );
            self.source.insert_str(pos, &token);
            let index = self.map.spans.partition_point(|(r, _)| r.end <= pos);
            for (r, _) in &mut self.map.spans[index..] {
                r.start += token.len();
                r.end += token.len()
            }
            self.map
                .spans
                .insert(index, (pos..pos + token.len(), end..end));
            added = true
        }
        if added {
            self.extensions = Some(self.extensions.take().unwrap_or_default().plugin(plugin));
        }
    }
}
impl RenderOnce for Rich {
    fn render(mut self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        if !matches!(self.kind, "draft" | "partial")
            && self.region.s.is_some()
            && let Ok(Some(links)) = self.owner.read_with(cx, |ws, _| {
                ws.ai
                    .chats
                    .get(&self.region.i)
                    .and_then(|c| c.links.clone())
            })
        {
            self.add_links(links);
        }
        let source = self.source.trim();
        let state = w.use_keyed_state((self.kind, self.range.start), cx, |_, cx| {
            TextViewState::markdown(source, cx).hit_testable(true)
        });
        state.update(cx, |s, cx| s.set_text(source, cx));
        let mut view = TextView::new(&state)
            .style(typography::markdown())
            .selectable(self.selectable);
        let pictures = source.contains("![") || source.contains('<');
        if pictures {
            let root = self
                .owner
                .read_with(cx, |ws, _| ws.project.root.clone())
                .unwrap_or_default();
            view = view.image_source(image_preview::resolver(root));
        }
        if let Some(ext) = self.extensions {
            view = view.markdown_extensions(ext)
        }
        if self.kind == "draft"
            && let Some(row) = self.region.s
        {
            let region = self.region;
            let map = self.map;
            let host = self.owner;
            return div()
                .id(("edit-block", row))
                .cursor_text()
                .w_full()
                .min_h(px(28.))
                .child(view)
                .on_click(move |e, w, cx| {
                    let at = state
                        .read(cx)
                        .source_offset_for_point(e.position())
                        .map_or(self.range.end, |h| map.original(h.offset(), false));
                    let _ = host.update(cx, |ws, cx| {
                        ws.focus_revision((region.i, region.n), row, at, w, cx)
                    });
                    cx.stop_propagation()
                })
                .into_any_element();
        }
        if !self.selectable || self.kind == "partial" {
            return view.into_any_element();
        }
        let region = self.region;
        let map = Rc::new(self.map);
        let positions = self
            .owner
            .read_with(cx, |ws, _| ws.mark_positions(region, &self.range))
            .unwrap_or_default();
        let owner = self.owner.clone();
        let track = map.clone();
        let target = state.clone();
        let marking = region.s.is_some()
            && self
                .owner
                .read_with(cx, |ws, _| ws.marking(region.i))
                .unwrap_or(false);
        let mut el = div()
            .when(marking, |d| d.cursor_crosshair())
            .relative()
            .map(|d| {
                if self.kind == "form-fragment" {
                    d.min_w_0().max_w_full().flex_initial()
                } else {
                    d.w_full()
                }
            })
            .child(view)
            .capture_any_mouse_down(|e: &MouseDownEvent, w, cx| {
                if e.button == MouseButton::Right {
                    w.prevent_default();
                    cx.stop_propagation()
                }
            })
            // The workspace consumes both releases after a two-button pan.
            .capture_any_mouse_up(move |e: &MouseUpEvent, w, cx| {
                let pen = marking && e.button == MouseButton::Left && !e.modifiers.modified();
                let inspect = pictures && e.button == MouseButton::Left && !e.modifiers.modified();
                if !pen && !inspect && e.button != MouseButton::Right {
                    return;
                }
                let state = target.read(cx);
                let mut selected = state
                    .selected_source_range()
                    .map(|r| track.original(r.start, false)..track.original(r.end, true));
                let mut quote = state
                    .selected_text()
                    .trim_end_matches(['\n', '\r'])
                    .to_owned();
                let at = state.source_offset_for_point(e.position);
                let pointer = at.as_ref().map(|hit| track.original(hit.offset(), false));
                let atom = at
                    .and_then(|hit| hit.atom())
                    .map(|r| track.original(r.start, false)..track.original(r.end, true));
                if pictures
                    && let Some(range) = atom.clone()
                    && let Ok(Some((root, src))) = owner.read_with(cx, |ws, _| {
                        let src = region.source(ws)?;
                        src.get(range.clone())?
                            .starts_with("![")
                            .then(|| (ws.project.root.clone(), src.to_owned()))
                    })
                {
                    if inspect
                        && selected.is_none()
                        && image_preview::clicked(&root, &src, range.clone(), w, cx)
                    {
                        w.prevent_default();
                        cx.stop_propagation();
                        return;
                    }
                    if !inspect {
                        selected = Some(range);
                        quote.clear();
                    }
                }
                if inspect && !pen {
                    return;
                }
                if selected.is_none() && atom.is_some() {
                    selected = atom;
                    quote.clear()
                }
                let target = target.clone();
                let _ = owner.update(cx, |ws, cx| {
                    let paragraph = region.source(ws).and_then(|src| {
                        let pos = pointer.unwrap_or(track.first);
                        let start = src.get(..pos)?.rfind("\n\n").map_or(0, |v| v + 2);
                        let end = src[pos..].find("\n\n").map_or(src.len(), |v| pos + v);
                        Some(src[start..end].trim().to_owned())
                    });
                    let quoted = ws.math_selection(quote.trim()).unwrap_or(quote);
                    let selection = selected.and_then(|r| region.capture(ws, r, quoted));
                    if pen {
                        if let Some(sel) = selection {
                            ws.mark_answer(sel, e.position, w, cx)
                        }
                        return;
                    }
                    ws.mark_context(
                        ContextSelection {
                            offset: pointer.unwrap_or(track.first),
                            region,
                            selection,
                            paragraph,
                            state: target,
                        },
                        e.position,
                        w,
                        cx,
                    )
                });
                if !pen {
                    w.prevent_default();
                    cx.stop_propagation()
                }
            });
        let tracker = region.s.and_then(|_| {
            self.owner
                .read_with(cx, |ws, _| {
                    ws.ai
                        .chats
                        .get(&region.i)
                        .map(|chat| chat.viewport.line.clone())
                })
                .ok()
                .flatten()
        });
        if !positions.is_empty() || tracker.is_some() {
            let owner = self.owner.clone();
            let range = self.range.clone();
            el = el.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        if let Some(tracker) = tracker {
                            tracker.paint(region, &range, bounds, &map, &state, (w, cx));
                        }
                        for (at, active, color) in &positions {
                            let state = state.read(cx);
                            let offset = map.display(*at);
                            let line = state
                                .bounds_for_source_offset(offset, CaretAffinity::Downstream)
                                .or_else(|| {
                                    state.bounds_for_source_offset(offset, CaretAffinity::Upstream)
                                });
                            if let Some(rect) = line {
                                let marker = Bounds::new(
                                    point(bounds.left() - px(8.), rect.center().y - px(5.)),
                                    size(px(3.), px(10.)),
                                );
                                w.paint_quad(fill(marker, *color));
                            }
                            if let Some(token) = active {
                                let token = *token;
                                let owner = owner.clone();
                                let rect = line.unwrap_or(bounds);
                                cx.defer(move |cx| {
                                    let _ = owner.update(cx, |ws, cx| {
                                        ws.center_mark(region, token, rect, cx)
                                    });
                                })
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        }
        let notes = self
            .owner
            .read_with(cx, |ws, _| ws.notes_for(region, &self.range))
            .unwrap_or_default();
        annotation::beside(el, notes, region, self.owner, cx)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn project_inside_math_to_the_whole_source() {
        let m = Mapping {
            first: 10,
            trim: 1,
            spans: vec![(3..26, 13..16), (30..55, 20..24)],
        };
        assert_eq!(m.display(17), 26);
        assert_eq!(m.original(5, false), 13);
        assert_eq!(m.original(22, true), 16);
        for at in [11, 12, 13, 16, 17, 18, 19, 20, 24, 25] {
            assert_eq!(m.original(m.display(at), false), at)
        }
    }
}
