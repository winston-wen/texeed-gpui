use super::*;
use std::{fs, io::Write as _, ops::Range, time::Duration};

struct Replacement {
    range: Range<usize>,
    insert: String,
    updated: String,
}
fn prepare(source: &str, args: &Value) -> Result<Option<Replacement>> {
    let old = args["old_text"]
        .as_str()
        .context("缺少定位原文。")?
        .replace("\r\n", "\n");
    let insert = args["new_text"]
        .as_str()
        .context("缺少替换内容。")?
        .replace("\r\n", "\n");
    ensure!(
        !old.is_empty()
            && old.encode_utf16().count() + insert.encode_utf16().count() <= 160000
            && !insert.contains('\0'),
        "请提供非空定位原文，替换总计最多 16 万字符。"
    );
    let Some(offset) = source
        .find(&old)
        .filter(|&start| source.rfind(&old) == Some(start))
    else {
        anyhow::bail!("定位原文必须准确匹配且只出现一次，请扩大上下文后重试。")
    };
    if old == insert {
        return Ok(None);
    }
    let range = offset..offset + old.len();
    let mut updated = source.to_string();
    updated.replace_range(range.clone(), &insert);
    ensure!(updated.len() <= 8 * 1024 * 1024, "修改后的文稿超过 8 MB。");
    Ok(Some(Replacement {
        range,
        insert,
        updated,
    }))
}

