//! Click the wheel to latch autoscroll or hold and move to scroll until release.
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::time::Instant;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture};

const DEAD_ZONE: f32 = 12.;
const MAX_SPEED: f32 = 1800.;
fn speed(delta: Pixels, offset: Pixels, max: Pixels) -> f32 {
    let distance = f32::from(delta);
    if max <= px(0.5)
        || distance.abs() <= DEAD_ZONE
        || (distance < 0. && offset <= px(0.001))
        || (distance > 0. && offset >= max - px(0.001))
    {
        return 0.;
    }
    distance.signum() * ((distance.abs() - DEAD_ZONE) * 4.).min(MAX_SPEED)
}

enum Target {
    Paper(ScrollHandle),
    List(ListState, Option<ScrollHandle>),
}
impl Target {
    fn bounds(&self) -> Bounds<Pixels> {
        match self {
            Self::Paper(s) => s.bounds(),
            Self::List(l, _) => l.viewport_bounds(),
        }
    }
    fn range(&self) -> (Point<Pixels>, Point<Pixels>) {
        match self {
            Self::Paper(s) => (-s.offset(), s.max_offset()),
            Self::List(list, s) => {
                let x = s.as_ref().map_or(px(0.), |s| -s.offset().x);
                let width = s.as_ref().map_or(px(0.), |s| s.max_offset().x);
                (
                    point(x, -list.scroll_px_offset_for_scrollbar().y),
                    point(width, list.max_offset_for_scrollbar().y),
                )
            }
        }
    }
    fn advance(&self, delta: Point<Pixels>) {
        match self {
            Self::Paper(s) => pan::move_by(s, -delta),
            Self::List(l, h) => {
                if delta.y != px(0.) {
                    l.scroll_by(delta.y)
                }
                if let Some(s) = h
                    && delta.x != px(0.)
                {
                    pan::move_by(s, point(-delta.x, px(0.)))
                }
            }
        }
    }
}

pub(crate) struct AutoScroll {
    key: Key,
    target: Target,
    origin: Point<Pixels>,
    pointer: Point<Pixels>,
    held: bool,
    dragged: bool,
    hwnd: isize,
    frame: Option<Instant>,
}
impl Drop for AutoScroll {
    fn drop(&mut self) {
        // The backend normally releases capture itself on button-up.
        if !self.held && self.captured() {
            unsafe {
                let _ = ReleaseCapture();
            }
        }
    }
}
impl AutoScroll {
    fn captured(&self) -> bool {
        unsafe { GetCapture() as isize == self.hwnd }
    }
    fn motion(&self) -> Point<f32> {
        let (at, max) = self.target.range();
        let d = self.pointer - self.origin;
        point(speed(d.x, at.x, max.x), speed(d.y, at.y, max.y))
    }
    fn move_pointer(&mut self, p: Point<Pixels>) {
        self.pointer = p;
        let d = p - self.origin;
        self.dragged |= self.held && f32::from(d.x).hypot(f32::from(d.y)) > DEAD_ZONE;
    }
}

