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
mod cache;
mod passes;

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub enum Display {
    Full,
    Edge,
    Compressed,
}
impl Display {
    pub fn from_settings(s: &Settings) -> Self {
        match (s.auto_crop_pdf, s.compress_pdf_whitespace) {
            (false, _) => Self::Full,
            (true, false) => Self::Edge,
            (true, true) => Self::Compressed,
        }
    }
}
#[derive(Clone)]
pub struct Page {
    pub doc: Arc<pdfium::Document>,
    pub generation: u64,
    pub index: usize,
    pub style: Display,
    pub geometry: Arc<pdfium::Geometry>,
    pub points: Size<f32>,
    pub ratio: f32,
}
impl Page {
    pub fn crop(&self) -> &crop::Crop {
        match self.style {
            Display::Full => &self.geometry.full,
            Display::Edge => &self.geometry.edge,
            Display::Compressed => &self.geometry.compressed,
        }
    }
    fn set_style(&mut self, style: Display) {
        self.style = style;
        let c = self.crop();
        self.points = size(c.width, c.height);
        self.ratio = self.points.width / self.points.height;
    }
    pub fn source(&self, normalized: [f32; 2]) -> [f32; 2] {
        let crop = self.crop();
        let [x, y] = crop.source([normalized[0] * crop.width, normalized[1] * crop.height]);
        [x / self.geometry.full.width, y / self.geometry.full.height]
    }
    pub fn visible(&self, normalized: [f32; 2]) -> [f32; 2] {
        let crop = self.crop();
        let [x, y] = crop.visible([
            normalized[0] * self.geometry.full.width,
            normalized[1] * self.geometry.full.height,
        ]);
        [x / crop.width, y / crop.height]
    }
}
pub struct Pdf {
    pub file: PathBuf,
    pub cached: bool,
    pub revision: u64,
    pub generation: u64,
    pub pages: Vec<Page>,
    dir: Arc<TempDir>,
}
impl Pdf {
    // Keep this exact successful build available across an asynchronous
    // destination picker, even if live compilation publishes a newer PDF.
    pub fn export_source(&self) -> (PathBuf, Arc<TempDir>) {
        (self.file.clone(), self.dir.clone())
    }
    pub fn set_style(&mut self, style: Display) {
        for page in &mut self.pages {
            page.set_style(style)
        }
    }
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
    pub completion: Option<futures_channel::oneshot::Sender<()>>,
    pub preview: Option<panes::QueuedPreview>,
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

// Managers such as latexmk may launch TeX, BibTeX and a PDF driver.
// Closing this private job also stops descendants on cancellation or app exit.
pub(crate) fn supervise(
    child: &std::process::Child,
) -> std::io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    // SAFETY: the job is private, and the child handle outlives assignment.
    // Only the owned job handle closes here, never the borrowed child handle.
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of_val(&info) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(job)
    }
}

