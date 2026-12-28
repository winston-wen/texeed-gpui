use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    fs,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tempfile::TempDir;

const DPI: u32 = 120;
pub struct Page {
    pub path: PathBuf,
    pub ratio: f32,
    pub points: Size<f32>,
}
impl Page {
    fn read(path: PathBuf) -> Result<Self> {
        let mut header = [0; 24];
        fs::File::open(&path)?.read_exact(&mut header)?;
        ensure!(header.starts_with(b"\x89PNG\r\n\x1a\n"), "预览图片无效");
        let width = u32::from_be_bytes(header[16..20].try_into().unwrap());
        let height = u32::from_be_bytes(header[20..24].try_into().unwrap());
        ensure!(width != 0 && height != 0, "预览尺寸无效");
        Ok(Self {
            path,
            ratio: width as f32 / height as f32,
            points: size(
                width as f32 * 72. / DPI as f32,
                height as f32 * 72. / DPI as f32,
            ),
        })
    }
}
pub struct Pdf {
    pub file: PathBuf,
    pub revision: u64,
    pub generation: u64,
    pub pages: Vec<Page>,
    _dir: TempDir,
}
pub type StopSignal = Arc<AtomicBool>;
// One queued job per entry. New input postpones only automatic work.
// If the timer is still running at compiler exit, leave its original deadline intact.
#[derive(Default)]
pub struct Pending(std::collections::VecDeque<(PathBuf, bool)>);
impl Pending {
    fn push(&mut self, path: PathBuf, explicit: bool) {
        if let Some((_, manual)) = self.0.iter_mut().find(|(p, _)| *p == path) {
            *manual |= explicit
        } else {
            self.0.push_back((path, explicit))
        }
    }
    pub fn cancel_auto(&mut self) {
        self.0.retain(|(_, manual)| *manual)
    }
    fn debounce(&mut self, path: &Path) {
        self.0.retain(|(p, manual)| p != path || *manual)
    }
    fn next(&mut self) -> Option<(PathBuf, bool)> {
        let i = self.0.iter().position(|(_, manual)| *manual).unwrap_or(0);
        self.0.remove(i)
    }
}
pub struct Running {
    pub revision: u64,
    pub path: PathBuf,
    pub stop: StopSignal,
}