impl Workspace {
    pub(crate) fn auto_start(
        &mut self,
        key: Key,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if e.modifiers != Modifiers::default() || self.pan.grabbing() || self.gesture.is_some() {
            return;
        }
        let target = match key {
            Key::Preview(i) => Target::Paper(self.tabs[i].pages.scroll.clone()),
            Key::Chat(i) => {
                let Some(list) = self.ai.read_scroll(i) else {
                    return;
                };
                Target::List(list.clone(), None)
            }
            Key::Source(i) => {
                let Some(page) = self.tabs[i].markdown.as_mut().filter(|p| p.instant) else {
                    return;
                };
                let Some((list, h)) = page.auto_view(e.position) else {
                    return;
                };
                Target::List(list, h)
            }
            _ => return,
        };
        let (_, max) = target.range();
        let area = target.bounds();
        if max.x <= px(0.5) && max.y <= px(0.5) || !area.contains(&e.position) {
            return;
        }
        let Ok(handle) = HasWindowHandle::window_handle(w) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let auto = AutoScroll {
            key,
            target,
            origin: e.position - area.origin,
            pointer: e.position - area.origin,
            held: true,
            dragged: false,
            hwnd: handle.hwnd.get(),
            frame: None,
        };
        if !auto.captured() {
            return;
        }
        self.auto = Some(auto);
        self.navigation = None;
        self.pan = Default::default();
        cx.stop_propagation();
        w.prevent_default();
        cx.notify()
    }
    pub(crate) fn auto_release(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) -> bool {
        let Some(auto) = self.auto.as_mut() else {
            return false;
        };
        if !auto.held || e.button != MouseButton::Middle {
            return false;
        }
        auto.move_pointer(e.position - auto.target.bounds().origin);
        if auto.dragged {
            self.auto = None
        } else {
            // GPUI released the initial capture before dispatching this up.
            // A click keeps receiving pointer motion until explicitly stopped.
            unsafe {
                SetCapture(auto.hwnd as _);
            }
            auto.held = false;
            if !auto.captured() {
                self.auto = None
            }
        }
        cx.notify();
        true
    }
    pub(crate) fn stop_auto(&mut self, cx: &mut Context<Self>) -> bool {
        if self.auto.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }
    fn auto_tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(auto) = self.auto.as_mut() else {
            return;
        };
        let Some(start) = auto.frame.take() else {
            return;
        };
        if !auto.captured()
            || self
                .layout
                .owner(auto.key)
                .is_none_or(|(_, g)| g.active != auto.key)
        {
            self.stop_auto(cx);
            return;
        }
        let speed = auto.motion();
        if speed == Point::default() {
            return;
        }
        let dt = start.elapsed().as_secs_f32().min(0.1);
        if let Key::Chat(i) = auto.key {
            self.ai.cancel_read_jump(i)
        }
        auto.target
            .advance(point(px(speed.x * dt), px(speed.y * dt)));
        if let Key::Preview(i) = auto.key {
            self.tabs[i].pages.refresh(w, cx);
            self.paper_scroll(i, w, cx);
        }
        cx.notify()
    }
    pub(crate) fn auto_layer(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let auto = self.auto.as_mut()?;
        if !auto.captured()
            || self
                .layout
                .owner(auto.key)
                .is_none_or(|(_, g)| g.active != auto.key)
        {
            self.auto = None;
            return None;
        }
        let bounds = auto.target.bounds();
        let max = auto.target.range().1;
        if auto.motion() != Point::default() && auto.frame.is_none() {
            auto.frame = Some(Instant::now());
            cx.on_next_frame(w, Self::auto_tick);
        }
        let clamp = |x: Pixels, size: Pixels| {
            if size < px(49.) {
                size * 0.5
            } else {
                x.clamp(px(24.5), size - px(24.5))
            }
        };
        let center = bounds.origin
            + point(
                clamp(auto.origin.x, bounds.size.width),
                clamp(auto.origin.y, bounds.size.height),
            );
        let owner = cx.weak_entity();
        Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    div()
                        .absolute()
                        .top(center.y - px(24.))
                        .left(center.x - px(24.))
                        .size(px(48.))
                        .rounded_full()
                        .bg(rgba(0xdbdbdbeb))
                        .border_1()
                        .border_color(rgba(0x3c3c3c96))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(div().size(px(5.2)).rounded_full().bg(rgb(0x333333))),
                )
                .child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, w, _| {
                            let weak = owner.clone();
                            w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    let _ = weak.update(cx, |ws, cx| {
                                        if let Some(a) = &mut ws.auto {
                                            a.move_pointer(e.position - a.target.bounds().origin);
                                            cx.notify();
                                            cx.stop_propagation()
                                        }
                                    });
                                }
                            });
                            w.on_mouse_event(move |_: &ScrollEvent, phase, _, cx| {
                                if phase == DispatchPhase::Capture {
                                    let _ = owner.update(cx, |ws, cx| ws.stop_auto(cx));
                                }
                            });
                            let stroke = rgb(0x333333);
                            let mut path = PathBuilder::stroke(px(3.));
                            for (x, y) in [(0f32, -1f32), (0., 1.), (-1., 0.), (1., 0.)] {
                                if (if x == 0. { max.y } else { max.x }) <= px(0.5) {
                                    continue;
                                }
                                let v = |a: f32, b: f32| {
                                    center + point(px(a * x + b * y), px(a * y - b * x))
                                };
                                path.move_to(v(10., 4.));
                                path.line_to(v(15., 0.));
                                path.line_to(v(10., -4.));
                            }
                            if let Ok(path) = path.build() {
                                w.paint_path(path, stroke);
                            }
                        },
                    )
                    .absolute()
                    .inset_0(),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn proportional_speed_respects_axis_limits_and_dead_zone() {
        for (d, s) in [
            (-600., -1800.),
            (-13., -4.),
            (-12., 0.),
            (12., 0.),
            (112., 400.),
            (490., 1800.),
        ] {
            assert_eq!(speed(px(d), px(35.), px(75.)), s);
        }
        assert_eq!(speed(px(35.), px(0.), px(0.5)), 0.);
        assert_eq!(speed(px(-35.), px(0.), px(80.)), 0.);
        assert_eq!(speed(px(40.), px(80.), px(80.)), 0.);
    }
}
