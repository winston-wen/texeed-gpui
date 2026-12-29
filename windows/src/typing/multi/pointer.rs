use super::*;
type Pos = Point<Pixels>;
#[derive(Clone, Copy)]
pub(super) struct Drag {
    start: Pos,
    button: MouseButton,
    moved: bool,
}
fn hit(e: &EditorState, text: &str, position: Pos, cell: Pixels) -> Span {
    let offset = plan::snap(text, e.index_for_mouse_position(position).0);
    let pad = if text[offset..]
        .chars()
        .next()
        .is_none_or(|c| matches!(c, '\n' | '\r'))
        && let Some(b) = e.range_to_bounds(&(offset..offset))
    {
        ((position.x - b.left()) / cell).round().clamp(0., 16384.) as usize
    } else {
        0
    };
    Span::at(offset, pad)
}
impl Multi {
    pub(super) fn navigate(&self, key: &str, e: &mut EditorState, cx: &mut Context<EditorState>) {
        let text = e.value();
        let mut spans = vec![];
        let cell = self.0.borrow().cell.max(px(1.));
        for &s in &self.0.borrow().spans {
            let p = match key {
                "left" if s.selected() => Span::at(s.lo, s.pad),
                "left" if s.pad > 0 => Span::at(s.lo, s.pad - 1),
                "left" => Span::at(plan::prev(&text, s.lo), 0),
                "right" if s.selected() => Span::at(s.hi, s.tail),
                "right" if s.tail > 0 => Span::at(s.hi, s.tail + 1),
                "right" => Span::at(plan::next(&text, s.hi), 0),
                "home" => Span::at(plan::start(&text, s.hi), 0),
                "end" => Span::at(plan::end(&text, s.hi), 0),
                _ => {
                    let up = key == "up";
                    let visible = e.range_to_bounds(&(s.hi..s.hi)).and_then(|b| {
                        let y = b.center().y + if up { -b.size.height } else { b.size.height };
                        let p = point(b.left() + cell * s.tail as f32, y);
                        e.input_bounds()
                            .contains(&p)
                            .then(|| hit(e, &text, p, cell))
                    });
                    visible.unwrap_or_else(|| {
                        // At the viewport edge hit testing can only see the old row.
                        // Resolve adjacent soft wraps from the prepared display map.
                        let map = e.display_map();
                        let current = e.text().offset_to_point(s.hi);
                        let at = map.buffer_pos_to_display_pos(input::BufferPoint::new(
                            current.row,
                            current.column,
                        ));
                        let row = if up {
                            at.row.saturating_sub(1)
                        } else {
                            (at.row + 1).min(map.display_row_count().saturating_sub(1))
                        };
                        let next =
                            map.display_pos_to_buffer_pos(input::DisplayPoint::new(row, at.col));
                        let pos = e.text().line_start_offset(next.line) + next.col;
                        Span::at(plan::snap(&text, pos), s.tail)
                    })
                }
            };
            plan::add(&mut spans, p)
        }
        self.install(spans, e, cx);
    }
    fn pointer(&self, end: Pos, release: bool, e: &mut EditorState, cx: &mut Context<EditorState>) {
        let Some(drag) = self.0.borrow().drag else {
            return;
        };
        let cell = self.0.borrow().cell;
        let start = drag.start + e.scroll_offset();
        let moved =
            drag.moved || (start.x - end.x).abs() >= px(4.) || (start.y - end.y).abs() >= px(4.);
        if !moved && !release {
            return;
        }
        self.0.borrow_mut().drag = (!release).then_some(Drag { moved, ..drag });
        let text = e.value();
        let mut spans = vec![];
        if moved {
            let Some(h) = e.line_height().filter(|h| *h > px(0.)) else {
                return;
            };
            let left = start.x.min(end.x);
            let right = start.x.max(end.x);
            let low = start.y.min(end.y);
            let high = start.y.max(end.y);
            let pos = e.index_for_mouse_position(point(left, low)).0;
            let row = e.row_bounds(e.text().offset_to_point(pos).row);
            let origin = row.map_or(low, |b| b.top());
            let mut top = origin + h * ((low - origin) / h).floor().max(0.);
            while top <= high && top < e.input_bounds().bottom() {
                let y = top + h / 2.;
                let a = hit(e, &text, point(left, y), cell);
                let b = hit(e, &text, point(right, y), cell);
                plan::add(
                    &mut spans,
                    if a.lo <= b.lo {
                        a.extend(b)
                    } else {
                        b.extend(a)
                    },
                );
                top += h;
            }
            if end.y < start.y {
                spans.reverse();
            }
        } else {
            if drag.button == MouseButton::Left {
                spans = if self.valid(e) {
                    self.0.borrow().spans.clone()
                } else {
                    let r = e.selected_range();
                    vec![Span {
                        lo: r.start,
                        hi: r.end,
                        ..Default::default()
                    }]
                }
            }
            plan::add(&mut spans, hit(e, &text, start, cell));
        }
        self.install(spans, e, cx);
    }
    pub(crate) fn paint(&self, e: &EditorState, w: &mut Window) {
        if !self.active() {
            return;
        }
        let inner = self.0.borrow();
        w.with_content_mask(
            Some(ContentMask {
                bounds: e.input_bounds(),
            }),
            |w| {
                for s in &inner.spans {
                    if s.tail == 0 && w.is_window_active() {
                        continue;
                    }
                    let Some(b) = e.range_to_bounds(&(s.hi..s.hi)) else {
                        continue;
                    };
                    let x = b.left() + inner.cell * s.tail as f32;
                    let left = if !w.is_window_active() && s.lo != s.hi {
                        e.range_to_bounds(&(s.lo..s.lo))
                            .filter(|a| a.top() == b.top())
                            .map_or(b.left(), |a| a.left())
                    } else {
                        b.left() + inner.cell * s.pad as f32
                    };
                    if x > left {
                        w.paint_quad(fill(
                            Bounds::from_corners(point(left, b.top()), point(x, b.bottom())),
                            rgba(0x508dc34d),
                        ));
                    }
                    w.paint_quad(fill(
                        Bounds::new(point(x, b.top()), size(px(3.), b.size.height)),
                        rgb(0x26b9a5),
                    ));
                }
            },
        );
    }
}
impl Workspace {
    pub(crate) fn multi_press(
        &self,
        i: usize,
        event: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let tab = &self.tabs[i];
        if tab.instant() {
            return false;
        }
        let e = tab.editor.read(cx);
        let multi = &tab.sequence.1;
        let pos = event.position;
        let button = event.button;
        if button == MouseButton::Left && event.modifiers != Modifiers::alt() {
            if multi.active() {
                tab.editor.update(cx, |e, cx| multi.reset(e, cx));
            }
            return false;
        }
        if !matches!(button, MouseButton::Left | MouseButton::Middle)
            || !e.input_bounds().contains(&pos)
            || pos.x < e.input_bounds().left() + e.line_number_width()
            || e.is_composing()
        {
            return false;
        }
        tab.sequence.stop(&tab.editor, cx);
        tab.editor.update(cx, |e, cx| {
            e.focus_handle(cx).focus(w, cx);
            if e.completion_menu_state().open {
                e.dismiss_completion_overlay(cx);
            }
            let mut inner = multi.0.borrow_mut();
            let font = w.text_system().resolve_font(&self.editor_font);
            inner.cell = w
                .text_system()
                .layout_width(font, px(self.settings.font_size.clamp(10., 30.)), ' ')
                .max(px(1.));
            inner.drag = Some(Drag {
                button,
                start: pos - e.scroll_offset(),
                moved: false,
            });
        });
        true
    }
    pub(crate) fn multi_move(
        &self,
        end: Pos,
        release: Option<MouseButton>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(t) = self.tabs.iter().find(|t| {
            t.sequence
                .1
                .0
                .borrow()
                .drag
                .is_some_and(|d| release.is_none_or(|b| d.button == b))
        }) else {
            return false;
        };
        t.editor.update(cx, |e, cx| {
            t.sequence.1.pointer(end, release.is_some(), e, cx)
        });
        true
    }
    pub(crate) fn cancel_multi_drag(&self) {
        for tab in &self.tabs {
            tab.sequence.1.0.borrow_mut().drag = None;
        }
    }
}
