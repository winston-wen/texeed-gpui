//! The lifetime of a version table is exactly one Responses exchange. A path
//! seen in chat history gives the model no write capability on a later turn.
use super::*;
use anyhow::{Context as _, ensure};
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};
mod files;
pub(super) use files::mention_catalog;
mod shell;
mod write;

static DEFINITIONS: LazyLock<Vec<Value>> =
    LazyLock::new(|| serde_json::from_str(include_str!("tools.json")).unwrap());
fn read_only(name: &str) -> bool {
    matches!(
        name,
        "list_files" | "list_directory" | "read_source" | "search_source"
    )
}
pub(super) fn is_tool(name: &str) -> bool {
    DEFINITIONS.iter().any(|d| d["name"] == name)
}
pub(super) fn extend(payload: &mut Value, access: u64) {
    let Some(tools) = payload["tools"].as_array_mut() else {
        return;
    };
    tools.extend(
        DEFINITIONS
            .iter()
            .filter(|d| {
                let n = text(&d["name"]);
                access < 2 || read_only(n)
            })
            .cloned(),
    );
}

pub(super) fn instructions(access: u64, waiting: bool, branch: bool, resume: bool) -> String {
    macro_rules! part {
        ($name:literal) => {
            include_str!(concat!("../../../../prompts/", $name, ".md")).trim_end()
        };
    }
    let policy = match access {
        0 => part!("platform/WindowsFullAccess"),
        1 => part!("platform/WindowsConfirmCommands"),
        _ => part!("platform/WindowsReadOnly"),
    };
    let mut result = [
        part!("common/WorkspaceTask"),
        part!("common/ProjectDiscovery"),
        part!("platform/WindowsCommandAndDecision"),
        part!("common/PreciseEditing"),
        part!("common/VerificationAndData"),
        policy,
    ]
    .join("\n\n");
    result.push('\n');
    for p in [
        part!("common/Presentation"),
        part!("common/EquationReferences"),
        part!("common/ColumnsAndMath"),
        part!("platform/WindowsMath"),
    ] {
        result.push_str(p)
    }
    for p in [
        part!("common/Headings"),
        part!("common/Exercises"),
        if waiting {
            part!("common/PresentQuestion")
        } else {
            part!("common/WaitForInput")
        },
    ] {
        result.push('\n');
        result.push_str(p)
    }
    if resume {
        result.push('\n');
        result.push_str(part!("common/Resume"))
    }
    if branch {
        result.push('\n');
        result.push_str(part!("common/FollowUp"))
    }
    result
}

