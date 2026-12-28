use super::*;
use gpui_component::{
    WindowExt,
    dialog::DialogButtonProps,
    input::{Input, InputState},
};
use std::os::windows::ffi::OsStrExt;

fn destination(root: &Path, old: &Path, name: &str) -> Result<PathBuf> {
    let device = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || matches!(
            device.as_bytes(),
            [b'C', b'O', b'M', b'1'..=b'9'] | [b'L', b'P', b'T', b'1'..=b'9']
        );
    anyhow::ensure!(
        !name.is_empty()
            && name == name.trim()
            && !reserved
            && !name.ends_with('.')
            && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
            && !name.chars().any(char::is_control),
        "请输入有效的文件名，不包含路径分隔符或 Windows 保留名称。"
    );
    anyhow::ensure!(
        old.is_file() && latex::safe(root, old),
        "文件已不存在或不属于当前目录。"
    );
    let next = old.with_file_name(name);
    anyhow::ensure!(
        storage::same(old, &next) || !next.try_exists()?,
        "同名文件或文件夹已存在。"
    );
    Ok(next)
}
// MoveFileW refuses to overwrite a destination created after validation.
fn move_file(old: &Path, new: &Path) -> Result<()> {
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let before = wide(old);
    let after = wide(new);
    // Both pointers refer to terminated UTF-16 buffers for the duration of the call.
    if unsafe {
        windows_sys::Win32::Storage::FileSystem::MoveFileW(before.as_ptr(), after.as_ptr())
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}
impl Workspace {
    pub fn rename_prompt(&mut self, path: PathBuf, w: &mut Window, cx: &mut Context<Self>) {
        let old = path.file_name().unwrap().to_string_lossy().into_owned();
        let n = path.file_stem().unwrap_or_default().to_string_lossy().len();
        let input = cx.new(|cx| InputState::new(w, cx).default_value(old));
        let focus = input.clone();
        let view = cx.weak_entity();
        let error = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
        let color = self.p.error;
        w.open_alert_dialog(cx, move |d, _, _| {
            let field = input.clone();
            let error = error.clone();
            let text = error.borrow().clone();
            let path = path.clone();
            let view = view.clone();
            d.title("重命名")
                .width(px(380.))
                .confirm()
                .button_props(
                    DialogButtonProps::default()
                        .ok_text("确定")
                        .cancel_text("取消"),
                )
                .child(Input::new(&input).aria_label("文件名"))
                .when(!text.is_empty(), |d| {
                    d.child(div().text_color(color).child(text))
                })
                .on_ok(move |_, w, cx| {
                    let name = field.read(cx).value().to_string();
                    match view.update(cx, |this, cx| this.rename_file(&path, &name, w, cx)) {
                        Ok(Err(e)) => {
                            *error.borrow_mut() = format!("{e:#}");
                            w.refresh();
                            false
                        }
                        _ => true,
                    }
                })
        });
        w.on_next_frame(move |w, cx| {
            focus.update(cx, |e, cx| {
                e.focus(w, cx);
                e.set_selected_range(0..n, cx)
            })
        })
    }
    fn rename_file(
        &mut self,
        old: &Path,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let root = &self.project.root;
        let next = destination(root, old, name)?;
        if old == next {
            return Ok(());
        }
        let idx = self
            .tabs
            .iter()
            .position(|t| storage::same(&t.doc.path, old));
        if let Some(i) = idx {
            anyhow::ensure!(
                !self.tabs[i].is_entry() || storage::tex(&next),
                "主文件须保留 TeX 格式。"
            );
            anyhow::ensure!(
                i != 0 || !storage::markdown(old) || storage::markdown(&next),
                "Markdown 主文件使用 .md 或 .markdown。"
            );
        }
        anyhow::ensure!(
            !self
                .tabs
                .iter()
                .enumerate()
                .any(|(j, t)| Some(j) != idx && storage::same(&t.doc.path, &next)),
            "目标名称已有打开的文档。"
        );
        move_file(old, &next)?;
        self.project.index.dirty = true;
        self.stop_build();
        if let Some(i) = idx {
            let t = &mut self.tabs[i];
            t.doc.path = next.clone();
            t.editor.update(cx, |e, cx| {
                syntax::install(e, &next, &self.settings.theme_id, cx)
            });
            t.revision += 1;
            t.failed = t.pdf.is_some();
        }
        let mut priority_changed = false;
        for p in &mut self.project.priority {
            if storage::same(&self.project.root.join(&*p), old) {
                p.set_file_name(name);
                priority_changed = true;
            }
        }
        for t in &mut self.tabs {
            if t.is_entry() {
                t.inputs = Some(latex::Inputs::scan(
                    &self.project.root,
                    &t.doc.path,
                    &t.doc.text,
                ))
            }
        }
        self.message = format!("已重命名：{name}");
        if priority_changed
            && let Err(e) = project::priority::save(&self.project.root, &self.project.priority)
        {
            self.message.push_str(&format!(" · 优先显示暂未保存 {e:#}"))
        }
        if self
            .settings
            .recent_projects
            .iter()
            .any(|p| storage::same(p, old))
            && let Err(e) = self.settings(|s| {
                for p in &mut s.recent_projects {
                    if storage::same(p, old) {
                        *p = next.clone()
                    }
                }
            })
        {
            self.message.push_str(&format!(" · 最近记录未保存 {e:#}"))
        }
        if let Err(e) = self.save_layout(cx) {
            self.message.push_str(&format!(" · 布局未保存 {e:#}"))
        }
        self.scan_directory(cx);
        for i in 0..self.tabs.len() {
            if self.tabs[i].dirty {
                self.live(i, w, cx)
            }
        }
        cx.notify();
        Ok(())
    }
}
#[::core::prelude::v1::test]
fn rename_rejects_conflicts_and_bad_names() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let old = root.join("first.tex");
    std::fs::write(&old, "original").unwrap();
    for bad in ["COM1.tex", "PRN", "../test.tex", "a:b", "  .txt", "a.", ""] {
        assert!(destination(root, &old, bad).is_err())
    }
    let next = destination(root, &old, "章节.tex").unwrap();
    std::fs::write(&next, "taken").unwrap();
    assert!(move_file(&old, &next).is_err());
    assert_eq!(std::fs::read_to_string(&next).unwrap(), "taken");
    assert_eq!(std::fs::read_to_string(&old).unwrap(), "original")
}
