//! Parse destination URLs through Markdown so escaped labels and reference
//! definitions work without turning links or source examples into file reads.
use super::*;
use ::markdown::{ParseOptions, mdast::Node};
use std::{
    collections::HashMap,
    path::{Component, Path, Prefix},
};
use url::Url;
#[derive(Debug)]
pub(super) struct Picture {
    pub range: Range<usize>,
    pub alt: String,
    pub label: Range<usize>,
    pub url: String,
}
fn visit<'a>(node: &'a Node, defs: &mut HashMap<&'a str, &'a str>, images: &mut Vec<&'a Node>) {
    match node {
        Node::Image(_) | Node::ImageReference(_) => images.push(node),
        Node::Definition(d) => {
            defs.entry(&d.identifier).or_insert(&d.url);
        }
        _ => {
            if let Some(children) = node.children() {
                for n in children {
                    visit(n, defs, images)
                }
            }
        }
    }
}
pub(super) fn scan(text: &str) -> Vec<Picture> {
    if !text.contains("![") {
        return vec![];
    }
    let mut opts = ParseOptions::gfm();
    opts.constructs.math_flow = true;
    opts.constructs.math_text = true;
    let Ok(doc) = ::markdown::to_mdast(text, &opts) else {
        return vec![];
    };
    let mut definitions = HashMap::new();
    let mut images = vec![];
    visit(&doc, &mut definitions, &mut images);
    images
        .into_iter()
        .filter_map(|n| {
            let (alt, url) = match n {
                Node::Image(n) => (&n.alt, n.url.as_str()),
                Node::ImageReference(n) => (&n.alt, *definitions.get(n.identifier.as_str())?),
                _ => return None,
            };
            let p = n.position()?;
            let range = p.start.offset..p.end.offset;
            let raw = text.get(range.clone())?;
            if raw.contains('\n') {
                return None;
            }
            let mut depth = 0;
            let mut escaped = false;
            let end = raw
                .char_indices()
                .find(|&(_, c)| {
                    if !escaped {
                        match c {
                            '[' => depth += 1,
                            ']' => {
                                depth -= 1;
                                if depth == 0 {
                                    return true;
                                }
                            }
                            _ => (),
                        }
                    }
                    escaped = c == '\\' && !escaped;
                    false
                })?
                .0;
            Some(Picture {
                label: range.start + 2..range.start + end,
                range,
                alt: alt.clone(),
                url: url.to_owned(),
            })
        })
        .collect()
}
fn local(path: &Path) -> bool {
    path.is_absolute()
        && matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
}
pub fn resolve(dir: &Path, url: &str) -> Option<PathBuf> {
    let raw = url.trim();
    if raw.is_empty() {
        return None;
    }
    let path = if local(Path::new(raw)) {
        PathBuf::from(raw)
    } else if let Ok(uri) = Url::parse(raw) {
        if uri.scheme() != "file" || uri.host().is_some() {
            return None;
        }
        uri.to_file_path().ok()?
    } else {
        let name = percent_encoding::percent_decode_str(raw)
            .decode_utf8()
            .ok()?;
        if Path::new(name.as_ref()).has_root() || name.contains(':') {
            return None;
        }
        dir.join(name.as_ref())
    };
    local(&path).then_some(path)
}
pub fn supported(path: &Path) -> bool {
    local(path)
        && path.extension().is_some_and(|ext| {
            matches!(
                ext.to_string_lossy().to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "bmp" | "gif" | "tif" | "tiff" | "ico" | "svg"
            )
        })
}
fn link(path: &Path) -> Option<String> {
    image_link(path, None)
}
pub(super) fn image_link(path: &Path, alt: Option<&str>) -> Option<String> {
    let label = alt
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(path.file_stem()?.to_str()?)
        .replace(['\n', '\r'], " ")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('[', "&#91;")
        .replace(']', "&#93;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;");
    let dest = Url::from_file_path(path)
        .ok()?
        .as_str()
        .replace('(', "%28")
        .replace(')', "%29")
        .replace('[', "%5B")
        .replace(']', "%5D")
        .replace('&', "%26");
    Some(format!("![{label}]({dest})"))
}
impl Workspace {
    pub(crate) fn image_drop_target(&self, i: usize, el: Div, cx: &mut Context<Self>) -> Div {
        let page = self.tabs[i].markdown.as_ref().unwrap();
        if !cx.has_active_drag() {
            page.drop_caret.set(None)
        }
        let color = self.p.accent;
        el.on_drag_move(
            cx.listener(move |this, e: &DragMoveEvent<ExternalPaths>, _, cx| {
                let paths = e.drag(cx).paths();
                let ok = !paths.is_empty() && paths.iter().all(|p| supported(p));
                this.image_drag(
                    i,
                    e.event.position,
                    ok && e.bounds.contains(&e.event.position),
                    cx,
                )
            }),
        )
        .on_drag_move(cx.listener(
            move |this, e: &DragMoveEvent<project::priority::Link>, _, cx| {
                let ok = supported(&e.drag(cx).0);
                this.image_drag(
                    i,
                    e.event.position,
                    ok && e.bounds.contains(&e.event.position),
                    cx,
                )
            },
        ))
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, w, cx| {
            this.drop_pictures(i, paths.paths(), w, cx)
        }))
        .on_drop(
            cx.listener(move |this, d: &project::priority::Link, w, cx| {
                this.drop_pictures(i, std::slice::from_ref(&d.0), w, cx)
            }),
        )
        .when_some(page.drop_caret.get(), move |el, pos| {
            el.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        if bounds.contains(&pos) {
                            w.paint_quad(fill(
                                Bounds::new(pos - point(px(1.5), px(10.)), size(px(3.), px(20.))),
                                color,
                            ))
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
    }
    fn image_drag(&self, i: usize, p: Point<Pixels>, ok: bool, cx: &mut Context<Self>) {
        let t = &self.tabs[i];
        let editor = t.editor.read(cx);
        let Some(page) = &t.markdown else { return };
        let marker = (|| {
            if !ok || !editor.is_editable() {
                return None;
            }
            if page.instant {
                let (at, false) = page.geometry.nearest(p)? else {
                    return None;
                };
                if !matches!(page.doc.block(page.doc.line_at(at)), Some(Block::Line(_))) {
                    return None;
                }
                let lines = page.geometry.runs.borrow();
                let line = lines
                    .iter()
                    .find(|l| at >= l.range.start && at <= l.range.end)?;
                let left = line.layout.position_for_index(line.index(at))?;
                Some(left + point(px(0.), line.layout.line_height() * 0.5))
            } else {
                let at = editor.index_for_mouse_position(p).0;
                let bounds = editor.range_to_bounds(&(at..at))?;
                Some(point(bounds.left(), bounds.center().y))
            }
        })();
        if page.drop_caret.replace(marker) != marker {
            cx.notify()
        }
    }
    fn drop_pictures(
        &mut self,
        i: usize,
        paths: &[PathBuf],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() || !paths.iter().all(|p| supported(p) && p.is_file()) {
            return;
        }
        let Some(tab) = self.tabs.get_mut(i) else {
            return;
        };
        let Some(page) = tab.markdown.as_mut() else {
            return;
        };
        page.drop_caret.set(None);
        let editor = tab.editor.read(cx);
        if !editor.is_editable() {
            return;
        }
        let at = if page.instant {
            let Some((at, false)) = page.geometry.nearest(w.mouse_position()) else {
                return;
            };
            at
        } else {
            page.refresh(editor.value());
            editor.index_for_mouse_position(w.mouse_position()).0
        };
        let doc = &page.doc;
        let mut line = doc.line_at(at);
        if page.instant && !matches!(doc.block(line), Some(Block::Line(_))) {
            return;
        }
        let paragraph = |n: usize| {
            let s = &page.text[doc.lines[n].clone()];
            !s.trim().is_empty()
                && (!page.instant
                    || matches!(doc.block(n), Some(Block::Line(_)))
                        && !block::LIST.is_match(s)
                        && !block::HEADER.is_match(s)
                        && !s.starts_with("!["))
        };
        if paragraph(line) {
            while line + 1 < doc.lines.len() && paragraph(line + 1) {
                line += 1
            }
        }
        let Some(links) = paths.iter().map(|p| link(p)).collect::<Option<Vec<_>>>() else {
            return;
        };
        let mut end = doc.lines[line].end;
        tab.sequence.stop(&tab.editor, cx);
        tab.editor.update(cx, |e, cx| {
            e.focus(w, cx);
            for (n, url) in links.iter().enumerate() {
                let (pos, insert) = if n == 0 {
                    (at, url.clone())
                } else {
                    (end, format!("\n\n{url}"))
                };
                e.end_undo_group();
                e.replace_ranges([(pos..pos, insert.as_str())], w, cx);
                let caret = pos + insert.len() - 1;
                e.set_selected_range(caret..caret, cx);
                end += insert.len();
            }
            e.end_undo_group()
        });
        cx.stop_propagation();
        cx.notify()
    }
}
pub(super) fn allows(doc: &Document, text: &str, sel: &Range<usize>) -> bool {
    let first = doc.line_at(sel.start);
    let last = doc.line_at(sel.end);
    if (first..=last).any(|n| {
        matches!(
            doc.block(n),
            Some(Block::Code(_) | Block::Table { .. } | Block::Equation { .. })
        )
    }) {
        return false;
    }
    [sel.start, sel.end].into_iter().all(|at| {
        let inside = |r: &Range<usize>| r.start < at && at < r.end;
        let row = &doc.lines[doc.line_at(at)];
        static CODE_LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"\x60+[^\x60]*\x60+|\[[^\]]*\](\([^)]*\)|\[[^\]]*\])").unwrap()
        });
        !doc.pictures.iter().any(|p| inside(&p.range))
            && !doc.formulas.iter().any(|f| inside(&f.range))
            && !CODE_LINK
                .find_iter(&text[row.clone()])
                .any(|m| inside(&(row.start + m.start()..row.start + m.end())))
    })
}
fn save_bitmap(dir: &Path, bitmap: &Image) -> anyhow::Result<String> {
    let mut reader =
        image::ImageReader::new(std::io::Cursor::new(bitmap.bytes())).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let pixels = reader.decode()?;
    let assets = dir.join("assets");
    std::fs::create_dir_all(&assets)?;
    anyhow::ensure!(
        !latex::reparse(&assets.symlink_metadata()?),
        "图片目录指向其他位置。"
    );
    let name = format!("image-{}.png", uuid::Uuid::new_v4().simple());
    let mut file = tempfile::NamedTempFile::new_in(&assets)?;
    pixels.write_to(&mut file, image::ImageFormat::Png)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(assets.join(&name))?;
    Ok(format!("![图片](assets/{name})"))
}
fn pasted(dir: &Path, item: &ClipboardItem) -> anyhow::Result<Option<String>> {
    if let Some(paths) = item.entries().iter().find_map(|e| match e {
        ClipboardEntry::ExternalPaths(p) => Some(p.paths()),
        _ => None,
    }) {
        if paths.is_empty() || !paths.iter().all(|p| supported(p) && p.is_file()) {
            return Ok(None);
        }
        return Ok(paths.iter().map(|p| link(p)).collect());
    }
    if let Some(bitmap) = item.entries().iter().find_map(|e| match e {
        ClipboardEntry::Image(b) => Some(b),
        _ => None,
    }) {
        return save_bitmap(dir, bitmap).map(Some);
    }
    Ok(None)
}
impl Workspace {
    pub(crate) fn paste_markdown_picture(
        &mut self,
        item: &ClipboardItem,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if item
            .entries()
            .iter()
            .all(|e| matches!(e, ClipboardEntry::String(_)))
        {
            return false;
        }
        let i = self.active;
        let Some(tab) = self.tabs.get_mut(i) else {
            return false;
        };
        let Some(page) = tab.markdown.as_ref().filter(|p| p.instant) else {
            return false;
        };
        let e = tab.editor.read(cx);
        if !e.is_editable() || e.is_composing() || !e.focus_handle(cx).is_focused(w) {
            return false;
        }
        let sel = e.selected_range();
        if page.cell.is_some() || !allows(&page.doc, &page.text, &sel) {
            return false;
        }
        let Some(dir) = tab.doc.path.parent() else {
            return false;
        };
        match pasted(dir, item) {
            Ok(Some(text)) => {
                let op = if let Some((insert, at)) =
                    page.geometry.insert_paragraph(sel.clone(), &text)
                {
                    edit::Edit {
                        at,
                        ..edit::change(sel, insert)
                    }
                } else {
                    edit::change(sel, text)
                };
                tab.sequence.stop(&tab.editor, cx);
                edit::edit(&tab.editor, op, w, cx);
            }
            Ok(None) => return false,
            Err(e) => self.message = format!("无法粘贴图片，{e}"),
        }
        cx.notify();
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn pasted_bitmap_is_a_unique_snapshot_and_files_remain_links() {
        let temp = tempfile::tempdir().unwrap();
        let jpg = Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../assets/TeXeed.png").to_vec(),
        );
        let item = ClipboardItem::new_image(&jpg);
        let a = pasted(temp.path(), &item).unwrap().unwrap();
        let b = pasted(temp.path(), &item).unwrap().unwrap();
        assert_ne!(a, b);
        let paths = [a, b].map(|s| temp.path().join(&scan(&s)[0].url));
        assert_eq!(image::image_dimensions(&paths[0]).unwrap(), (1024, 1024));
        let files = ClipboardItem::from(ClipboardEntry::ExternalPaths(ExternalPaths(
            paths.clone().into_iter().collect(),
        )));
        let links = scan(&pasted(temp.path(), &files).unwrap().unwrap());
        assert_eq!(links.len(), 2);
        assert_eq!(resolve(temp.path(), &links[1].url).unwrap(), paths[1]);
        let source =
            "word \x60code\x60 $s$ [label](a) ![alt](a)\n\n\x60\x60\x60\ncode\n\x60\x60\x60";
        let doc = Document::parse(source);
        assert!(allows(&doc, source, &(1..2)));
        for token in ["code", "$s", "label", "alt"] {
            let pos = source.find(token).unwrap() + 1;
            assert!(!allows(&doc, source, &(pos..pos)));
        }
        assert!(!allows(&doc, source, &(1..source.len())));
    }
    #[::core::prelude::v1::test]
    fn paths_and_protected_ranges() {
        let dir = Path::new(r"C:\work");
        for url in [
            r"\\host\share\a.png",
            "file://host/a.png",
            "https://a.org/a.png",
            "//host/a",
            "%5C%5Chost%5Cx",
        ] {
            assert!(resolve(dir, url).is_none(), "{url}")
        }
        assert_eq!(
            resolve(dir, "images/a%20b.png").unwrap(),
            dir.join("images/a b.png")
        );
        let path = dir.join("图[2] & (a).png");
        let source = link(&path).unwrap();
        let doc = format!("{source}\n\n![参考][ref]\n\n[ref]: diagram.png\n\n\x60![code](x)\x60");
        let images = scan(&doc);
        assert_eq!(images.len(), 2);
        assert_eq!(resolve(dir, &images[0].url).unwrap(), path);
        assert_eq!(images[1].url, "diagram.png");
        assert_eq!(&doc[images[1].label.clone()], "参考")
    }
}
