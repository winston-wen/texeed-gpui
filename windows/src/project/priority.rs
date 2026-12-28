use super::*;
use gpui_component::{scroll::ScrollableElement, tooltip::Tooltip};
use serde_json::{Value, json};

fn config(root: &Path) -> Result<Option<Value>> {
    let path = storage::project_file(root, "explorer.json")?;
    if !path.try_exists()? {
        return Ok(None);
    }
    anyhow::ensure!(path.metadata()?.len() <= 1024 * 1024, "优先显示配置过大。");
    let bytes = fs::read(path)?;
    let data: Value =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
    anyhow::ensure!(
        data.is_object()
            && data.get("PriorityFiles").is_none_or(|items| items
                .as_array()
                .is_some_and(|a| a.iter().all(Value::is_string))),
        "无法识别优先显示配置。"
    );
    Ok(Some(data))
}

fn relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)))
}
pub fn load(root: &Path) -> Result<Option<Vec<PathBuf>>> {
    let Some(mut data) = config(root)? else {
        return Ok(None);
    };
    let mut result = vec![];
    let mut seen = HashSet::new();
    if let Some(v) = data.get_mut("PriorityFiles") {
        for p in serde_json::from_value::<Vec<PathBuf>>(v.take())? {
            if relative(&p) && seen.insert(p.to_string_lossy().to_lowercase()) {
                result.push(p)
            }
        }
    }
    Ok(Some(result))
}
pub fn save(root: &Path, items: &[PathBuf]) -> Result<()> {
    let mut data = config(root)?.unwrap_or_else(|| json!({}));
    anyhow::ensure!(
        items.iter().all(|p| relative(p)),
        "优先显示列表中包含无效路径。"
    );
    data["PriorityFiles"] = json!(items);
    let bytes = serde_json::to_vec_pretty(&data)?;
    anyhow::ensure!(bytes.len() <= 1024 * 1024, "优先显示配置过大。");
    let dest = storage::project_file(root, "explorer.json")?;
    fs::create_dir_all(dest.parent().unwrap())?;
    storage::replace(&dest, &bytes)
}

#[derive(Clone)]
pub(super) struct Link(pub PathBuf, pub Palette, pub Point<Pixels>);
impl Render for Link {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .left(self.2.x + px(16.))
            .top(self.2.y + px(16.))
            .flex()
            .gap_2()
            .items_center()
            .max_w(px(260.))
            .px_2()
            .py_1()
            .text_color(self.1.ink)
            .text_size(px(13.))
            .rounded_sm()
            .bg(self.1.raised)
            .border_1()
            .border_color(self.1.line)
            .child(editor::icon(IconName::FileText))
            .child(
                div().truncate().child(
                    self.0
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                ),
            )
    }
}
impl Workspace {
    fn set_priority(&mut self, paths: &[PathBuf], add: bool, cx: &mut Context<Self>) -> Result<()> {
        let project = &mut self.project;
        let mut next = project.priority.clone();
        for path in paths {
            let Ok(rel) = path.strip_prefix(&project.root) else {
                continue;
            };
            if !relative(rel) {
                continue;
            }
            if add {
                if !next.iter().any(|p| storage::same(p, rel))
                    && latex::safe(&project.root, path)
                    && path.is_file()
                {
                    next.push(rel.to_owned())
                }
            } else {
                next.retain(|p| !storage::same(p, rel))
            }
        }
        if next != project.priority {
            save(&project.root, &next)?;
            project.priority = next;
            project.rebuild();
            cx.notify();
            self.save_layout(cx)?;
        }
        Ok(())
    }
    pub fn toggle_priority(&mut self, path: PathBuf, cx: &mut Context<Self>) -> Result<()> {
        let add = !self.project.priority(&path);
        self.set_priority(&[path], add, cx)
    }
    fn drop_priority(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        cx.stop_propagation();
        if let Err(e) = self.set_priority(paths, true, cx) {
            self.message = format!("优先显示暂未保存。{e:#}");
            cx.notify()
        }
    }
    pub(super) fn priority_panel(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = self.p;
        let ids = &self.project.pinned;
        let height = 28. * ids.len().clamp(1, 6) as f32;
        let mut rows = div().id("priority-list").h(px(height)).w_full().flex_none();
        if ids.is_empty() {
            rows = rows.child(
                div()
                    .pl_2()
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .h_full()
                    .child("将文件拖到这里，或右键设为优先显示"),
            )
        } else {
            rows = rows.children(ids.iter().map(|&i| {
                let tip = self.project.files[i]
                    .path
                    .strip_prefix(&self.project.root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                self.file_row(i, true, cx)
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            }))
        }
        div()
            .id("priority-drop")
            .w_full()
            .flex_none()
            .h(px(height + 36.))
            .mb_0()
            .border_b_1()
            .border_color(p.line)
            .rounded_sm()
            .child(
                div()
                    .h(px(28.))
                    .pl_2()
                    .flex()
                    .items_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child("优先显示"),
            )
            .child(if ids.len() > 6 {
                rows.overflow_y_scrollbar().into_any_element()
            } else {
                rows.into_any_element()
            })
            .drag_over::<Link>(move |s, _, _, _| s.bg(p.selected).border_color(p.accent))
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(p.selected).border_color(p.accent))
            .on_drop(
                cx.listener(|ws, d: &Link, _, cx| ws.drop_priority(std::slice::from_ref(&d.0), cx)),
            )
            .on_drop(cx.listener(|ws, d: &ExternalPaths, _, cx| ws.drop_priority(d.paths(), cx)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn reads_project_paths_only_and_keeps_unknown_data() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let path = storage::project_file(root, "explorer.json")?;
        assert!(load(root)?.is_none());
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(
            &path,
            json!({"PriorityFiles":["a.tex","A.tex","../secret","x/n.md",r"C:\other"],"future":3})
                .to_string(),
        )?;
        let items = load(root)?.unwrap();
        assert_eq!(items, vec![PathBuf::from("a.tex"), PathBuf::from("x/n.md")]);
        save(root, &items)?;
        assert_eq!(config(root)?.unwrap()["future"], 3);
        fs::write(&path, "broken")?;
        assert!(save(root, &[]).is_err());
        assert_eq!(fs::read_to_string(path)?, "broken");
        Ok(())
    }
}