// TeX Live on Windows can emit paths in the system ANSI code page, including
// Input: lines returned by synctex.exe. Never use this fallback for documents.
fn tool_output(bytes: &[u8]) -> String {
    use windows_sys::Win32::Globalization::{CP_ACP, MB_ERR_INVALID_CHARS, MultiByteToWideChar};
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let mut out = vec![0u16; bytes.len()];
    // execute bounds the log to 2 MB, and this buffer has room for one
    // UTF-16 unit per input byte. A zero result indicates invalid input.
    let n = unsafe {
        MultiByteToWideChar(
            CP_ACP,
            MB_ERR_INVALID_CHARS,
            bytes.as_ptr(),
            bytes.len() as i32,
            out.as_mut_ptr(),
            out.len() as i32,
        )
    };
    if n > 0 {
        String::from_utf16_lossy(&out[..n as usize])
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

pub(crate) fn execute(cmd: &mut Command, stop: &StopSignal, dir: &Path) -> Result<String> {
    let mut log = tempfile::tempfile_in(dir)?;
    let exe = cmd.get_program().to_string_lossy().to_string();
    let mut process = cmd
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .spawn()
        .with_context(|| format!("无法启动 {exe}"))?;
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(exit) = process.try_wait()? {
            break exit;
        }
        if stop.load(Ordering::Acquire) || started.elapsed() > Duration::from_secs(120) {
            let _ = process.kill();
            process.wait()?;
            ensure!(stop.load(Ordering::Acquire), "编译超时");
            bail!("已停止编译")
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    use std::io::Seek;
    log.rewind()?;
    let mut bytes = Vec::new();
    log.take(2_000_000).read_to_end(&mut bytes)?;
    let output = tool_output(&bytes);
    ensure!(status.success(), "{exe} 失败\n{output}");
    Ok(output)
}
pub fn compile(path: &Path, stop: &StopSignal) -> Result<(Pdf, String)> {
    static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let dir = tempfile::Builder::new().prefix("texeed-").tempdir()?;
    let root = path.parent().context("未找到项目目录")?;
    let mut log = String::new();
    for _ in 0..2 {
        ensure!(!stop.load(Ordering::Acquire), "已停止编译");
        log.push_str(&execute(
            Command::new("xelatex.exe")
                .current_dir(root)
                .args([
                    "-no-shell-escape",
                    "-interaction=nonstopmode",
                    "-halt-on-error",
                    "-file-line-error",
                    "-synctex=1",
                    "-jobname=preview",
                ])
                .arg(format!("-output-directory={}", dir.path().display()))
                .arg(path),
            stop,
            dir.path(),
        )?);
    }
    let file = dir.path().join("preview.pdf");
    ensure!(file.is_file(), "未生成 PDF");
    execute(
        Command::new("pdftocairo.exe")
            .current_dir(dir.path())
            .args(["-png", "-r", &DPI.to_string(), "preview.pdf", "page"]),
        stop,
        dir.path(),
    )?;
    let mut pages = fs::read_dir(dir.path())?
        .filter_map(|r| r.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension().is_some_and(|e| e == "png")
                && p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("page-")
        })
        .collect::<Vec<_>>();
    pages.sort_by_key(|p| {
        p.file_stem().unwrap().to_string_lossy()[5..]
            .parse::<usize>()
            .unwrap_or_default()
    });
    ensure!(!pages.is_empty(), "PDF 无法预览");
    Ok((
        Pdf {
            file,
            revision: 0,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed),
            pages: pages.into_iter().map(Page::read).collect::<Result<_>>()?,
            _dir: dir,
        },
        log,
    ))
}

impl Workspace {
    pub fn queue_build(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.request(index, true, w, cx)
    }
    fn request(
        &mut self,
        index: usize,
        manual: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if index >= self.tabs.len() {
            return Ok(());
        }
        let Some(entry) = self.entry_for(index) else {
            if manual {
                self.tabs[index].save(cx)?;
                w.set_window_title(&self.caption())
            }
            return Ok(());
        };
        if index != entry {
            self.tabs[index].save(cx)?;
        }
        let tab = &mut self.tabs[entry];
        let path = tab.doc.path.clone();
        if let Some(active) = &self.building {
            if active.path != path || active.revision != tab.revision {
                self.pending.push(path, manual)
            }
            return Ok(());
        }
        tab.timer = None;
        tab.save(cx)?;
        let revision = tab.revision;
        let source = tab.doc.text.clone();
        let root = self.project.root.clone();
        w.set_window_title(&self.caption());
        let stop = StopSignal::default();
        self.building = Some(Running {
            revision,
            path: path.clone(),
            stop: stop.clone(),
        });
        let job = cx.background_spawn(async move {
            let inputs = latex::Inputs::scan(&root, &path, &source);
            (compile(&path, &stop), inputs)
        });
        let token = self.building.as_ref().unwrap().stop.clone();
        cx.spawn_in(w, async move |this, cx| {
            let (result, inputs) = job.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if !this
                    .building
                    .as_ref()
                    .is_some_and(|b| Arc::ptr_eq(&b.stop, &token))
                {
                    return;
                }
                let path = this.building.take().unwrap().path;
                if let Some(tab) = this.tabs.iter_mut().find(|t| t.doc.path == path) {
                    tab.inputs = Some(inputs);
                    match result {
                        Ok((mut pdf, log)) => {
                            pdf.revision = revision;
                            tab.pages.highlight = None;
                            tab.pages.reset_count(pdf.pages.len(), w, cx);
                            tab.pdf = Some(pdf);
                            tab.failed = false;
                            tab.log = log;
                        }
                        Err(e) => {
                            tab.failed = true;
                            tab.log = format!("{e:#}");
                        }
                    }
                }
                while let Some((next, manual)) = this.pending.next() {
                    if (this.settings.live_preview || manual)
                        && let Some(i) = this.tabs.iter().position(|t| t.doc.path == next)
                    {
                        match this.request(i, manual, w, cx) {
                            Ok(()) => break,
                            Err(e) => this.message = format!("{e:#}"),
                        }
                    }
                }
                cx.notify()
            });
        })
        .detach();
        Ok(())
    }
    pub fn stop_build(&mut self) {
        for t in &mut self.tabs {
            t.timer = None
        }
        self.pending = Pending::default();
        if let Some(task) = self.building.take() {
            task.stop.store(true, Ordering::Release)
        }
    }
    pub fn live(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(index) else {
            return;
        };
        if !self.settings.live_preview || storage::markdown(&tab.doc.path) {
            return;
        }
        let path = tab.doc.path.clone();
        self.pending.debounce(&path);
        let wait = cx.background_executor().timer(Duration::from_millis(
            self.settings.debounce_ms.clamp(400, 10000),
        ));
        tab.timer = Some(cx.spawn_in(w, async move |this, cx| {
            wait.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if this.settings.live_preview
                    && let Some(i) = this.tabs.iter().position(|t| t.doc.path == path)
                    && let Err(e) = this.request(i, false, w, cx)
                {
                    this.message = format!("{e:#}")
                }
                cx.notify()
            });
        }));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn queue_respects_manual_requests() {
        let mut q = Pending::default();
        let path = PathBuf::from("main.tex");
        q.push(path.clone(), false);
        q.debounce(&path);
        assert_eq!(q.next(), None);
        q.push(path.clone(), false);
        q.push(path.clone(), true);
        q.push(path.clone(), false);
        q.debounce(&path);
        q.cancel_auto();
        assert_eq!(q.next(), Some((path, true)));
        assert_eq!(q.next(), None);
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires TeX Live with pdftocairo"]
    fn xelatex_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("新建 文档.tex");
        storage::create(&path)?;
        let (pdf, _) = compile(&path, &StopSignal::default())?;
        assert!(fs::read(&pdf.file)?.starts_with(b"%PDF-"));
        assert_eq!(pdf.pages.len(), 1);
        assert!(fs::read(&pdf.pages[0].path)?.starts_with(b"\x89PNG"));
        assert!(pdf.file.with_extension("synctex.gz").exists());
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