pub(super) struct Runner {
    i: usize,
    token: String,
    root: PathBuf,
    initial: u64,
    versions: HashMap<String, Version>,
    backup: String,
    needs_compile: bool,
    needs_save: bool,
    can_compile: bool,
    reminded: bool,
}
struct Version {
    hash: String,
    written: bool,
}
fn current(ws: &Workspace, path: &Path, cx: &App) -> Option<String> {
    ws.tabs
        .iter()
        .find(|t| storage::same(path, &t.doc.path))
        .map(|t| t.editor.read(cx).value().to_string())
}
fn snapshot(ws: &Workspace, include: bool, cx: &App) -> files::Snapshot {
    let root = ws.project.root.clone();
    let mut live = std::collections::BTreeMap::new();
    for t in &ws.tabs {
        let Ok(p) = t.doc.path.strip_prefix(&root) else {
            continue;
        };
        let Ok(name) = files::relative(&p.to_string_lossy(), true) else {
            continue;
        };
        let s = if include {
            t.editor.read(cx).value().to_string()
        } else {
            String::new()
        };
        live.insert(name.to_lowercase(), (name, s));
    }
    let main = ws
        .tabs
        .get(ws.primary_entry().unwrap_or(0))
        .and_then(|t| t.doc.path.strip_prefix(&root).ok())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let kind = if storage::markdown(Path::new(&main)) {
        "Markdown"
    } else {
        engine::LABELS
            .get(ws.settings.engine)
            .copied()
            .unwrap_or("自动选择")
    };
    files::Snapshot {
        root,
        main: format!("{main} · {kind}"),
        live,
    }
}
impl Runner {
    pub(super) fn new(ws: &Workspace, i: usize, token: &str) -> Result<Self> {
        let mut runner = Self {
            i,
            token: token.to_owned(),
            root: ws.project.root.clone(),
            initial: 0,
            versions: HashMap::new(),
            backup: uid(),
            needs_compile: false,
            needs_save: false,
            can_compile: ws.primary_entry().is_some(),
            reminded: false,
        };
        runner.initial = runner.access(ws)?;
        Ok(runner)
    }
    pub(super) fn reminder(&mut self) -> Option<&'static str> {
        if self.reminded {
            return None;
        }
        let prompt = if self.needs_save {
            include_str!("../../../../prompts/tasks/MarkdownReminder.md")
        } else if self.can_compile && self.needs_compile {
            include_str!("../../../../prompts/tasks/CompilationReminder.md")
        } else {
            return None;
        };
        self.reminded = true;
        Some(prompt.trim_end())
    }
    pub(super) fn access(&self, ws: &Workspace) -> Result<u64> {
        ensure!(
            ws.project.root == self.root
                && ws
                    .ai
                    .chats
                    .get(&self.i)
                    .and_then(|c| c.pending.as_ref())
                    .is_some_and(|(_, t)| t == &self.token),
            "当前项目或任务已切换。"
        );
        let b = ws.ai.book.as_ref().context("已关闭项目")?;
        Ok(self.initial.max(revision::runner::permission(b, self.i)))
    }
    fn writable(&self, ws: &Workspace) -> Result<()> {
        ensure!(self.access(ws)? < 2, "当前会话只读。");
        ensure!(ws.ai.shell.is_none(), "当前项目已有命令正在执行。");
        Ok(())
    }
    async fn content(
        &self,
        name: &str,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let path = self.root.join(name);
        let check =
            |ws: &mut Workspace, _: &mut Window, cx: &mut Context<Workspace>| -> Result<_> {
                self.access(ws)?;
                Ok(current(ws, &path, cx))
            };
        if let Some(s) = owner.update_in(cx, check)?? {
            return Ok(s);
        }
        let root = self.root.clone();
        let file = name.to_string();
        let data = cx
            .background_spawn(async move { files::read(&root, &file) })
            .await;
        if let Some(s) = owner.update_in(cx, check)?? {
            return Ok(s);
        }
        data
    }
    pub(super) async fn call(
        &mut self,
        tool: &str,
        raw: &str,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let args: Value = serde_json::from_str(raw)?;
        let label = match tool {
            "shell" => "正在检查命令权限…",
            "list_files" | "list_directory" => "正在检查项目…",
            "search_source" => "正在检索源码…",
            "read_source" => "正在读取源码…",
            "replace_source" => "正在修改源码…",
            "create_source" => "正在创建文件…",
            "save_project" => "正在保存项目…",
            "compile_project" => "正在编译并检查结果…",
            _ => anyhow::bail!("当前工具不可用。"),
        };
        owner.update_in(cx, |ws, _, cx| -> Result<()> {
            if read_only(tool) {
                self.access(ws)?;
            } else {
                self.writable(ws)?
            }
            ws.ai.chats.get_mut(&self.i).unwrap().status = label.into();
            cx.notify();
            Ok(())
        })??;
        let md = storage::markdown(Path::new(text(&args["file"])));
        let result = match tool {
            "shell" => self.shell(args, owner, cx).await,
            "list_files" | "list_directory" | "search_source" => {
                let search = tool == "search_source";
                let compact = tool == "list_files";
                let view = owner.update_in(cx, |ws, _, cx| snapshot(ws, search, cx))?;
                cx.background_spawn(async move {
                    if search {
                        view.search(text(&args["query"]))
                    } else {
                        view.list(compact, &args)
                    }
                })
                .await
            }
            "read_source" => {
                let name = files::relative(text(&args["file"]), true)?;
                let data = self.content(&name, owner, cx).await?;
                let hash = marks::revision(&data);
                let result = files::lines(&name, &data, &hash, &args)?;
                let key = name.to_lowercase();
                if self.versions.get(&key).is_none_or(|v| v.hash != hash) {
                    self.versions.insert(
                        key,
                        Version {
                            hash,
                            written: false,
                        },
                    );
                }
                Ok(result)
            }
            "replace_source" => self.replace(args, owner, cx).await,
            "create_source" => self.create(args, owner, cx).await,
            "save_project" | "compile_project" => {
                self.save(tool == "compile_project", &args, owner, cx).await
            }
            _ => anyhow::bail!("无法处理该项目操作。"),
        };
        if tool == "compile_project" {
            self.needs_compile = false;
        }
        if let Ok(msg) = &result {
            if matches!(tool, "create_source" | "replace_source")
                && (msg.starts_with("已创建") || msg.starts_with("已修改"))
            {
                if md {
                    self.needs_save = true
                } else {
                    self.needs_compile = true
                }
                self.reminded = false;
            }
            if tool == "save_project" {
                self.needs_save = false
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn relative_project_paths_and_hidden_build_metadata() {
        for s in [
            "AUX.tex",
            "NUL.txt",
            "lib//folder",
            "sub/.",
            ".git/config",
            "../outside.tex",
            "\\server\\file",
            "C:\\tmp",
            "file.tex:secret",
            "a/abc.",
            "logs/.vscode/tasks.json",
            ".vscode/build/check.ps1",
            ".vscode/profile.json",
        ] {
            assert!(files::relative(s, true).is_err(), "{s}")
        }
        for name in [
            ".latexmkrc",
            ".vscode/settings.json",
            ".vscode/build-docs.ps1",
        ] {
            assert!(files::relative(name, true).is_ok());
            assert!(files::relative(name, false).is_err());
        }
    }
    #[::core::prelude::v1::test]
    fn directory_depth_and_live_buffers_override_disk() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        for folder in ["notes", ".vscode", "build"] {
            std::fs::create_dir(root.join(folder))?
        }
        for path in [
            "a.md",
            ".hidden.txt",
            "notes/text.md",
            ".vscode/tasks.json",
            "build/cache.md",
            "generated.log",
        ] {
            std::fs::write(root.join(path), "test on disk")?
        }
        let mut view = files::Snapshot {
            root: root.to_path_buf(),
            ..Default::default()
        };
        view.live
            .insert("a.md".into(), ("a.md".into(), "unique edited draft".into()));
        let search = view.search("test on disk")?;
        assert!(!search.contains("a.md"));
        assert!(search.contains("notes/text.md:1:"));
        assert!(search.contains(".vscode/tasks.json:1:"));
        assert!(view.search("UNIQUE")?.contains("a.md:1:"));
        let list = view.list(true, &Value::Null)?;
        for s in ["cache", "generated", ".hidden"] {
            assert!(!list.contains(s))
        }
        assert!(
            !view
                .list(false, &json!({"path":".","depth":1}))?
                .contains("notes/text.md")
        );
        let junction = root.join("linked");
        let outside = tempfile::tempdir()?;
        std::fs::write(outside.path().join("secret.md"), "private")?;
        if std::os::windows::fs::symlink_dir(outside.path(), &junction).is_ok() {
            assert!(files::read(root, "linked/secret.md").is_err());
            assert!(!view.list(true, &Value::Null)?.contains("linked"));
        }
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn permission_limits_advertised_tools() {
        for access in [0, 1, 2] {
            let mut payload = json!({"tools":[],"instructions":"begin"});
            extend(&mut payload, access);
            for d in DEFINITIONS.iter() {
                let name = text(&d["name"]);
                assert_eq!(
                    array(&payload["tools"]).contains(d),
                    access != 2 || read_only(name)
                );
            }
        }
    }
}
