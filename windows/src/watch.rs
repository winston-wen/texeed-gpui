//! A project owns its OS watch and the lifetime of pending refreshes. Coalesce
//! rename pairs and atomic saves before inspecting disk on the background pool.
use super::*;
use notify::{
    Config, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher, event::ModifyKind,
};
use std::{sync::Mutex, time::Duration};

#[derive(Default)]
struct Batch {
    paths: HashSet<PathBuf>,
    catalog: bool,
    rescan: bool,
}
fn ignored(root: &Path, path: &Path) -> bool {
    path.strip_prefix(root).map_or(true, |p| {
        p.components().any(|part| {
            let std::path::Component::Normal(name) = part else {
                return true;
            };
            matches!(
                name.to_string_lossy().to_ascii_lowercase().as_str(),
                ".texeed"
                    | ".git"
                    | ".svn"
                    | ".hg"
                    | ".vs"
                    | "node_modules"
                    | "__pycache__"
                    | "texmf-var"
                    | "texmf-cache"
            )
        })
    })
}
fn potential(path: &Path) -> bool {
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    !name.ends_with('~')
        && !name.ends_with(".synctex.gz")
        && !name.ends_with(".run.xml")
        && !matches!(
            name.rsplit_once('.').map(|(_, ext)| ext),
            Some(
                "aux"
                    | "log"
                    | "toc"
                    | "out"
                    | "bbl"
                    | "blg"
                    | "bcf"
                    | "fls"
                    | "fdb_latexmk"
                    | "synctex"
                    | "xdv"
                    | "dvi"
                    | "nav"
                    | "snm"
                    | "vrb"
                    | "upa"
                    | "upb"
                    | "tmp"
                    | "bak"
                    | "swp"
                    | "pyc"
            )
        )
}
impl Batch {
    fn add(&mut self, root: &Path, event: notify::Result<Event>) -> bool {
        let Ok(e) = event else {
            self.rescan = true;
            return true;
        };
        if e.need_rescan() {
            self.rescan = true;
            return true;
        }
        if matches!(e.kind, EventKind::Access(_)) {
            return false;
        }
        let mut any = false;
        for path in e.paths {
            if ignored(root, &path) {
                continue;
            }
            any = true;
            self.catalog |= matches!(
                e.kind,
                EventKind::Create(_)
                    | EventKind::Remove(_)
                    | EventKind::Modify(ModifyKind::Name(_))
            );
            if self.paths.len() < 1024 {
                self.paths.insert(path);
            } else {
                self.rescan = true
            }
        }
        any
    }
    fn includes(&self, path: &Path) -> bool {
        self.rescan
            || self
                .paths
                .iter()
                .any(|p| storage::same(path, p) || path.starts_with(p))
    }
    fn merge(&mut self, other: Self) {
        self.catalog |= other.catalog;
        self.rescan |= other.rescan;
        if self.paths.len() + other.paths.len() > 1024 {
            self.rescan = true
        } else {
            self.paths.extend(other.paths)
        }
    }
}
pub struct Monitor {
    _os: RecommendedWatcher,
    _task: Task<()>,
    pending: Arc<Mutex<Batch>>,
    wake: async_channel::Sender<()>,
    deferred: bool,
}
impl Monitor {
    pub(crate) fn pending_changes(&self) -> bool {
        let batch = self.pending.lock().unwrap();
        self.deferred || batch.rescan || !batch.paths.is_empty()
    }
    pub fn start(root: &Path, w: &mut Window, cx: &mut Context<Workspace>) -> Result<Self> {
        let (wake, rx) = async_channel::bounded(1);
        let pending = Arc::new(Mutex::new(Batch::default()));
        let tx = wake.clone();
        let mailbox = pending.clone();
        let base = root.to_owned();
        let mut os = RecommendedWatcher::new(
            move |event| {
                if mailbox.lock().unwrap().add(&base, event) {
                    let _ = tx.try_send(());
                }
            },
            Config::default().with_follow_symlinks(false),
        )?;
        os.watch(root, RecursiveMode::Recursive)?;
        let queue = pending.clone();
        let root = root.to_owned();
        let task = cx.spawn_in(w, async move |weak, cx| {
            while rx.recv().await.is_ok() {
                loop {
                    let timeout = cx.background_executor().timer(Duration::from_millis(650));
                    match futures_util::future::select(Box::pin(rx.recv()), Box::pin(timeout)).await
                    {
                        futures_util::future::Either::Left((Ok(()), _)) => continue,
                        futures_util::future::Either::Left((Err(_), _)) => return,
                        futures_util::future::Either::Right(_) => break,
                    }
                }
                let mut batch = std::mem::take(&mut *queue.lock().unwrap());
                let Ok(files) = weak.update_in(cx, |ws, _, cx| {
                    if !ws.owns_watch(&queue) {
                        return None;
                    }
                    if (batch.catalog || batch.rescan) && ws.sidebar && ws.side == 1 {
                        ws.scan_directory(cx)
                    }
                    batch.catalog = false;
                    let paths = ws
                        .tabs
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| batch.includes(&t.doc.path))
                        .map(|(i, t)| (i, t.doc.path.clone(), (t.revision, t.doc.writes)))
                        .collect::<Vec<_>>();
                    Some(paths)
                }) else {
                    break;
                };
                let Some(files) = files else { break };
                let base = root.clone();
                let (updates, events) = cx
                    .background_spawn(async move {
                        let mut known = HashSet::new();
                        let updates = files
                            .into_iter()
                            .map(|(i, p, v)| {
                                let result = if !p.try_exists().unwrap_or(true) {
                                    Ok(None)
                                } else if latex::safe(&base, &p) {
                                    Document::load(&p).map(Some)
                                } else {
                                    Err(anyhow::anyhow!("无法读取项目外部或链接文件。"))
                                };
                                known.insert(p.clone());
                                (i, p, v, result)
                            })
                            .collect::<Vec<_>>();
                        // Do not treat our own short-lived NamedTempFile as a new asset.
                        batch.paths.retain(|p| {
                            !p.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .starts_with(".tmp")
                                || known.contains(p)
                                || p.exists()
                        });
                        (updates, batch)
                    })
                    .await;
                if weak
                    .update_in(cx, |ws, w, cx| {
                        if ws.owns_watch(&queue) {
                            ws.synchronize(events, updates, w, cx)
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(Self {
            _os: os,
            _task: task,
            pending,
            wake,
            deferred: false,
        })
    }
}
type Update = (usize, PathBuf, (u64, u64), Result<Option<Document>>);
impl Workspace {
    fn owns_watch(&self, queue: &Arc<Mutex<Batch>>) -> bool {
        self.project
            .monitor
            .as_ref()
            .is_some_and(|m| Arc::ptr_eq(&m.pending, queue))
    }
    fn busy_for_refresh(&self, cx: &App) -> bool {
        self.building.is_some()
            || self.ai.shell.is_some()
            || self.confirming
            || self
                .tabs
                .iter()
                .any(|t| t.dirty || t.editor.read(cx).is_composing())
    }
    pub fn resume_external(&mut self, cx: &App) {
        if self.project.monitor.as_ref().is_some_and(|m| m.deferred) && !self.busy_for_refresh(cx) {
            let monitor = self.project.monitor.as_mut().unwrap();
            monitor.deferred = false;
            let _ = monitor.wake.try_send(());
        }
    }
    pub(crate) fn after_shell(
        &mut self,
        updates: Vec<Update>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.project.monitor.is_some() {
            let paths = updates.iter().map(|(_, p, _, _)| p.clone()).collect();
            self.synchronize(
                Batch {
                    paths,
                    ..Default::default()
                },
                updates,
                w,
                cx,
            );
            self.resume_external(cx);
        }
        self.scan_directory(cx);
    }
    fn synchronize(
        &mut self,
        mut batch: Batch,
        updates: Vec<Update>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if image_preview::invalidate(|p| batch.includes(p), cx) {
            cx.notify()
        }
        let mut changes = vec![];
        for (i, p, v, result) in updates {
            let Some(tab) = self.tabs.get(i).filter(|t| t.doc.path == p) else {
                continue;
            };
            if let Ok(Some(new)) = &result
                && tab.doc.identical(new)
            {
                batch.paths.retain(|f| !storage::same(f, &p));
                continue;
            }
            if (tab.revision, tab.doc.writes) != v {
                let monitor = self.project.monitor.as_ref().unwrap();
                monitor.pending.lock().unwrap().merge(batch);
                let _ = monitor.wake.try_send(());
                return;
            }
            changes.push((i, result))
        }
        let affected = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let inputs = t.inputs.as_ref()?;
                (batch.rescan
                    || batch.paths.iter().any(|p| {
                        inputs.contains(p)
                            || (potential(p)
                                && !storage::markdown(p)
                                && !self
                                    .tabs
                                    .iter()
                                    .any(|other| storage::same(p, &other.doc.path)))
                    }))
                .then_some(i)
            })
            .collect::<Vec<_>>();
        if changes.is_empty() && affected.is_empty() {
            return;
        }
        if self.busy_for_refresh(cx) {
            let monitor = self.project.monitor.as_mut().unwrap();
            monitor.pending.lock().unwrap().merge(batch);
            monitor.deferred = true;
            if self.tabs.iter().any(|t| t.dirty) {
                self.message =
                    "检测到外部修改；保存时会检查冲突。可通过“重新加载项目”读取磁盘版本。".into();
                cx.notify()
            }
            return;
        }
        self.navigation = None;
        let mut error = None;
        let mut refocus = false;
        for (i, result) in changes {
            let tab = &mut self.tabs[i];
            let doc = match result {
                Ok(Some(doc)) => doc,
                Ok(None) if !tab.is_entry() && i != 0 => {
                    refocus |= self.layout.focused == Some(Key::Source(i));
                    self.layout.close(Key::Source(i), Scope::One);
                    continue;
                }
                Ok(None) => {
                    error = Some(format!("找不到 {}", tab.name()));
                    continue;
                }
                Err(e) => {
                    error = Some(format!("{e:#}"));
                    continue;
                }
            };
            if tab.doc.text != doc.text {
                tab.sequence.stop(&tab.editor, cx);
                tab.editor.update(cx, |state, cx| {
                    let pos = state.cursor_position();
                    let offset = state.scroll_offset();
                    state.set_value(doc.text.clone(), w, cx);
                    state.set_cursor_position(pos, w, cx);
                    state.set_scroll_offset(offset, cx);
                });
                if let Some(page) = &mut tab.markdown {
                    page.refresh(doc.text.clone().into())
                }
                if !tab.is_entry() {
                    tab.revision += 1
                }
            }
            tab.doc = doc;
        }
        self.project.index.dirty = true;
        for i in affected {
            self.tabs[i].revision += 1;
            if self.tabs[i].doc.path.is_file() {
                self.live(i, w, cx)
            }
        }
        self.message = error.map_or_else(
            || "已同步外部文件修改".into(),
            |e| format!("重新读取失败。{e}"),
        );
        if refocus {
            self.focus_view(w, cx)
        }
        cx.notify()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn compiler_output_and_ignored_paths() {
        let root = Path::new(r"C:\sample");
        for item in [
            r".TeXeed\sidebar-order.json",
            r"sub\.GiT\HEAD",
            r"node_modules\foo.js",
            r"..\foo.tex",
        ] {
            assert!(ignored(root, &root.join(item)))
        }
        assert!(!ignored(root, &root.join(r"p\main.tex")));
        for item in [
            "pdf.SYNCTEX.GZ",
            "source.fdb_latexmk",
            "output.aux",
            "foo.tmp",
            "tmp~",
            "test.run.xml",
        ] {
            assert!(!potential(Path::new(item)))
        }
        for item in ["macro.data", "data.csv", "sample.tex", "fig.pdf", "x.bmp"] {
            assert!(potential(Path::new(item)))
        }
    }
    #[::core::prelude::v1::test]
    fn preserves_pending_events_and_recovers_from_overflow() {
        let root = Path::new(r"C:\sample");
        let mut files = Batch::default();
        let changed = Event::new(EventKind::Modify(ModifyKind::Name(
            notify::event::RenameMode::Both,
        )))
        .add_path(root.join("a.tex"))
        .add_path(root.join("b.tex"));
        assert!(files.add(root, Ok(changed)));
        assert!(
            files.catalog
                && files.includes(&root.join("a.TeX"))
                && files.includes(&root.join("b.tex"))
        );
        let mut another = Batch::default();
        another.merge(files);
        assert!(another.includes(&root.join("b.tex")));
        assert!(!another.includes(&root.join("c.tex")));
        assert!(another.add(root, Err(notify::Error::generic("overflow"))));
        assert!(another.includes(&root.join("c.tex")));
    }
}
