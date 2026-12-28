//! Automatic positioning never opens a tab or transfers keyboard focus.
//! Input owns the direction until a new user gesture, not until the next
//! layout pass. This distinguishes inverse scrolling from explicit navigation.
use super::*;
use input::RopeExt;

pub const MODES: [&str; 4] = ["不跟随", "跟随源码光标", "跟随源码视区", "双向跟随"];
const CARET: usize = 1;
const VIEW: usize = 2;
const BOTH: usize = 3;

#[derive(Clone, Copy)]
enum Intent {
    Source(usize, bool),
    Preview(usize, Option<Hit>),
}
#[derive(Clone, Copy)]
enum Target {
    Paper(Marker, bool, bool),
    Text(Position, Option<Position>),
}
#[derive(Clone, Copy)]
struct Pending {
    entry: usize,
    generation: u64,
    target: Target,
}
#[derive(Default)]
pub struct Follow {
    owner: Option<Key>,
    timer: Option<Task<()>>,
    query: Option<Task<()>>,
    intent: Option<Intent>,
    deferred: HashMap<Key, Pending>,
    down: Option<(usize, Point<Pixels>)>,
}
impl Follow {
    pub fn cancel(&mut self) {
        self.intent = None;
        self.query = None;
        self.timer = None;
        self.owner = None;
        self.down = None;
    }
}

fn source_position(e: &EditorState, caret: bool) -> Option<(Position, bool)> {
    if caret {
        return Some((e.cursor_position(), false));
    }
    let offset = -e.scroll_y_f64();
    if offset <= 0.01 {
        return Some((Position::new(0, 0), true));
    }
    let h = f32::from(e.line_height()?);
    let height = f32::from(e.input_bounds().size.height);
    if h <= 0. || height <= 0. {
        return None;
    }
    let map = e.display_map();
    let row = ((offset + height as f64 * 0.5) / h as f64).floor() as usize;
    let start =
        map.display_row_column_to_offset(row.min(map.display_row_count().saturating_sub(1)), 0);
    Some((e.text().offset_to_position(start), false))
}

