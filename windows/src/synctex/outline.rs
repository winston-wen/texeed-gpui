//! Outline and bookmark navigation can stay in the displayed PDF. Other
//! index results always go to their source, even with no editor visible.
use super::*;

enum Jump {
    Superseded,
    Preview(Marker),
    Source,
}

impl Workspace {
    pub(crate) fn center_outline(&mut self, line: u32, w: &mut Window, cx: &mut Context<Self>) {
        let i = self.active;
        self.follow.cancel();
        self.start_source(i);
        self.wait_for_outline_layout(i, line, 3, w, cx);
    }
    // The first frame after attaching a new tab can still have a zero-sized
    // text area. Never commit a scroll offset computed from an empty map.
    fn wait_for_outline_layout(
        &mut self,
        i: usize,
        line: u32,
        retries: u8,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let gesture = self.follow.gesture;
        let id = self.tabs[i].editor.entity_id();
        let weak = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = weak.update(cx, |this, cx| {
                if this.follow.gesture != gesture
                    || !this.shown(Key::Source(i))
                    || this.layout.focused != Some(Key::Source(i))
                {
                    return;
                }
                let editor = &this.tabs[i].editor;
                let at = Position::new(line, 0);
                if editor.entity_id() != id || editor.read(cx).cursor_position() != at {
                    return;
                }
                if editor.read(cx).input_bounds().size.height <= px(0.) {
                    if retries > 0 {
                        this.wait_for_outline_layout(i, line, retries - 1, w, cx);
                        cx.notify();
                    }
                    return;
                }
                editor.update(cx, |e, cx| follow::center_position(e, at, cx));
                this.source_changed(i, true, true, w, cx);
            });
        });
    }
    fn outline_entry(&self) -> Option<(usize, u64)> {
        if self.building.is_some()
            || self.confirming
            || self.editor_index().is_some()
            || self
                .project
                .monitor
                .as_ref()
                .is_some_and(|m| m.pending_changes())
        {
            return None;
        }
        let i = self.project.active_entry?;
        let tab = self.tabs.get(i)?;
        let pdf = tab.pdf.as_ref()?;
        let inputs = tab.inputs.as_ref()?;
        (self.shown(Key::Preview(i))
            && !tab.failed
            && !pdf.pages.is_empty()
            && pdf.revision == tab.revision
            && !self.has_input_draft(inputs))
        .then_some((i, pdf.generation))
    }

    pub(crate) fn outline_preview(
        &mut self,
        path: &Path,
        line: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((i, generation)) = self.outline_entry() else {
            return false;
        };
        let tab = &self.tabs[i];
        let inputs = tab.inputs.as_ref().unwrap();
        let Some(snapshot) = inputs.snapshot.clone() else {
            return false;
        };
        if !inputs.contains(path) || storage::markdown(path) {
            return false;
        }
        let (file, keep) = tab.pdf.as_ref().unwrap().export_source();
        let root = self.project.root.clone();
        let source = path.to_owned();
        let custom = self.settings.synctex_path.clone();
        self.follow.begin_outline(i);
        let gesture = self.follow.gesture;
        let focused = self.layout.focused;
        let guard = CancelQuery::default();
        let stop = guard.0.clone();
        let query = cx.background_spawn(async move {
            let _keep = keep;
            if !snapshot.current(&stop) {
                return Ok(Jump::Source);
            }
            let marker = forward_optional(
                &stop,
                &custom,
                &root,
                &file,
                &source,
                Position::new(line, 0),
            )?;
            // Discard a result invalidated during the external SyncTeX call.
            Ok::<_, anyhow::Error>(if snapshot.current(&stop) {
                marker.map_or(Jump::Source, Jump::Preview)
            } else {
                Jump::Superseded
            })
        });
        let path = path.to_owned();
        self.navigation = Some(cx.spawn_in(w, async move |weak, cx| {
            let _guard = guard;
            let result = query.await;
            let _ = weak.update_in(cx, |this, w, cx| {
                if this.follow.gesture != gesture
                    || this.layout.focused != focused
                    || this.outline_entry() != Some((i, generation))
                {
                    return;
                }
                match result {
                    Ok(Jump::Superseded) => (),
                    Ok(Jump::Preview(m)) if this.highlight(i, m, generation, cx) => {
                        this.activate(Key::Preview(i), w, cx);
                        this.tabs[i].place_marker(m, 0.35, false, w, cx);
                    }
                    Ok(_) => this.index_source(&path, line, true, w, cx),
                    Err(e) => {
                        this.message = format!("定位失败：{e:#}");
                        cx.notify()
                    }
                }
            });
        }));
        true
    }
}
