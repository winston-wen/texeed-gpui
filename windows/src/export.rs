//! A menu choice names one particular build. Recompilation, a new warning
//! or a project switch while choosing the destination invalidates that choice.
use super::*;
use anyhow::Context as _;
use std::{fs, io, time::SystemTime};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp(u64, SystemTime);
fn stamp(path: &Path) -> Option<Stamp> {
    let m = fs::metadata(path).ok()?;
    if !m.is_file() {
        return None;
    }
    Some(Stamp(m.len(), m.modified().ok()?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    generation: u64,
    previous: bool,
    file: Stamp,
}
impl Tab {
    pub(crate) fn export_version(&self) -> Option<Version> {
        let pdf = self.pdf.as_ref()?;
        Some(Version {
            generation: pdf.generation,
            previous: self.failed || pdf.revision == u64::MAX,
            file: stamp(&pdf.file)?,
        })
    }
}
fn note(version: Option<Version>) -> &'static str {
    match version {
        None => "（无 PDF）",
        Some(v) if v.previous => "（上次成功版本）",
        _ => "",
    }
}
pub(crate) fn label(version: Option<Version>) -> &'static str {
    match version {
        None => "导出 PDF（无 PDF）",
        Some(v) if v.previous => "导出 PDF（上次成功版本）…",
        _ => "导出 PDF…",
    }
}
pub(crate) fn entry_hint(entry: &str, version: Option<Version>) -> String {
    format!("导出 {entry} 的 PDF{}", note(version))
}
pub(crate) fn entry_label(entry: &str, version: Option<Version>) -> String {
    format!(
        "{entry}{}{}",
        note(version),
        if version.is_some() { "…" } else { "" }
    )
}

// Never truncate a previous export until the new PDF is complete. A failed
// copy or invalidated menu drops only the temporary file.
fn prepare(source: &Path, dest: &Path, version: Version) -> Result<Option<NamedTempFile>> {
    anyhow::ensure!(stamp(source) == Some(version.file), "编译结果已变化");
    if storage::same(source, dest) {
        return Ok(None);
    }
    let mut input = fs::File::open(source)?;
    let mut tmp = NamedTempFile::new_in(dest.parent().context("无效的导出路径")?)?;
    let size = io::copy(&mut input, &mut tmp)?;
    tmp.as_file().sync_all()?;
    anyhow::ensure!(
        size == version.file.0 && stamp(source) == Some(version.file),
        "编译结果已变化"
    );
    Ok(Some(tmp))
}

impl Workspace {
    pub(crate) fn choose_export(
        &mut self,
        i: usize,
        version: Version,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(i) else { return };
        let entry = tab.doc.path.clone();
        let name = entry.with_extension("pdf");
        let relative = entry
            .strip_prefix(&self.project.root)
            .unwrap_or(&entry)
            .display()
            .to_string();
        if tab.export_version() != Some(version) {
            self.message = format!("请重新选择 {relative} 的编译结果。");
            cx.notify();
            return;
        }
        let (source, lease) = tab.pdf.as_ref().unwrap().export_source();
        let suffix = note(Some(version));
        let dialog = FileDialog::new()
            .set_parent(w)
            .set_title(format!("导出 PDF · {relative}{suffix}"))
            .set_directory(&self.project.root)
            .add_filter("PDF 文档", &["pdf"])
            .set_file_name(name.file_name().unwrap().to_string_lossy());
        cx.spawn_in(w, async move |this, cx| {
            let Some(picked) = dialog.save_file().await else {
                return;
            };
            let dest = picked.path().to_owned();
            let valid = |ws: &Self| {
                ws.tabs
                    .get(i)
                    .is_some_and(|t| t.doc.path == entry && t.export_version() == Some(version))
            };
            let stale = format!("编译结果已变化，未导出 {relative}。");
            if !this
                .update(cx, |ws, cx| {
                    if valid(ws) {
                        return true;
                    }
                    ws.message = stale.clone();
                    cx.notify();
                    false
                })
                .unwrap_or(false)
            {
                return;
            }
            let out = dest.clone();
            let copy = cx
                .background_spawn(async move {
                    let _lease = lease;
                    prepare(&source, &out, version)
                })
                .await;
            let _ = this.update(cx, |ws, cx| {
                ws.message = if !valid(ws) {
                    stale
                } else {
                    match copy.and_then(|tmp| {
                        if let Some(file) = tmp {
                            storage::persist(file, &dest)
                        } else {
                            Ok(())
                        }
                    }) {
                        Ok(()) => format!("已导出 {relative} 的 PDF{suffix}：{}", dest.display()),
                        Err(err) => format!("导出 PDF 失败。{err:#}"),
                    }
                };
                cx.notify()
            });
        })
        .detach()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn only_publish_the_selected_result() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("原件.pdf");
        let dest = dir.path().join("目标.pdf");
        fs::write(&source, b"first")?;
        fs::write(&dest, b"mine")?;
        let selected = Version {
            generation: 73,
            previous: false,
            file: stamp(&source).unwrap(),
        };
        assert_eq!(label(Some(selected)), "导出 PDF…");
        assert_eq!(
            entry_label(
                "甲/main.tex",
                Some(Version {
                    previous: true,
                    ..selected
                })
            ),
            "甲/main.tex（上次成功版本）…"
        );
        assert_eq!(entry_label("乙/main.tex", None), "乙/main.tex（无 PDF）");
        assert!(prepare(&source, &source, selected)?.is_none());
        let staged = prepare(&source, &dest, selected)?.unwrap();
        assert_eq!(fs::read(&dest)?, b"mine");
        drop(staged);
        assert_eq!(fs::read(&dest)?, b"mine");
        storage::persist(prepare(&source, &dest, selected)?.unwrap(), &dest)?;
        fs::write(&source, b"second")?;
        assert!(prepare(&source, &dest, selected).is_err());
        assert_eq!(fs::read(&dest)?, b"first");
        Ok(())
    }
}
