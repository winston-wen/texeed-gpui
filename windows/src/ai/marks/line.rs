//! The viewport sidecar owns one character position, independent of bookmarks.
//! Keep only the nearest visible text view until the delayed position flush.
use super::*;
use gpui_base::text::CaretAffinity;
use selection::Mapping;
use std::cell::RefCell;

#[derive(Clone, Copy)]
struct Pin {
    n: usize,
    segment: usize,
    byte: usize,
    y: Pixels,
    width: Pixels,
    offset: Pixels,
}

struct Painted {
    region: Region,
    map: Rc<Mapping>,
    state: WeakEntity<TextViewState>,
    area: Bounds<Pixels>,
    viewport: Bounds<Pixels>,
    distance: Pixels,
}

#[derive(Default)]
pub(in crate::ai) struct Line {
    pin: Cell<Option<Pin>>,
    correction: Cell<Option<(usize, Pixels)>>,
    corrected: Cell<bool>,
    width: Cell<Pixels>,
    frame: RefCell<Option<Painted>>,
    last: RefCell<Option<Painted>>,
}

fn at(state: &TextViewState, byte: usize) -> Option<Bounds<Pixels>> {
    state
        .bounds_for_source_offset(byte, CaretAffinity::Downstream)
        .or_else(|| state.bounds_for_source_offset(byte, CaretAffinity::Upstream))
}

fn restore(value: &Value, rows: &[Row], n: usize, offset: Pixels) -> Option<Pin> {
    let segment = usize::try_from(value["segment"].as_u64()?).ok()?;
    let byte = usize::try_from(value["byte"].as_u64()?).ok()?;
    let y = value["y"].as_f64()?;
    let width = value["width"].as_f64()?;
    let s = rows.get(n)?.form.segments.get(segment)?;
    if !(0.0..=100_000.).contains(&y)
        || !(1.0..=100_000.).contains(&width)
        || !s.text.is_char_boundary(byte)
        || value["id"] != s.id
        || value["revision"] != revision(&s.text)
    {
        return None;
    }
    Some(Pin {
        n,
        segment,
        byte,
        y: px(y as f32),
        width: px(width as f32),
        offset,
    })
}

impl Line {
    pub(in crate::ai) fn load(value: &Value, rows: &[Row], n: usize, offset: Pixels) -> Self {
        Self {
            pin: Cell::new(restore(value, rows, n, offset)),
            ..Self::default()
        }
    }

    pub(super) fn paint(
        &self,
        region: Region,
        range: &Range<usize>,
        area: Bounds<Pixels>,
        map: &Rc<Mapping>,
        state: &Entity<TextViewState>,
        context: (&Window, &App),
    ) {
        let (w, cx) = context;
        let viewport = w.content_mask().bounds;
        if let Some(pin) = self.pin.get()
            && pin.n == region.n
            && region.s == Some(pin.segment)
            && self.width.get() != viewport.size.width
            && pin.width != viewport.size.width
            && (range.contains(&pin.byte) || pin.byte == range.end)
            && let Some(line) = at(state.read(cx), map.display(pin.byte))
        {
            self.correction
                .set(Some((pin.n, line.top() - viewport.top() - pin.y)))
        }
        if area.bottom() <= viewport.top() + px(6.)
            || area.top() >= viewport.bottom()
            || area.size.height < px(6.)
        {
            return;
        }
        let y = viewport.top() + viewport.size.height / 3.;
        let distance = (y - y.clamp(area.top(), area.bottom())).abs();
        let mut frame = self.frame.borrow_mut();
        if frame.as_ref().is_some_and(|v| {
            v.region.n < region.n || (v.region.n == region.n && v.distance <= distance)
        }) {
            return;
        }
        *frame = Some(Painted {
            region,
            area,
            map: map.clone(),
            state: state.downgrade(),
            viewport,
            distance,
        });
    }

    // A resize is corrected once, against the geometry just painted. No
    // delayed scroll is left to overtake the next input or a different tab.
    pub(in crate::ai) fn finish_frame(
        &self,
        n: usize,
        resize: bool,
        allow: bool,
        list: &ListState,
    ) -> bool {
        self.width.set(list.viewport_bounds().size.width);
        *self.last.borrow_mut() = self.frame.take();
        // The first window layout can temporarily be wider than the restored
        // pane and clamp the offset at the end of a short conversation.
        let correction = self.correction.take().or_else(|| {
            let pin = self.pin.get()?;
            (resize && pin.width == self.width.get())
                .then(|| (pin.n, pin.offset - list.logical_scroll_top().offset_in_item))
        });
        if resize
            && allow
            && !list.is_scrollbar_dragging()
            && !list.is_following_tail()
            && let Some((turn, delta)) = correction
            && turn == n
            && delta.abs() > px(0.1)
        {
            self.corrected.set(true);
            list.scroll_by(delta);
            return true;
        }
        false
    }
    pub(in crate::ai) fn corrected(&self) -> bool {
        self.corrected.take()
    }
    pub(in crate::ai) fn clear(&self) {
        self.pin.set(None);
    }
    pub(in crate::ai) fn save(
        &self,
        n: usize,
        offset: Pixels,
        rows: &[Row],
        cx: &App,
    ) -> Option<Value> {
        let last = self.last.borrow();
        let v = last.as_ref().filter(|v| v.region.n == n)?;
        let segment = v.region.s?;
        let s = rows.get(n)?.form.segments.get(segment)?;
        let view = v.state.upgrade()?;
        let state = view.read(cx);
        let y = (v.viewport.top() + v.viewport.size.height / 3.)
            .clamp(v.area.top().max(v.viewport.top()), v.area.bottom() - px(6.));
        let p = point(v.area.center().x, y);
        let hit = state.source_offset_for_point(p)?;
        let line = at(state, hit.offset())?;
        let byte = v.map.original(hit.offset(), false);
        let y = line.top() - v.viewport.top();
        if y < px(0.) || y >= v.viewport.size.height || !s.text.is_char_boundary(byte) {
            return None;
        }
        let width = v.viewport.size.width;
        self.pin.set(Some(Pin {
            n,
            segment,
            byte,
            y,
            width,
            offset,
        }));
        Some(
            json!({"segment":segment,"id":s.id,"revision":revision(&s.text),"byte":byte,"y":f32::from(y),"width":f32::from(width)}),
        )
    }
}
