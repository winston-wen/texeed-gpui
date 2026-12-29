// Only linked into the keyboard test executable. No shared Windows clipboard.
use super::*;
pub(in crate::markdown) fn has_table()->bool{false}
pub(super) fn write(_: &Window,text:&str,whole:bool,html:Option<&str>)->Option<()>{
    if (!std::path::Path::new("cells-test").is_file() && !std::path::Path::new("multi-test").is_file()) || whole{return None}
    std::fs::write("grid.txt",text).ok()?;
    std::fs::write("grid.html",html.unwrap_or("")).ok()
}
pub(super) fn read_html(_:&Window)->Option<String>{std::fs::read_to_string("grid.html").ok()}
pub(super) fn read_text(_:&App)->Option<String>{std::fs::read_to_string("grid.txt").ok()}
pub(in crate::markdown) fn read_item(cx:&App)->Option<ClipboardItem>{read_text(cx).map(ClipboardItem::new_string)}
