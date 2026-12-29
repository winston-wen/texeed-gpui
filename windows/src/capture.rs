use gpui::{App, Window};

fn capture_frame(w: &Window) -> anyhow::Result<()> {
    use std::fs;
    // Use a single output inside the disposable test home. Publish after
    // closing the file so the driver never sees a partial pixel buffer.
    let dir = std::path::PathBuf::from(
        std::env::var_os("TEXEED_GPUI_HOME").ok_or_else(|| anyhow::anyhow!("missing test home"))?,
    );
    let image = w.render_to_image()?;
    let tmp = dir.join("capture.tmp");
    fs::write(&tmp, image.into_raw())?;
    fs::rename(tmp, dir.join("capture.rgba"))?;
    Ok(())
}

// Capture must not send a key event: doing that during a drag can cancel the
// pointer gesture. The test process owns the event and signals one frame at a time.

pub fn watch_frame_requests(w: &Window, cx: &App, view: gpui::WeakEntity<crate::Workspace>) {
    use futures_util::StreamExt;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{INFINITE, OpenEventW, WaitForSingleObject},
    };
    let Ok(id) = std::env::var("TEXEED_GPUI_CAPTURE_ID") else {
        return;
    };
    if uuid::Uuid::parse_str(&id).is_err() {
        return;
    }
    let (tx, mut rx) = futures_channel::mpsc::unbounded();
    std::thread::spawn(move || {
        let name: Vec<_> = format!("Local\\TeXeed-GPUI-{id}\0")
            .encode_utf16()
            .collect();
        // SAFETY: the UTF-16 buffer is NUL-terminated. This thread only waits
        // on the named event with SYNCHRONIZE access and owns its handle.
        let handle = unsafe { OpenEventW(0x00100000, 0, name.as_ptr()) };
        if handle.is_null() {
            return;
        }
        while unsafe { WaitForSingleObject(handle, INFINITE) } == WAIT_OBJECT_0 {
            if tx.unbounded_send(()).is_err() {
                break;
            }
        }
        unsafe { CloseHandle(handle) };
    });
    w.spawn(cx, async move |cx| {
        while rx.next().await.is_some() {
            let Ok(result) = cx.update(|w, cx| {
                if let Some(home) = std::env::var_os("TEXEED_GPUI_HOME") {
                    let home = std::path::PathBuf::from(home);
                    if let Ok(target) = std::fs::read_to_string(home.join("capture-child")) {
                        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
                        for child in cx.windows() {
                            if child == Window::window_handle(w) {
                                continue;
                            }
                            let Ok(Some(captured)) = child.update(cx, |_, dialog, _| {
                                let RawWindowHandle::Win32(handle) =
                                    HasWindowHandle::window_handle(dialog).ok()?.as_raw()
                                else {
                                    return None;
                                };
                                (handle.hwnd.get().to_string() == target.trim())
                                    .then(|| capture_frame(dialog))
                            }) else {
                                continue;
                            };
                            return captured;
                        }
                        anyhow::bail!("missing test dialog")
                    }
                    if home.join("read-selection").is_file()
                        && let Some(v) = view.upgrade()
                    {
                        let raw = gpui_base::TextSelection::selected_text(w, cx);
                        let selected = v.read(cx).math_selection(&raw).unwrap_or(raw);
                        let _ = std::fs::write(home.join("selection.txt"), selected);
                    }
                }
                capture_frame(w)
            }) else {
                break;
            };
            if let Err(err) = result {
                eprintln!("Capture failed: {err:#}")
            }
        }
    })
    .detach()
}