fn check_markdown(old: &str, next: &str) -> Result<()> {
    use math::notation::{scan, unclosed};
    ensure!(
        crate::markdown::open_fences(next) <= crate::markdown::open_fences(old),
        "新增的代码围栏未闭合，请在代码结束处补齐对应围栏。"
    );
    ensure!(
        !unclosed(next) || unclosed(old),
        "Markdown 数学定界符未闭合，请修正格式。"
    );
    let mut before = scan(std::iter::once(old))
        .into_iter()
        .filter_map(|t| t.formula)
        .collect::<std::collections::HashSet<_>>();
    let mut changed = scan(std::iter::once(next))
        .into_iter()
        .filter_map(|t| t.formula)
        .filter(|f| before.insert(f.clone()))
        .take(257)
        .collect::<Vec<_>>();
    ensure!(
        changed.len() <= 256,
        "本次更改的公式超过 256 个，无法一次校对。"
    );
    while let Some(f) = changed.pop() {
        let mut batch = vec![f];
        while batch.len() < 24
            && changed
                .last()
                .is_some_and(|x| x.format() == batch[0].format())
        {
            batch.push(changed.pop().unwrap())
        }
        math::compile(&batch).context("Markdown 新公式未通过 TeX 校验，未写入。")?;
    }
    Ok(())
}
fn backup(folder: &Path, path: &Path, s: &str, hash: &str) -> Result<()> {
    fs::create_dir_all(folder)?;
    let key = &marks::revision(&path.to_string_lossy())[..12];
    let name = format!(
        "{key}-{}",
        path.file_name().context("文件名无效")?.to_string_lossy()
    );
    storage::replace(&folder.join(&name), s.as_bytes())?;
    storage::replace(
        &folder.join(format!("{name}.json")),
        &serde_json::to_vec(&json!({"OriginalPath":path,"SourceSHA256":hash}))?,
    )
}
fn retain(
    ws: &mut Workspace,
    path: &Path,
    w: &mut Window,
    cx: &mut Context<Workspace>,
) -> Result<usize> {
    let i = ws.load_source(path, w, cx)?;
    let key = Key::Source(i);
    if ws.layout.owner(key).is_none() {
        let focus = ws.layout.focused;
        let other = ws
            .layout
            .root
            .as_ref()
            .and_then(|r| r.find(&|g| g.keys.iter().any(|k| matches!(k, Key::Source(_)))))
            .map(|(_, g)| g.active);
        ws.layout.open(key);
        if let Some(k) = other {
            ws.layout.select(k)
        }
        if let Some(k) = focus {
            ws.layout.select(k)
        }
    }
    Ok(i)
}
fn publish(root: &Path, relative: &str, s: &str) -> Result<()> {
    let path = root.join(files::relative(relative, false)?);
    let mut current = root.to_path_buf();
    let mut parents = vec![attachments::checked(root, true)?];
    for part in Path::new(relative)
        .parent()
        .context("文件路径无效")?
        .components()
    {
        current.push(part);
        if !current.try_exists()? {
            fs::create_dir(&current)?
        }
        parents.push(attachments::checked(&current, true)?);
    }
    let mut tmp = tempfile::NamedTempFile::new_in(current)?;
    tmp.write_all(s.as_bytes())?;
    tmp.as_file_mut().sync_all()?;
    tmp.persist_noclobber(path)
        .context("创建失败，不覆盖已有文件。")?;
    Ok(())
}
impl Runner {
    fn authorize(&mut self, key: &str, hash: &str, args: &Value) -> Result<bool> {
        let Some(version) = self.versions.get(key).filter(|v| v.hash == hash) else {
            self.versions.remove(key);
            anyhow::bail!("源码已改变或尚未读取，请重新 read_source 后修改；未覆盖当前编辑。")
        };
        ensure!(
            version.written || args["expected_sha256"] == hash,
            "首次修改请使用 read_source 返回的当前 SHA256。"
        );
        Ok(version.written)
    }
    pub(super) async fn replace(
        &mut self,
        args: Value,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let name = files::relative(text(&args["file"]), false)?;
        let path = self.root.join(&name);
        let md = storage::markdown(&path);
        let data = self.content(&name, owner, cx).await?;
        let key = name.to_lowercase();
        let hash = marks::revision(&data);
        let written = self.authorize(&key, &hash, &args)?;
        let Some(change) = prepare(&data, &args)? else {
            return Ok("内容相同，无需修改。".into());
        };
        owner.update_in(cx, |ws, _, cx| -> Result<()> {
            self.writable(ws)?;
            let open = ws.tabs.iter().find(|t| storage::same(&t.doc.path, &path));
            ensure!(
                files::source(&path) || md && open.is_some(),
                "构建脚本和项目资料仅可读取。"
            );
            if let Some(t) = open.filter(|_| md) {
                ensure!(
                    !t.editor.read(cx).presentation().is_readonly(),
                    "文稿正在写入，请重新读取后再修改。"
                );
                t.editor.update(cx, |e, cx| e.set_readonly(true, cx));
                ws.ai.chats.get_mut(&self.i).unwrap().writing = Some(t.editor.clone());
                cx.notify()
            }
            Ok(())
        })??;
        let dir = storage::home().join("ai/backups").join(&self.backup);
        let target = path.clone();
        let checked = cx
            .background_spawn(async move {
                if md {
                    check_markdown(&data, &change.updated)?
                }
                if !written {
                    backup(&dir, &target, &data, &hash)?
                }
                Ok::<_, anyhow::Error>((data, change))
            })
            .await;
        let result = owner.update_in(cx, |ws, w, cx| -> Result<String> {
            self.access(ws)?;
            if let Some(e) = ws.ai.chats.get_mut(&self.i).unwrap().writing.take() {
                e.update(cx, |e, cx| e.set_readonly(false, cx));
                cx.notify();
            }
            self.writable(ws)?;
            let (data, change) = checked?;
            let i = retain(ws, &path, w, cx)?;
            let t = &mut ws.tabs[i];
            ensure!(
                t.editor.read(cx).value().as_ref() == data,
                "保存备份期间源码发生变化，请重新读取。"
            );
            t.sequence.stop(&t.editor, cx);
            t.editor.update(cx, |e, cx| {
                e.end_undo_group();
                e.replace_ranges([(change.range, change.insert)], w, cx);
                e.end_undo_group()
            });
            ensure!(
                t.editor.read(cx).value().as_ref() == change.updated,
                "编辑状态已改变，请重新读取。"
            );
            t.dirty = change.updated != t.doc.text;
            cx.notify();
            Ok(marks::revision(&change.updated))
        })??;
        self.versions.insert(
            key,
            Version {
                hash: result.clone(),
                written: true,
            },
        );
        Ok(format!(
            "已修改 {name}（编辑器可撤销，备份 {}）\nSHA256={result}\n尚需保存或编译以验证修改。",
            self.backup
        ))
    }
    pub(super) async fn create(
        &mut self,
        args: Value,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let name = files::relative(text(&args["file"]), false)?;
        let path = self.root.join(&name);
        ensure!(
            path.extension()
                .is_some_and(|e| ["tex", "bib", "sty", "cls"]
                    .iter()
                    .any(|x| e.eq_ignore_ascii_case(x))),
            "仅支持新建 TeX、BibTeX 和本地样式源码。"
        );
        let s = args["content"].as_str().context("缺少内容。")?;
        ensure!(
            !s.contains('\0') && s.encode_utf16().count() <= 80000,
            "新建文件最多 8 万字符。"
        );
        owner.update_in(cx, |ws, w, cx| -> Result<()> {
            self.writable(ws)?;
            ensure!(current(ws, &path, cx).is_none(), "编辑器中已有同名文件。");
            publish(&self.root, &name, s)?;
            retain(ws, &path, w, cx)?;
            ws.scan_directory(cx);
            cx.notify();
            Ok(())
        })??;
        let hash = marks::revision(&s.replace("\r\n", "\n"));
        self.versions.insert(
            name.to_lowercase(),
            Version {
                hash: hash.clone(),
                written: true,
            },
        );
        Ok(format!("已创建 {name}。\nSHA256={hash}"))
    }
    pub(super) async fn save(
        &self,
        compile: bool,
        args: &Value,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        while owner.update_in(cx, |ws, _, _| -> Result<_> {
            self.writable(ws)?;
            Ok(ws.building.is_some())
        })?? {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await;
        }
        let task = owner.update_in(cx, |ws, w, cx| -> Result<_> {
            self.writable(ws)?;
            let target = if compile {
                let main = ws
                    .primary_entry()
                    .context("当前项目没有 TeX 主文件，请用 save_project 保存。")?;
                let name = text(&args["entry_file"]);
                let i = if name.is_empty() {
                    main
                } else {
                    let path = self.root.join(files::relative(name, false)?);
                    ensure!(storage::tex(&path), "请指定现有 .tex 文件。");
                    let i = retain(ws, &path, w, cx)?;
                    if !ws.tabs[i].is_entry() {
                        let active = ws.project.active_entry;
                        ws.promote(i);
                        ws.project.active_entry = active;
                    }
                    i
                };
                Some((i, main))
            } else {
                None
            };
            ws.save_sources(SaveScope::All, cx)?;
            w.set_window_title(&ws.caption());
            cx.notify();
            let Some((i, main)) = target else {
                return Ok(None);
            };
            ws.queue_build(i, w, cx)?;
            let (tx, rx) = futures_channel::oneshot::channel();
            let build = ws.building.as_mut().context("编译未执行。")?;
            build.completion = Some(tx);
            Ok(Some((i, main, build.revision, rx)))
        })??;
        let Some((i, main, revision, rx)) = task else {
            return Ok("已保存项目修改。".to_string());
        };
        rx.await.context("本次编译已取消。")?;
        owner.update_in(cx,|ws,_,_|->Result<_>{
            self.access(ws)?;
            let tab=&ws.tabs[i];
            let name=tab.doc.path.strip_prefix(&self.root)?.display();
            let default=ws.tabs[main].doc.path.strip_prefix(&self.root)?.display();
            let result=if revision!=tab.revision{"编译结果已过期。"}else if tab.failed{"编译失败，请根据诊断修复。"}else{"编译成功，PDF 预览已更新。"};
            let log=tab.log.chars().collect::<Vec<_>>();
            let output=if log.len()>16000{format!("{}\n[中间日志省略]\n{}",log[..4000].iter().collect::<String>(),log[log.len()-12000..].iter().collect::<String>())}else{tab.log.clone()};
            Ok(format!("{result} 本次仅验证入口 {name}，默认入口 {default}。\n以下仅为本次编译输出。\n{output}"))
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn protect_markdown_before_any_write() {
        assert!(
            check_markdown("", "~~~rust\n$ab")
                .unwrap_err()
                .to_string()
                .contains("代码围栏")
        );
        assert!(check_markdown("", "~~~rust\n$ab\n~~~").is_ok());
        assert!(check_markdown("~~~rust", "~~~rust\n内容").is_ok());
        assert!(check_markdown("", "~~~rust\n~~~js\n~~~").is_err());
        assert!(check_markdown("$bad$", "$bad$ ".repeat(300).as_str()).is_ok());
        let many = (0..257).map(|i| format!("$x{i}$ ")).collect::<String>();
        assert!(
            check_markdown("", &many)
                .unwrap_err()
                .to_string()
                .contains("256")
        );
    }
    #[::core::prelude::v1::test]
    fn reject_overlapping_matches_and_invalid_hash() -> Result<()> {
        assert!(prepare("aaa", &json!({"old_text":"aa","new_text":"b"})).is_err());
        let edit = prepare(
            "和\n式",
            &json!({"old_text":"和\r\n式","new_text":"行\r\n内"}),
        )?
        .unwrap();
        assert_eq!(edit.updated, "行\n内");
        let mut runner = Runner {
            i: 0,
            token: "test".into(),
            root: ".".into(),
            initial: 0,
            versions: HashMap::new(),
            backup: uid(),
            needs_compile: false,
            needs_save: false,
            can_compile: true,
            reminded: false,
        };
        runner.versions.insert(
            "doc".into(),
            Version {
                hash: "before".into(),
                written: true,
            },
        );
        assert!(
            runner
                .authorize("doc", "after", &json!({"expected_sha256":"after"}))
                .is_err()
        );
        assert!(runner.versions.is_empty());
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn creation_never_overwrites_existing_files() -> Result<()> {
        let d = tempfile::tempdir()?;
        publish(d.path(), "notes/新建.tex", "first")?;
        assert!(publish(d.path(), "notes/新建.tex", "changed").is_err());
        assert_eq!(
            std::fs::read_to_string(d.path().join("notes/新建.tex"))?,
            "first"
        );
        Ok(())
    }
}
