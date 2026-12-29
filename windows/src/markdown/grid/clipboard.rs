//! The TeXeed table tag is separate from the plain text. Do not cut a
//! document until ownership of both clipboard formats has transferred.
use super::*;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL},
    System::{DataExchange::*, Memory::*},
};

const UNICODE: u32 = 13;
fn format(name: &str) -> u32 {
    let s = name.encode_utf16().chain([0]).collect::<Vec<_>>();
    unsafe { RegisterClipboardFormatW(s.as_ptr()) }
}
fn table_format() -> u32 {
    format("TeXeed.Markdown.Table.v1")
}
// Direct Win32 formats bypass GPUI's clipboard. The keyboard harness
// substitutes its own grid module, other fixtures need no desktop access.
fn background_fixture() -> bool {
    std::env::var_os("TEXEED_GPUI_TEST_BACKGROUND").is_some_and(|v| v == "1")
        && std::env::var_os("TEXEED_GPUI_HOME").is_some()
}
pub(in crate::markdown) fn has_table() -> bool {
    if background_fixture() {
        return false;
    }
    let kind = table_format();
    kind != 0 && unsafe { IsClipboardFormatAvailable(kind) != 0 }
}
struct Chunk(HGLOBAL);
impl Drop for Chunk {
    fn drop(&mut self) {
        unsafe {
            GlobalFree(self.0);
        }
    }
}
impl Chunk {
    fn new(bytes: &[u8]) -> Option<Self> {
        let h = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if h.is_null() {
            return None;
        }
        let chunk = Self(h);
        unsafe {
            let ptr = GlobalLock(h);
            if ptr.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
            GlobalUnlock(h);
        }
        Some(chunk)
    }
    fn transfer(self, format: u32) -> Option<()> {
        if unsafe { SetClipboardData(format, self.0) }.is_null() {
            return None;
        }
        std::mem::forget(self);
        Some(())
    }
}
struct Clipboard;
impl Drop for Clipboard {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}
pub(super) fn write(w: &Window, text: &str, whole: bool, html: Option<&str>) -> Option<()> {
    if background_fixture() || text.contains('\0') {
        return None;
    }
    let RawWindowHandle::Win32(win) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    let utf16 = text
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect::<Vec<_>>();
    let plain = Chunk::new(&utf16)?;
    let extra = if whole {
        Some((table_format(), Chunk::new(&[1])?))
    } else if let Some(html) = html {
        Some((
            format("HTML Format"),
            Chunk::new(format!("{html}\0").as_bytes())?,
        ))
    } else {
        None
    };
    if matches!(extra, Some((0, _))) || unsafe { OpenClipboard(win.hwnd.get() as _) } == 0 {
        return None;
    }
    let _guard = Clipboard;
    if unsafe { EmptyClipboard() } == 0 {
        return None;
    }
    plain.transfer(UNICODE)?;
    if let Some((kind, content)) = extra {
        content.transfer(kind)?
    }
    Some(())
}

pub(super) fn read_html(w: &Window) -> Option<String> {
    if background_fixture() {
        return None;
    }
    let kind = format("HTML Format");
    if kind == 0 || unsafe { IsClipboardFormatAvailable(kind) } == 0 {
        return None;
    }
    let RawWindowHandle::Win32(win) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    if unsafe { OpenClipboard(win.hwnd.get() as _) } == 0 {
        return None;
    }
    let _guard = Clipboard;
    // The memory is owned by the clipboard. Bound the copy by the allocation
    // as well as the terminator and release the lock before parsing.
    unsafe {
        let h = GetClipboardData(kind);
        if h.is_null() {
            return None;
        }
        let n = GlobalSize(h);
        if n == 0 || n > 16_000_001 {
            return None;
        }
        let ptr = GlobalLock(h);
        if ptr.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(ptr.cast::<u8>(), n);
        let owned = data[..data.iter().position(|&b| b == 0).unwrap_or(n)].to_vec();
        GlobalUnlock(h);
        String::from_utf8(owned).ok()
    }
}

pub(in crate::markdown) fn read_item(cx: &App) -> Option<ClipboardItem> {
    cx.read_from_clipboard()
}
pub(super) fn read_text(cx: &App) -> Option<String> {
    cx.read_from_clipboard().and_then(|v| v.text())
}