pub(crate) fn execute(cmd: &mut Command, stop: &StopSignal, dir: &Path) -> Result<String> {
    execute_until(cmd, stop, dir, Duration::from_secs(120))
}
pub(crate) fn execute_until(
    cmd: &mut Command,
    stop: &StopSignal,
    dir: &Path,
    timeout: Duration,
) -> Result<String> {
    let mut log = tempfile::tempfile_in(dir)?;
    let exe = cmd.get_program().to_string_lossy().to_string();
    let mut process = cmd
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .spawn()
        .with_context(|| format!("无法启动 {exe}"))?;
    let job = match supervise(&process) {
        Ok(job) => Some(job),
        Err(_) if process.try_wait()?.is_some() => None,
        Err(e) => {
            let _ = process.kill();
            let _ = process.wait();
            return Err(e).context("无法管理编译子进程");
        }
    };
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(exit) = process.try_wait()? {
            break exit;
        }
        if stop.load(Ordering::Acquire) || started.elapsed() > timeout {
            drop(job);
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
#[cfg(test)]
pub fn compile(
    path: &Path,
    stop: &StopSignal,
    index: usize,
    custom: &str,
) -> Result<(Pdf, String)> {
    let mut inputs = latex::Inputs::scan(path.parent().unwrap(), path, &Document::load(path)?.text);
    compile_project(path, stop, index, custom, &mut inputs, None)
}
fn compile_project(
    path: &Path,
    stop: &StopSignal,
    index: usize,
    custom: &str,
    inputs: &mut latex::Inputs,
    home: Option<&Path>,
) -> Result<(Pdf, String)> {
    let dir = tempfile::Builder::new().prefix("texeed-").tempdir()?;
    for input in inputs.files() {
        if let Some(parent) = input
            .parent()
            .and_then(|p| p.strip_prefix(path.parent().unwrap()).ok())
            && parent
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        {
            fs::create_dir_all(dir.path().join(parent))?;
        }
    }
    let tools = engine::Tools::detect();
    let engine = tools.resolve(index, custom)?;
    let (mut cmd, passes, file) = engine.command(path, dir.path())?;
    ensure!(!stop.load(Ordering::Acquire), "已停止编译");
    let (log, bibliography) = if passes == 1 {
        (execute(&mut cmd, stop, dir.path())?, None)
    } else {
        passes::run(path, inputs, dir.path(), &mut cmd, stop, home)?
    };
    ensure!(file.is_file(), "未生成 PDF");
    let pdf = analyze(file, dir, stop)?;
    if let Some(pending) = bibliography
        && !stop.load(Ordering::Acquire)
    {
        // A failed local cache write cannot invalidate a successful PDF.
        let _ = pending.save();
    }
    Ok((pdf, log))
}
fn analyze(file: PathBuf, dir: TempDir, stop: &StopSignal) -> Result<Pdf> {
    static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let (doc, count) = pdfium::Document::open(&file)?;
    let layouts = fs::read_to_string(file.with_extension("texeed-layout"))
        .map(|data| crop::layouts(&data, count))
        .unwrap_or_default();
    let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
    let mut pages = Vec::with_capacity(count);
    for index in 0..count {
        ensure!(!stop.load(Ordering::Acquire), "已停止编译");
        let geometry = Arc::new(doc.analyze(index, layouts.get(index).copied())?);
        let points = size(geometry.full.width, geometry.full.height);
        pages.push(Page {
            doc: doc.clone(),
            geometry,
            index,
            generation,
            points,
            ratio: points.width / points.height,
            style: Display::Full,
        });
    }
    Ok(Pdf {
        file,
        cached: false,
        revision: 0,
        generation,
        pages,
        dir: Arc::new(dir),
    })
}

impl Workspace {
    pub fn restore_preview(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let tab = &mut self.tabs[i];
        if tab.pdf.is_some()
            || tab.restoring.is_some()
            || self
                .building
                .as_ref()
                .is_some_and(|r| r.path == tab.doc.path)
        {
            return;
        }
        let revision = tab.revision;
        let main = tab.doc.path.clone();
        let target = main.clone();
        let root = self.project.root.clone();
        let source = tab.doc.text.clone();
        let engine = self.settings.engine;
        let custom = self.settings.engine_path.clone();
        let job = cx.background_spawn(async move {
            cache::Cache::new(&root, &main, engine, &custom)
                .ok()?
                .load(&source, &StopSignal::default())
        });
        tab.restoring = Some(cx.spawn_in(w, async move |this, cx| {
            let cached = job.await;
            let _ = this.update_in(cx, |ws, w, cx| {
                let changed = cached
                    .as_ref()
                    .is_some_and(|(_, inputs, _)| ws.has_input_draft(inputs));
                let Some(t) = ws.tabs.get_mut(i) else { return };
                t.restoring = None;
                if t.doc.path != target || t.pdf.is_some() {
                    return;
                }
                let mut refresh = true;
                if let Some((mut pdf, inputs, valid)) = cached {
                    refresh = !valid || changed || t.revision != revision || t.dirty;
                    pdf.cached = true;
                    pdf.revision = if refresh { u64::MAX } else { revision };
                    pdf.set_style(Display::from_settings(&ws.settings));
                    t.pages.reset_count(pdf.pages.len(), w, cx);
                    t.pdf = Some(pdf);
                    t.log = if refresh {
                        "已恢复上次预览"
                    } else {
                        "已加载本地编译缓存 · 无需重新编译"
                    }
                    .into();
                    t.inputs = Some(inputs);
                    t.replace_output(Vec::new(), w, cx);
                }
                if refresh
                    && ws.settings.live_preview
                    && (ws.primary_entry() == Some(i) || ws.layout.owner(Key::Preview(i)).is_some())
                {
                    if let Err(e) = ws.request(i, false, w, cx) {
                        ws.message = format!("{e:#}")
                    }
                } else if !refresh {
                    ws.resume_source(w, cx)
                }
                cx.notify()
            });
        }));
    }
    // A Markdown tab can belong to a TeX project. Explicit typesetting still
    // targets its preview entry, while Save belongs to the visible document.
    fn build_target(&self) -> Option<usize> {
        self.entry_for(self.active)
            .or(self.project.active_entry)
            .or(self.primary_entry())
    }
    fn has_input_draft(&self, inputs: &latex::Inputs) -> bool {
        self.tabs
            .iter()
            .any(|tab| tab.dirty && inputs.contains(&tab.doc.path))
    }
    pub(super) fn live_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(entry) = self.build_target() {
            self.live(entry, w, cx)
        }
    }
    pub(super) fn save_or_compile(
        &mut self,
        save: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.tabs.is_empty() {
            return Ok(());
        }
        if save
            && let Some(i) = self
                .tabs
                .iter()
                .position(|t| t.editor.read(cx).focus_handle(cx).contains_focused(w, cx))
                .or_else(|| {
                    self.last_source().filter(|&i| {
                        self.layout
                            .owner(Key::Source(i))
                            .is_some_and(|(_, g)| g.active == Key::Source(i))
                    })
                })
            && (self.primary_entry().is_none() || storage::markdown(&self.tabs[i].doc.path))
        {
            self.save_sources(SaveScope::Document(i), cx)?;
            w.set_window_title(&self.caption());
            return Ok(());
        }
        let Some(entry) = self.build_target() else {
            if !save {
                self.message = "Markdown 文档在编辑区实时排版。".into()
            }
            return Ok(());
        };
        self.tabs[self.active].timer = None;
        self.queue_build(entry, w, cx)
    }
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
        anyhow::ensure!(self.ai.shell.is_none(), "请等待项目命令结束。");
        if index >= self.tabs.len() {
            return Ok(());
        }
        let Some(entry) = self.entry_for(index) else {
            if manual {
                self.save_sources(SaveScope::Document(index), cx)?;
                w.set_window_title(&self.caption())
            }
            return Ok(());
        };
        self.tabs[entry].restoring = None;
        let tab = &self.tabs[entry];
        let path = tab.doc.path.clone();
        if let Some(active) = &self.building {
            if active.path != path || active.revision != tab.revision || self.tabs[index].dirty {
                self.pending.push(path, manual)
            }
            return Ok(());
        }
        self.save_sources(SaveScope::Compile, cx)?;
        let tab = &mut self.tabs[entry];
        tab.timer = None;
        let revision = tab.revision;
        let source = tab.doc.text.clone();
        let root = self.project.root.clone();
        w.set_window_title(&self.caption());
        let stop = StopSignal::default();
        self.building = Some(Running {
            revision,
            path: path.clone(),
            stop: stop.clone(),
            completion: None,
            preview: None,
        });
        let engine = self.settings.engine;
        let custom = self.settings.engine_path.clone();
        let job = cx.background_spawn(async move {
            let mut inputs = latex::Inputs::scan(&root, &path, &source);
            let started = std::time::SystemTime::now();
            let cache = cache::Cache::new(&root, &path, engine, &custom)
                .and_then(|store| Ok((store.before(&inputs)?, store)));
            let mut result = compile_project(
                &path,
                &stop,
                engine,
                &custom,
                &mut inputs,
                Some(&storage::home()),
            );
            if let Ok((pdf, log)) = &mut result
                && let Err(e) = cache.and_then(|(before, store)| {
                    store.publish(pdf, &mut inputs, before, started, &stop)
                })
            {
                log.push_str(&format!("\n无法完整保存预览缓存。{e:#}"));
            }
            let items = match &result {
                Ok((pdf, log)) => {
                    let final_log = passes::bytes(&pdf.file.with_extension("log"))
                        .ok()
                        .map(|b| tool_output(&b));
                    diagnostics::problems(&root, &path, final_log.as_deref().unwrap_or(log), false)
                }
                Err(err) => diagnostics::problems(&root, &path, &format!("{err:#}"), true),
            };
            (result, inputs, items)
        });
        let token = self.building.as_ref().unwrap().stop.clone();
        cx.spawn_in(w, async move |this, cx| {
            let (result, inputs, items) = job.await;
            let _ = this.update_in(cx, |this, w, cx| {
                if !this
                    .building
                    .as_ref()
                    .is_some_and(|b| Arc::ptr_eq(&b.stop, &token))
                {
                    return;
                }
                let finished = this.building.take().unwrap();
                let path = finished.path;
                let changed = this.has_input_draft(&inputs);
                if let Some(tab) = this.tabs.iter_mut().find(|t| t.doc.path == path) {
                    // A macro may first reveal a dependency after editing began.
                    if changed && tab.revision == revision {
                        tab.revision += 1;
                    }
                    tab.inputs = Some(inputs);
                    match result {
                        Ok((mut pdf, log)) => {
                            pdf.revision = revision;
                            pdf.set_style(Display::from_settings(&this.settings));
                            if let Some(before) = &tab.pdf {
                                tab.pages.zoom.pending = tab.pages.remember(&before.pages);
                            }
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
                    tab.replace_output(items, w, cx);
                }
                if let Some(tx) = finished.completion {
                    let _ = tx.send(());
                }
                this.finish_preview(finished.preview, w, cx);
                this.resume_source(w, cx);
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
            t.restoring = None;
            t.timer = None
        }
        self.pending = Pending::default();
        if let Some(task) = self.building.take() {
            task.stop.store(true, Ordering::Release)
        }
    }
    pub fn live(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !self.settings.live_preview || self.entry_for(index).is_none() {
            return;
        }
        let tab = &mut self.tabs[index];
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
pub(crate) fn cached_example(
    root: &Path,
    path: &Path,
    source: &str,
) -> Result<(Pdf, latex::Inputs)> {
    let store = cache::Cache::new(root, path, 0, "")?;
    let mut inputs = latex::Inputs::scan(root, path, source);
    let started = std::time::SystemTime::now();
    let before = store.before(&inputs)?;
    let stop = StopSignal::default();
    let (pdf, _) = compile_project(path, &stop, 0, "", &mut inputs, None)?;
    store.publish(&pdf, &mut inputs, before, started, &stop)?;
    drop(pdf);
    let (pdf, restored, current) = store.load(source, &stop).context("缓存未加载")?;
    ensure!(current, "缓存需要更新");
    Ok((pdf, restored))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn job_member() -> Result<()> {
        let Some(dir) = std::env::var_os("TEXEED_TEST_JOB_OWNED").map(PathBuf::from) else {
            return Ok(());
        };
        if std::env::var_os("TEXEED_TEST_NESTED").is_none() {
            std::thread::sleep(Duration::from_millis(100));
            Command::new(std::env::current_exe()?)
                .args(["--exact", "typeset::tests::job_member"])
                .env("TEXEED_TEST_NESTED", "1")
                .creation_flags(0x08000000)
                .status()?;
        } else {
            let _handle = fs::File::create(dir.join("ready"))?;
            std::thread::sleep(Duration::from_secs(5));
        }
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn stops_nested_child() -> Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let ready = dir.join("ready");
        let signal = StopSignal::default();
        let check = signal.clone();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..120 {
                    if ready.exists() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                check.store(true, Ordering::Release);
            });
            execute(
                Command::new(std::env::current_exe()?)
                    .args(["--exact", "typeset::tests::job_member"])
                    .env("TEXEED_TEST_JOB_OWNED", dir),
                &signal,
                dir,
            )
        });
        assert_eq!(result.unwrap_err().to_string(), "已停止编译");
        for _ in 0..30 {
            if fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&ready)
                .is_ok()
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        bail!("子进程未启动或没有及时释放文件")
    }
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
    #[ignore = "requires TeX Live with PDFium"]
    fn direct_engine_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let source = dir.path().join("paper.tex");
        storage::create(&source)?;
        let tools = engine::Tools::detect();
        for (index, name) in [(3, "pdflatex"), (4, "lualatex"), (5, "tectonic")] {
            let Some(exe) = tools.find(name) else {
                continue;
            };
            if index == 5 && std::env::var_os("TEXEED_TEST_TECTONIC").is_none() {
                continue;
            }
            let (pdf, _) = compile(
                &source,
                &StopSignal::default(),
                index,
                &exe.to_string_lossy(),
            )?;
            assert_eq!(pdf.pages.len(), 1);
            assert!(pdf.file.with_extension("synctex.gz").exists());
        }
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
    #[::core::prelude::v1::test]
    #[ignore = "requires TeX Live with PDFium"]
    fn xelatex_round_trip() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("新建 文档.tex");
        storage::create(&path)?;
        let (pdf, _) = compile(&path, &StopSignal::default(), 2, "")?;
        assert!(fs::read(&pdf.file)?.starts_with(b"%PDF-"));
        assert_eq!(pdf.pages.len(), 1);
        let first = &pdf.pages[0];
        assert!(first.geometry.compressed.width < first.points.width);
        assert!(first.geometry.compressed.height < first.geometry.edge.height);
        assert!(first.geometry.edge.height < first.points.height);
        let crop = &first.geometry.compressed;
        let extent = [801, 429];
        let tile = |origin, size| {
            first.doc.render(
                0,
                crop,
                pdfium::Tile {
                    extent,
                    origin,
                    size,
                },
            )
        };
        let whole = tile([0, 0], extent)?;
        assert!(whole.as_chunks::<4>().0.iter().any(|px| px[0] < 125));
        for (x, y) in [
            (150, 210),
            (166, 211),
            (0, 210),
            (150, 0),
            (230, 70),
            (310, 190),
        ] {
            let part = tile([x, y], [407, 216])?;
            for (n, line) in part.as_chunks::<{ 407 * 4 }>().0.iter().enumerate() {
                let base = 4 * ((y + n) * 801 + x);
                assert!(
                    line == &whole[base..base + line.len()],
                    "图块 ({x},{y}) 第 {n} 行不匹配"
                );
            }
        }
        assert!(pdf.file.with_extension("synctex.gz").exists());
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
