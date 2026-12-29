//! Per-conversation grants expire when the chat closes. Group only the
//! fixed read-only Git forms. All other grants require the identical command.
use super::*;
use std::{
    io::{Read, Write},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

fn grant(dir: &Path, command: &str) -> String {
    static SIMPLE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\Agit (log|status)(?: (?:--oneline|--all|--short|--name-status|--name-only|--stat|--no-pager|-[0-9]+|--max-count=[0-9]+))*\z").unwrap()
    });
    let cmd = command.trim();
    let action = if let Some(m) = SIMPLE.captures(cmd) {
        format!("git-read:{}", &m[1])
    } else {
        format!("exact:{command}")
    };
    format!("{}\n{action}", dir.to_string_lossy().to_uppercase())
}
fn drain(mut pipe: impl Read) -> std::io::Result<String> {
    let mut bytes = vec![];
    pipe.by_ref().take(96000).read_to_end(&mut bytes)?;
    let rest = std::io::copy(&mut pipe, &mut std::io::sink())?;
    let s = String::from_utf8_lossy(&bytes);
    let mut result = String::new();
    let mut units = 0;
    for ch in s.chars() {
        units += ch.len_utf16();
        if units > 24000 {
            break;
        }
        result.push(ch)
    }
    if rest > 0 || units > 24000 {
        result.push_str("\n[输出截断：超过 24000 字符，请缩小查询范围。]")
    }
    Ok(result)
}
fn run(dir: &Path, command: String, timeout: u64, cancel: Arc<AtomicBool>) -> Result<String> {
    let system = PathBuf::from(std::env::var_os("SystemRoot").context("找不到系统目录")?);
    let exe = system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    ensure!(
        exe.is_absolute() && exe.is_file(),
        "找不到 Windows PowerShell。"
    );
    ensure!(!cancel.load(Ordering::Acquire), "已取消。");
    let mut child=Command::new(exe)
        .creation_flags(0x0800_0000)
        .current_dir(dir)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .args(["-NoLogo","-NoProfile","-NonInteractive","-Command",
            "[Console]::InputEncoding = [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false); $OutputEncoding = [Console]::OutputEncoding; $source = [Console]::In.ReadToEnd(); & ([ScriptBlock]::Create($source))"])
        .spawn()?;
    // The process is blocked on stdin until it belongs to our private job.
    let job = typeset::supervise(&child).inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    let mut input = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || drain(stdout));
    let err = thread::spawn(move || drain(stderr));
    let start = Instant::now();
    let stopped = cancel.clone();
    let writer = thread::spawn(move || {
        if stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        input.write_all(command.as_bytes())
    });
    let code = loop {
        if cancel.load(Ordering::Acquire) || start.elapsed() >= Duration::from_secs(timeout) {
            break None;
        }
        if let Some(status) = child.try_wait()? {
            break Some(status.code().unwrap_or(-1));
        }
        thread::sleep(Duration::from_millis(30));
    };
    drop(job);
    let _ = child.wait();
    let sent = writer.join();
    let output = out.join();
    let errors = err.join();
    ensure!(
        !cancel.load(Ordering::Acquire),
        "命令已中止，可能已产生部分改动。"
    );
    let Some(code) = code else {
        return Ok(format!(
            "Shell 超时（{timeout} 秒），已终止命令及子进程，可能已产生部分改动。\n工作目录：{}",
            dir.display()
        ));
    };
    sent.map_err(|_| anyhow::anyhow!("命令传输失败。"))??;
    let output = output.map_err(|_| anyhow::anyhow!("无法读取标准输出。"))??;
    let errors = errors.map_err(|_| anyhow::anyhow!("无法读取错误输出。"))??;
    Ok(format!(
        "Shell 退出码：{code}\n工作目录：{}\n标准输出：\n{output}\n标准错误：\n{errors}",
        dir.display()
    ))
}
impl Runner {
    pub(super) async fn shell(
        &mut self,
        args: Value,
        owner: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<String> {
        let cmd = text(&args["command"]).to_string();
        ensure!(
            !cmd.trim().is_empty() && cmd.encode_utf16().count() <= 100000,
            "Shell 命令应为非空文本，最多 10 万字符。"
        );
        let cwd = text(&args["working_directory"]);
        let dir =
            std::path::absolute(
                self.root
                    .join(if cwd.trim().is_empty() { "." } else { cwd }),
            )?;
        ensure!(dir.is_dir(), "工作目录不存在。");
        let seconds = args["timeout_seconds"].as_i64().unwrap_or(60).clamp(1, 600) as u64;
        let key = grant(&dir, &cmd);
        let rx=owner.update_in(cx,|ws,w,cx|->Result<_>{
            self.writable(ws)?;
            if self.access(ws)?==1 && !ws.ai.chats[&self.i].grants.contains(&key){
                let detail=format!("命令意图：{}\n影响范围：{}\n工作目录：{}\n\n使用当前 Windows 用户的文件、程序和网络权限。允许类似仅在本会话中生效。同目录下的简单 Git 只读查询按类型记住，其他命令要完全相同。",text(&args["intent"]),text(&args["impact"]),dir.display());
                Ok(Some(decision::Question::approval(detail,cmd.clone(),ws.ai.chats.get_mut(&self.i).context("会话已关闭")?,ws.p,w,cx)))
            }else{Ok(None)}
        })??;
        let mut once = false;
        if let Some(rx) = rx {
            let decision = rx.await.context("确认窗口已关闭。")?;
            owner.update_in(cx, |ws, w, cx| -> Result<()> {
                self.access(ws)?;
                if ws.layout.focused == Some(Key::Chat(self.i)) {
                    ws.ai.focus(self.i, w, cx);
                }
                Ok(())
            })??;
            match decision.as_str() {
                "用户选择：允许一次" => once = true,
                "用户选择：允许类似" => {
                    owner.update_in(cx, |ws, _, _| -> Result<()> {
                        self.writable(ws)?;
                        ws.ai
                            .chats
                            .get_mut(&self.i)
                            .unwrap()
                            .grants
                            .insert(key.clone());
                        Ok(())
                    })??
                }
                s if s.starts_with("用户意见：") => {
                    return Ok(format!("命令未执行。{s}\n请据此调整下一步。未批准原命令。"));
                }
                _ => return Ok("操作被用户拒绝，此命令未执行，不得换写法绕过拒绝。".into()),
            }
        }
        while owner.update_in(cx, |ws, _, _| -> Result<_> {
            self.writable(ws)?;
            Ok(ws.building.is_some())
        })?? {
            cx.background_executor()
                .timer(Duration::from_millis(50))
                .await
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let locked = owner.update_in(cx, |ws, w, cx| -> Result<_> {
            self.writable(ws)?;
            ensure!(
                self.access(ws)? == 0 || once || ws.ai.chats[&self.i].grants.contains(&key),
                "权限已改变，请重新确认。"
            );
            ensure!(
                ws.tabs
                    .iter()
                    .all(|t| t.editor.read(cx).is_editable() && !t.editor.read(cx).is_composing()),
                "文稿仍在输入或修改，命令未执行。"
            );
            ws.save_sources(SaveScope::All, cx)?;
            w.set_window_title(&ws.caption());
            ws.ai.shell = Some((self.token.clone(), cancel.clone()));
            let mut locked = vec![];
            for (i, t) in ws.tabs.iter().enumerate() {
                t.editor.update(cx, |e, cx| e.set_readonly(true, cx));
                locked.push((i, t.doc.path.clone(), (t.revision, t.doc.writes)));
            }
            ws.ai.chats.get_mut(&self.i).unwrap().status = "正在执行 PowerShell…".into();
            cx.notify();
            Ok(locked)
        })??;
        self.versions.clear();
        let root = self.root.clone();
        let (result, updates) = cx
            .background_spawn(async move {
                let result = run(&dir, cmd, seconds, cancel);
                let updates = locked
                    .into_iter()
                    .map(|(i, path, version)| {
                        let doc = if !path.try_exists().unwrap_or(true) {
                            Ok(None)
                        } else if latex::safe(&root, &path) {
                            Document::load(&path).map(Some)
                        } else {
                            Err(anyhow::anyhow!("无法读取链接或项目外部文件。"))
                        };
                        (i, path, version, doc)
                    })
                    .collect::<Vec<_>>();
                (result, updates)
            })
            .await;
        owner.update_in(cx, |ws, w, cx| {
            if ws
                .ai
                .shell
                .as_ref()
                .is_some_and(|(id, _)| id == &self.token)
            {
                ws.ai.shell = None;
                for tab in &ws.tabs {
                    tab.editor.update(cx, |e, cx| e.set_readonly(false, cx));
                }
                ws.after_shell(updates, w, cx);
                cx.notify()
            }
        })?;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn only_simple_git_queries_share_a_grant() {
        let key = |cmd| grant(Path::new("C:/one"), cmd);
        assert_eq!(key("git log --oneline"), key("git log --stat -3"));
        for cmd in [
            "git status",
            "git log > file",
            "git log | more",
            "git log\nwhoami",
            "git log --output=tmp",
            "git log --format=%s",
        ] {
            assert_ne!(key("git log"), key(cmd))
        }
        assert_ne!(key("git log"), grant(Path::new("C:/two"), "git log"));
        assert_ne!(key("Write-Output one"), key("Write-Output two"));
    }
    #[::core::prelude::v1::test]
    fn shell_unicode_output_bounds_and_timeout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let cancel = Arc::new(AtomicBool::new(false));
        let out=run(dir.path(),"Write-Output '两行'; Write-Output ('x' * 30000); [Console]::Error.Write('另一路'); exit 7".into(),12,cancel.clone())?;
        for s in ["两行", "另一路", "输出截断", "退出码：7"] {
            assert!(
                out.contains(s),
                "{s}: {}",
                out.chars().take(240).collect::<String>()
            )
        }
        assert!(run(dir.path(), "Start-Sleep -Seconds 20".into(), 1, cancel)?.contains("超时"));
        Ok(())
    }
}