impl Tab {
    fn middle(&self) -> Option<Hit> {
        let pdf = self.pdf.as_ref()?;
        let anchor = self
            .pages
            .anchor(&pdf.pages, self.pages.scroll.bounds().center())?;
        let full = &pdf.pages.get(anchor.page)?.geometry.full;
        Some(Hit {
            page: anchor.page,
            at: point(anchor.sheet[0] * full.width, anchor.sheet[1] * full.height),
            generation: pdf.generation,
        })
    }
}
impl Workspace {
    fn shown(&self, k: Key) -> bool {
        self.layout
            .owner(k)
            .is_some_and(|(_, group)| group.active == k)
    }
    fn entry_for_follow(&self, i: usize) -> Option<usize> {
        let t = self.tabs.get(i)?;
        if t.is_entry() {
            return Some(i);
        }
        let includes = |j: usize| {
            self.layout.owner(Key::Preview(j)).is_some()
                && self
                    .tabs
                    .get(j)
                    .and_then(|t| t.inputs.as_ref())
                    .is_some_and(|set| set.contains(&t.doc.path))
        };
        if let Some(j) = self.project.active_entry.filter(|&j| includes(j)) {
            return Some(j);
        }
        let mut matches = (0..self.tabs.len()).filter(|&j| includes(j));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }
    fn schedule(&mut self, aim: Intent, w: &mut Window, cx: &mut Context<Self>) {
        if self.building.is_some() || !(1..=3).contains(&self.settings.follow_mode) {
            return;
        }
        self.follow.query = None;
        self.follow.intent = Some(match (self.follow.intent, aim) {
            (Some(Intent::Source(i, true)), Intent::Source(j, false)) if i == j => {
                Intent::Source(j, true)
            }
            _ => aim,
        });
        if self.follow.timer.is_some() {
            return;
        }
        self.follow.timer = Some(cx.spawn_in(w, async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = weak.update_in(cx, |this, w, cx| {
                this.follow.timer = None;
                if let Some(aim) = this.follow.intent.take() {
                    this.follow_query(aim, w, cx);
                }
            });
        }));
    }
    pub fn start_source(&mut self, i: usize) {
        self.ai.source_changed(Some(i));
        let key = Key::Source(i);
        if self.follow.owner != Some(key) {
            self.follow.cancel();
        }
        self.follow.deferred.remove(&key);
        self.follow.owner = Some(key);
    }
    pub fn source_changed(
        &mut self,
        i: usize,
        moved: bool,
        scrolled: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.follow.owner != Some(Key::Source(i)) || !self.shown(Key::Source(i)) {
            return;
        }
        match self.settings.follow_mode {
            CARET if moved => self.schedule(Intent::Source(i, true), w, cx),
            VIEW if scrolled => self.schedule(Intent::Source(i, false), w, cx),
            BOTH if moved || scrolled => self.schedule(Intent::Source(i, moved), w, cx),
            _ => (),
        }
    }
    pub fn resume_source(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Key::Source(i)) = self.follow.owner else {
            return;
        };
        if self.shown(Key::Source(i)) && matches!(self.settings.follow_mode, CARET | VIEW) {
            self.schedule(Intent::Source(i, self.settings.follow_mode == CARET), w, cx)
        }
    }
    pub fn begin_paper(&mut self, i: usize, p: Point<Pixels>) {
        self.follow.cancel();
        self.follow.owner = Some(Key::Preview(i));
        self.follow.deferred.remove(&Key::Preview(i));
        self.follow.down = Some((i, p))
    }
    pub fn paper_click(
        &mut self,
        i: usize,
        p: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.follow_mode != BOTH {
            return;
        }
        if let Some((j, down)) = self.follow.down.take()
            && i == j
            && (down.x - p.x).abs() < px(4.)
            && (down.y - p.y).abs() < px(4.)
            && let Some(hit) = self.tabs.get(i).and_then(|t| t.hit(p))
        {
            self.follow_query(Intent::Preview(i, Some(hit)), w, cx);
        }
    }
    pub fn paper_scroll(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let key = Key::Preview(i);
        if self.follow.owner != Some(key) {
            self.follow.cancel()
        }
        self.follow.down = None;
        self.follow.owner = Some(key);
        self.follow.deferred.remove(&key);
        if self.settings.follow_mode == BOTH {
            self.schedule(Intent::Preview(i, None), w, cx)
        }
    }
    fn follow_query(&mut self, aim: Intent, w: &mut Window, cx: &mut Context<Self>) -> Option<()> {
        if self.building.is_some() {
            return None;
        }
        let (i, source, hit) = match aim {
            Intent::Source(j, caret) => {
                let tab = self.tabs.get(j)?;
                if !self.shown(Key::Source(j)) || tab.dirty || storage::markdown(&tab.doc.path) {
                    return None;
                }
                let (location, top) = source_position(tab.editor.read(cx), caret)?;
                (
                    self.entry_for_follow(j)?,
                    Some((tab.doc.path.clone(), location, caret, top)),
                    None,
                )
            }
            Intent::Preview(i, point) => {
                if !self.shown(Key::Preview(i)) {
                    return None;
                }
                (i, None, Some(point.or_else(|| self.tabs.get(i)?.middle())?))
            }
        };
        self.layout.owner(Key::Preview(i))?;
        let entry = self.tabs.get(i)?;
        let pdf = entry.pdf.as_ref()?;
        if entry.failed || entry.revision != pdf.revision || entry.dirty {
            return None;
        }
        let generation = pdf.generation;
        if hit.is_some_and(|h| h.generation != generation) {
            return None;
        }
        let root = self.project.root.clone();
        let file = pdf.file.clone();
        let custom = self.settings.synctex_path.clone();
        let sources = entry.inputs.as_ref()?.sources.clone();
        let guard = CancelQuery::default();
        let stop = guard.0.clone();
        let result = cx.background_spawn(async move {
            if let Some((path, location, caret, top)) = source {
                verified(&root, &path, &sources).ok()?;
                let mark = forward(&stop, &custom, &root, &file, &path, location).ok()?;
                Some((None, Target::Paper(mark, caret, top)))
            } else {
                let (path, position) = inverse(&stop, &custom, &root, &file, hit?).ok()?;
                let doc = verified(&root, &path, &sources).ok()?;
                let click = matches!(aim, Intent::Preview(_, Some(_)));
                Some((Some(doc), Target::Text(position, click.then_some(position))))
            }
        });
        self.follow.query = Some(cx.spawn_in(w, async move |weak, cx| {
            let _guard = guard;
            let Some((source, mut target)) = result.await else {
                return;
            };
            let _ = weak.update_in(cx, |this, w, cx| {
                if !this.current_pdf(i, generation) {
                    return;
                }
                let key = if let Some(doc) = source {
                    let Some(j) = this
                        .tabs
                        .iter()
                        .position(|t| storage::same(&t.doc.path, &doc.path))
                    else {
                        return;
                    };
                    if this.tabs[j].dirty || this.tabs[j].doc.text != doc.text {
                        return;
                    }
                    Key::Source(j)
                } else {
                    Key::Preview(i)
                };
                if !this.shown(key) && this.settings.follow_mode == BOTH {
                    if let Target::Text(_, ref mut caret) = target
                        && caret.is_none()
                        && let Some(previous) = this.follow.deferred.get(&key)
                        && previous.generation == generation
                        && let Target::Text(_, prior) = previous.target
                    {
                        *caret = prior
                    }
                    this.follow.deferred.insert(
                        key,
                        Pending {
                            entry: i,
                            generation,
                            target,
                        },
                    );
                    return;
                }
                if this.shown(key) {
                    this.apply_follow(key, target, w, cx)
                }
            });
        }));
        Some(())
    }
    fn current_pdf(&self, i: usize, generation: u64) -> bool {
        self.building.is_none()
            && self.tabs.get(i).is_some_and(|t| {
                !t.failed
                    && !t.dirty
                    && t.pdf
                        .as_ref()
                        .is_some_and(|p| p.generation == generation && p.revision == t.revision)
            })
    }
    pub fn restore_follow(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.follow.deferred.remove(&key) else {
            return;
        };
        if self.settings.follow_mode != BOTH {
            return;
        }
        let weak = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = weak.update(cx, |this, cx| {
                if this.shown(key)
                    && this.current_pdf(pending.entry, pending.generation)
                    && this.follow.owner != Some(key)
                {
                    this.apply_follow(key, pending.target, w, cx)
                }
            });
        })
    }
    fn apply_follow(&mut self, key: Key, target: Target, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(key.index()) else {
            return;
        };
        match target {
            Target::Paper(mark, caret, top) => {
                if tab
                    .pdf
                    .as_ref()
                    .is_none_or(|pdf| mark.page >= pdf.pages.len())
                {
                    return;
                }
                tab.place_marker(mark, if top { 0. } else { 0.5 }, caret, w, cx);
            }
            Target::Text(position, move_caret) if !tab.dirty => {
                tab.editor.update(cx, |e, cx| {
                    if let Some(caret) = move_caret {
                        let n = e.text().position_to_offset(&caret);
                        e.set_selected_range(n..n, cx);
                    }
                    let n = e.text().position_to_offset(&position);
                    let row = e.display_map().offset_to_display_row(n, false);
                    let line = f32::from(e.line_height().unwrap_or(px(22.)));
                    let height = f32::from(e.input_bounds().size.height);
                    let y = ((row as f32 + 0.5) * line - height * 0.5).max(0.);
                    e.set_scroll_offset(point(e.scroll_offset().x, px(-y)), cx);
                });
            }
            _ => return,
        }
        cx.notify()
    }
}
