//! Persist the normal rectangle in DIP even while maximized or fullscreen.
//! SetWindowPlacement may synchronously deliver WM_SIZE, so run it on the
//! foreground executor outside GPUI's borrow of the window.
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Copy, Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Placement {
    normal: [f32; 4],
    maximized: bool,
    fullscreen: bool,
}
#[derive(Default)]
pub(crate) struct Frame {
    pub(super) saved: Option<Placement>,
    applying: Option<Task<()>>,
}

fn hwnd(w: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get() as HWND)
}
fn read(hwnd: HWND) -> Option<WINDOWPLACEMENT> {
    let mut native = WINDOWPLACEMENT {
        length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    (unsafe { GetWindowPlacement(hwnd, &mut native) } != 0).then_some(native)
}

impl Placement {
    pub(super) fn legacy(v: &serde_json::Value) -> Option<Self> {
        let field = |key: &str| v[key].as_f64().map(|v| v as f32);
        let maximized = v["Maximized"] == true;
        let fullscreen = v["Fullscreen"] == true;
        if !maximized && !fullscreen && field("WindowWidth").is_none() {
            return None;
        }
        Some(Self {
            normal: ["WindowLeft", "WindowTop", "WindowWidth", "WindowHeight"]
                .map(|k| field(k).unwrap_or_default()),
            maximized,
            fullscreen,
        })
    }
    fn fit(self, screen: [f32; 4]) -> Option<[f32; 4]> {
        let [x, y, w, h] = self.normal;
        let [left, top, width, height] = screen;
        if !self.normal.into_iter().all(f32::is_finite)
            || !(280.0..=10000.).contains(&w)
            || !(320.0..=10000.).contains(&h)
            || x + w < left
            || y + h < top
            || x > left + width
            || y > top + height
        {
            return None;
        }
        let w = w.min(width.max(280.));
        let h = h.min(height.max(320.));
        Some([
            x.clamp(left, left + (width - w).max(0.)),
            y.clamp(top, top + (height - h).max(0.)),
            w,
            h,
        ])
    }
    fn apply(self, handle: HWND, scale: f32) -> bool {
        let Some(mut native) = read(handle) else {
            return false;
        };
        let screen = [
            SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
            SM_CXVIRTUALSCREEN,
            SM_CYVIRTUALSCREEN,
        ]
        .map(|k| unsafe { GetSystemMetrics(k) } as f32 / scale);
        if let Some([x, y, w, h]) = self.fit(screen) {
            let device = |n: f32| (n * scale).round() as i32;
            native.rcNormalPosition = RECT {
                left: device(x),
                top: device(y),
                right: device(x + w),
                bottom: device(y + h),
            };
        }
        native.flags = 0;
        native.showCmd = if self.maximized {
            SW_SHOWMAXIMIZED
        } else {
            SW_SHOWNOACTIVATE
        } as u32;
        unsafe { SetWindowPlacement(handle, &native) != 0 }
    }
}
impl Frame {
    pub(crate) fn observe(&mut self, w: &Window) {
        if w.is_fullscreen() {
            if let Some(s) = self.saved.as_mut() {
                s.fullscreen = true
            }
            return;
        }
        let Some(native) = hwnd(w).and_then(read) else {
            return;
        };
        let rect = native.rcNormalPosition;
        let scale = w.scale_factor();
        let normal = [
            rect.left,
            rect.top,
            rect.right - rect.left,
            rect.bottom - rect.top,
        ]
        .map(|a| a as f32 / scale);
        let maximized =
            native.showCmd == SW_SHOWMAXIMIZED as u32 || native.flags & WPF_RESTORETOMAXIMIZED != 0;
        self.saved = Some(Placement {
            normal,
            maximized,
            fullscreen: false,
        })
    }

    pub(super) fn restore(
        &mut self,
        state: Option<Placement>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        self.applying = None;
        self.observe(w);
        let Some(state) = state.filter(|p| Some(*p) != self.saved) else {
            return;
        };
        let Some(handle) = hwnd(w).map(|h| h as isize) else {
            return;
        };
        if w.is_fullscreen() {
            w.toggle_fullscreen()
        }
        let scale = w.scale_factor();
        self.applying = Some(cx.spawn_in(w, async move |owner, cx| {
            let restored = state.apply(handle as HWND, scale);
            let _ = owner.update_in(cx, |ws, w, cx| {
                ws.frame.observe(w);
                if !restored {
                    ws.message = "窗口位置恢复失败。".into();
                    cx.notify();
                }
                if state.fullscreen && !w.is_fullscreen() {
                    w.toggle_fullscreen()
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn reject_unreachable_and_fit_partial_monitor() {
        let fit = |normal| {
            Placement {
                normal,
                maximized: false,
                fullscreen: false,
            }
            .fit([-800., 0., 2000., 900.])
        };
        assert_eq!(
            fit([-820., 20., 780., 1080.]),
            Some([-800., 0., 780., 900.])
        );
        assert_eq!(fit([1130., 25., 620., 510.]), Some([580., 25., 620., 510.]));
        for bad in [
            [1400., 0., 400., 400.],
            [0., 0., 100., 500.],
            [0., 0., f32::INFINITY, 400.],
            [0., 0., 700., 10001.],
        ] {
            assert_eq!(fit(bad), None)
        }
    }
}
