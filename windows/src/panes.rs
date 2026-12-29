use super::*;
mod overflow;
use dock::{Drop, Edge, Group, Kind, Node};
use editor::icon;
use gpui_kit_assets::IconName;
type Pos = Point<Pixels>;
const QUEUED: &str = "正在编译；完成后切换到所选预览。";
const CLOSING_BUSY: &str = "请等待编译或预览切换完成。";

pub struct QueuedPreview {
    index: usize,
    owner: Option<usize>,
}
type Rect = Bounds<Pixels>;
#[derive(Clone, Copy)]
pub enum Gesture {
    Rail(rail::Drag),
    Tab {
        key: Key,
        start: Pos,
        drag: Option<(Pos, bool)>,
    },
    Middle(Key),
    Resize(usize),
    Composer(usize, Pixels),
    Sidebar(sidebar::Drag),
}
#[derive(Clone, Copy)]
pub enum Subject {
    Tab(Key),

    File(Option<usize>),
}
#[derive(Clone, Copy)]
pub struct Popup {
    key: Subject,
    version: Option<export::Version>,
    pos: Pos,
    selected: Option<usize>,
}
struct Target {
    id: usize,
    action: Drop,
    cue: Rect,
}

fn edge(b: Rect, pos: Pos, band: f32) -> Option<Edge> {
    if b.size.width <= px(0.) || b.size.height <= px(0.) {
        return None;
    }
    Edge::nearest(
        (pos.x - b.left()) / b.size.width,
        (pos.y - b.top()) / b.size.height,
        band,
    )
}
fn corner_target(root: &Node, key: Key, owner: usize, pos: Pos, left: Pixels) -> Option<Target> {
    let mut area = root.region.bounds.get();
    if pos.x < left
        || pos.x > area.right()
        || pos.y < area.top()
        || pos.y > area.bottom()
        || (pos.x - left).min(area.right() - pos.x) >= px(12.)
        || (pos.y - area.top()).min(area.bottom() - pos.y) >= px(12.)
    {
        return None;
    }
    let mut hit = root;
    while let Kind::Split { children, .. } = &hit.kind {
        let Some(next) = children
            .iter()
            .find(|n| n.region.bounds.get().contains(&pos))
        else {
            break;
        };
        hit = next;
    }
    if let Kind::Leaf(g) = &hit.kind
        && (hit.region.id != owner || g.keys.len() > 1)
        && g.strip.bounds().contains(&pos)
        // The overflow arrows cover tab titles at the corners.
        && !(g.strip.arrows()[1] && pos.x>=g.strip.bounds().right()-px(28.))
        && !(g.strip.arrows()[0] && pos.x<=g.strip.bounds().left()+px(28.))
        && (0..g.keys.len()).any(|i| {
            g.strip
                .bounds_for_item(i)
                .is_some_and(|b| b.contains(&(pos - g.strip.offset())))
        })
    {
        return None;
    }
    let mut base = root;
    while let dock::Role::Outer { first } = base.role {
        let Kind::Split {
            children,
            rows,
            share,
        } = &base.kind
        else {
            return None;
        };
        let dock = &children[usize::from(!first)];
        if !matches!(&dock.kind,Kind::Leaf(g) if g.keys==[key]) {
            area = portion(area, *rows, *share, !first);
        }
        base = &children[usize::from(first)];
    }
    if area.size.width < px(8.) || area.size.height < px(8.) {
        return None;
    }
    let left = if let Kind::Split { share, .. } = &base.kind {
        *share
    } else {
        0.5
    };
    let top = base.corner_share().unwrap_or(0.5);
    let right = pos.x >= area.right() - px(12.);
    let bottom = pos.y >= area.bottom() - px(12.);
    let cue = portion(portion(area, false, left, !right), true, top, !bottom);
    Some(Target {
        id: root.region.id,
        action: Drop::Corner { right, bottom },
        cue,
    })
}
fn portion(mut b: Rect, rows: bool, share: f32, first: bool) -> Rect {
    let (size, start) = if rows {
        (&mut b.size.height, &mut b.origin.y)
    } else {
        (&mut b.size.width, &mut b.origin.x)
    };
    let space = (*size - px(4.)).max(px(0.));
    if first {
        *size = space * share
    } else {
        *start += space * share + px(4.);
        *size = space * (1. - share)
    }
    b
}
fn half(mut b: Rect, edge: Edge) -> Rect {
    if edge.rows() {
        let h = (b.size.height - px(4.)).max(px(0.)) / 2.;
        if !edge.first() {
            b.origin.y = b.bottom() - h
        }
        b.size.height = h;
    } else {
        let w = (b.size.width - px(4.)).max(px(0.)) / 2.;
        if !edge.first() {
            b.origin.x = b.right() - w
        }
        b.size.width = w;
    }
    b
}
fn insertion(g: &Group, pos: Pos) -> (usize, Rect) {
    let strip = g.strip.bounds();
    let mut marker = strip.left();
    let mut index = 0;
    for i in 0..g.keys.len() {
        let Some(item) = g.strip.bounds_for_item(i) else {
            break;
        };
        if pos.x < item.center().x + g.strip.offset().x {
            break;
        }
        index = i + 1;
        marker = item.right() + g.strip.offset().x;
    }
    (
        index,
        Bounds::new(
            point(
                (marker - px(1.))
                    .max(strip.left())
                    .min(strip.right() - px(2.)),
                strip.top() + px(3.),
            ),
            size(px(2.), strip.size.height - px(6.)),
        ),
    )
}
impl Workspace {
    fn target(&self, key: Key, pos: Pos, shift: bool) -> Option<Target> {
        let root = self.layout.root.as_ref()?;
        let bounds = root.region.bounds.get();
        let (owner, _) = self.layout.owner(key)?;
        if key.preview()
            && !self.layout.free
            && root.supports_grid()
            && let Some(target) = corner_target(
                root,
                key,
                owner.id,
                pos,
                self.project.rail.bounds.get().left(),
            )
        {
            return Some(target);
        }
        if !bounds.contains(&pos) {
            return None;
        }
        if key.preview()
            && shift
            && let Some(side) = edge(bounds, pos, 0.07)
        {
            return Some(Target {
                id: root.region.id,
                action: Drop::Outer(side),
                cue: half(bounds, side),
            });
        }
        let mut node = root;
        while let Kind::Split { children, .. } = &node.kind {
            node = children
                .iter()
                .find(|n| n.region.bounds.get().contains(&pos))?;
        }
        let Kind::Leaf(g) = &node.kind else {
            return Some(Target {
                id: node.region.id,
                action: Drop::Fill,
                cue: node.region.bounds.get(),
            });
        };
        let id = node.region.id;
        let bounds = node.region.bounds.get();
        let strip = g.strip.bounds();
        if strip.contains(&pos) {
            let (i, cue) = insertion(g, pos);
            return Some(Target {
                id,
                action: Drop::Insert(i),
                cue,
            });
        }
        let body =
            Bounds::from_corners(point(bounds.left(), strip.bottom()), bounds.bottom_right());
        if let Some(side) = edge(body, pos, 0.24) {
            if id == owner.id && g.keys.len() == 1 {
                return None;
            }
            return Some(Target {
                id,
                action: Drop::Split(side),
                cue: half(bounds, side),
            });
        }
        (id != owner.id).then_some(Target {
            id,
            action: Drop::Merge,
            cue: bounds,
        })
    }
    pub fn cancel_pointer(&mut self) {
        self.project.index.stop_title();
        self.cancel_multi_drag();
        self.ai.end_press();
        self.pan = Default::default();
        self.auto = None;
        if let Some(Gesture::Sidebar(drag)) = self.gesture {
            self.project.sidebar_width = drag.initial;
        }
        self.gesture = None;
        self.tab_menu = None
    }
    fn over_tab(&self, key: Key, pos: Pos) -> bool {
        self.layout.owner(key).is_some_and(|(_, g)| {
            g.strip.bounds().contains(&pos)
                && g.keys
                    .iter()
                    .position(|k| *k == key)
                    .and_then(|i| g.strip.bounds_for_item(i))
                    .is_some_and(|b| b.contains(&(pos - g.strip.offset())))
        })
    }
    fn resize(&mut self, id: usize, pos: Pos) {
        let Some(node) = self.layout.root.as_mut().and_then(|n| n.node(id)) else {
            return;
        };
        let b = node.region.bounds.get();
        let linked = matches!(node.role, dock::Role::Corner { .. });
        if let Kind::Split { rows, share, .. } = &mut node.kind {
            let (offset, len, min) = if *rows {
                (
                    pos.y - b.top(),
                    b.size.height,
                    if linked { 52. } else { 95. },
                )
            } else {
                (pos.x - b.left(), b.size.width, 135.)
            };
            let space = f32::from(len) - 4.;
            if space > 0. {
                let minimum = (min / space).clamp(0.05, 0.45);
                *share = ((f32::from(offset) - 2.) / space).clamp(minimum, 1. - minimum);
                if linked {
                    let top = *share;
                    self.layout.root.as_mut().unwrap().resize_corners(top);
                }
            }
        }
    }
    pub fn move_pointer(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let pos = e.position;
        match self.gesture {
            Some(Gesture::Rail(mut drag)) if e.pressed_button == Some(MouseButton::Left) => {
                self.project.rail.update(&mut drag, pos);
                self.gesture = Some(Gesture::Rail(drag));
            }
            Some(Gesture::Sidebar(drag)) => {
                if e.pressed_button == Some(MouseButton::Left) {
                    self.project.sidebar_width = drag.width(pos.x)
                } else {
                    self.cancel_pointer()
                }
            }
            Some(Gesture::Composer(i, bottom)) if e.pressed_button == Some(MouseButton::Left) => {
                self.resize_composer(i, bottom - pos.y);
                cx.stop_propagation();
            }
            Some(Gesture::Middle(k)) if self.over_tab(k, pos) => return,
            Some(Gesture::Resize(id)) if e.pressed_button == Some(MouseButton::Left) => {
                self.resize(id, pos)
            }
            Some(Gesture::Tab { key, start, drag })
                if e.pressed_button == Some(MouseButton::Left) =>
            {
                if drag.is_none()
                    && (pos.x - start.x).abs() < px(4.)
                    && (pos.y - start.y).abs() < px(4.)
                {
                    return;
                }
                if drag.is_none() {
                    self.scroll_on_drag(key, cx);
                }
                self.gesture = Some(Gesture::Tab {
                    key,
                    start,
                    drag: Some((pos, e.modifiers.shift)),
                })
            }
            _ => self.gesture = None,
        }
        cx.notify()
    }
    pub fn release_pointer(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.ai.end_press();
        if self.auto_release(e, cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.multi_move(e.position, Some(e.button), cx) {
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.project.index.release_title(e.button) {
            cx.notify();
        }
        if self.pan.release(e.button) {
            cx.stop_propagation();
            w.prevent_default();
            cx.notify();
            return;
        }
        if e.button == MouseButton::Left && self.finish_pdf_drag(e.position, w, cx) {
            cx.stop_propagation();
            return;
        }
        let Some(gesture) = self.gesture else { return };
        if (e.button == MouseButton::Middle) != matches!(gesture, Gesture::Middle(_))
            || e.button == MouseButton::Right
        {
            return;
        }
        self.gesture = None;
        match gesture {
            Gesture::Rail(drag) => {
                match self
                    .project
                    .rail
                    .release(&self.project.root, drag, e.position)
                {
                    Ok(true) => self.run(Cmd::Side(drag.key), w, cx),
                    Ok(false) => (),
                    Err(e) => self.message = format!("侧栏顺序未保存。{e:#}"),
                }
                if drag.moved() {
                    cx.stop_propagation()
                }
            }
            Gesture::Resize(id) => self.resize(id, e.position),
            Gesture::Composer(i, bottom) => {
                self.resize_composer(i, bottom - e.position.y);
                cx.stop_propagation();
                w.prevent_default();
            }
            Gesture::Sidebar(drag) => self.project.sidebar_width = drag.width(e.position.x),
            Gesture::Middle(k) => {
                if self.over_tab(k, e.position) {
                    self.run(Cmd::Close(k, Scope::One), w, cx)
                }
            }
            Gesture::Tab {
                key, drag: None, ..
            } => {
                if self.over_tab(key, e.position) {
                    self.run(Cmd::Tab(key), w, cx)
                }
            }
            Gesture::Tab {
                key, drag: Some(_), ..
            } => {
                if let Some(target) = self.target(key, e.position, e.modifiers.shift) {
                    if !matches!(target.action, Drop::Insert(_))
                        || self
                            .layout
                            .owner(key)
                            .is_some_and(|(r, _)| r.id != target.id)
                    {
                        for t in &mut self.tabs {
                            let width = t.pages.scroll.bounds().size.width;
                            if width > px(0.) {
                                if let Some(pdf) = &t.pdf {
                                    t.pages.zoom.pending = t.pages.remember(&pdf.pages);
                                }
                                if t.pages.zoom.manual.is_none() {
                                    t.pages.retained_width.get_or_insert(width);
                                }
                                t.pages.settled_width.set(None);
                            }
                        }
                    }
                    self.layout.relocate(key, target.id, target.action);
                    if !self.preview_busy(key) {
                        self.focus_view(w, cx);
                    }
                }
                cx.stop_propagation()
            }
        }
        cx.notify()
    }
    fn label(&self, key: Key) -> String {
        if key == Key::Settings {
            return "AI 设置".into();
        }
        if key == Key::Relations {
            return "会话关系".to_owned();
        }
        if key == Key::History {
            return "AI 会话历史".to_string();
        }
        if let Key::Chat(i) = key {
            return self.ai.title(i);
        }
        let t = &self.tabs[key.index()];
        if key.preview() {
            let label = if storage::tex(&t.doc.path) {
                format!("预览 · {}", t.name())
            } else {
                t.name()
            };
            if Self::warn_preview(t) {
                format!("{label} ⚠")
            } else {
                label
            }
        } else {
            t.name()
        }
    }
    pub fn drag_overlay(&self, w: &Window) -> Option<Div> {
        let Gesture::Tab {
            key,
            drag: Some((pos, shift)),
            ..
        } = self.gesture?
        else {
            return None;
        };
        let p = self.p;
        let mut layer = div().absolute().inset_0();
        if let Some(t) = self.target(key, pos, shift) {
            let insert = matches!(t.action, Drop::Insert(_));
            let pad = px(if insert { 0. } else { 3. });
            layer = layer.child(
                div()
                    .absolute()
                    .top(t.cue.top() + pad)
                    .left(t.cue.left() + pad)
                    .w((t.cue.size.width - pad * 2.).max(px(0.)))
                    .h((t.cue.size.height - pad * 2.).max(px(0.)))
                    .bg(p.accent)
                    .opacity(if insert { 0.95 } else { 0.23 }),
            )
        }
        Some(
            layer.child(
                div()
                    .absolute()
                    .top((pos.y + px(16.)).min(w.viewport_size().height - px(32.)))
                    .left((pos.x + px(14.)).min(w.viewport_size().width - px(160.)))
                    .max_w(px(220.))
                    .truncate()
                    .rounded_md()
                    .shadow_md()
                    .bg(p.raised)
                    .border_1()
                    .border_color(p.line)
                    .px_3()
                    .py_1()
                    .child(self.label(key)),
            ),
        )
    }
    fn preview_busy(&mut self, key: Key) -> bool {
        let Some(task) = &mut self.building else {
            return false;
        };
        task.preview = None;
        if self.message == QUEUED {
            self.message.clear();
        }
        let Key::Preview(index) = key else {
            return false;
        };
        if self.project.active_entry == Some(index) {
            return false;
        }
        // A tab request focuses its pane immediately. Keep the current PDF
        // visible until the worker exits. An eye may also open a closed tab.
        let owner = self.layout.owner(key).map(|(r, g)| (r.id, g.active));
        if let Some((_, active)) = owner {
            self.layout.focused = Some(active);
        }
        task.preview = Some(QueuedPreview {
            index,
            owner: owner.map(|(id, _)| id),
        });
        self.message = QUEUED.into();
        true
    }
    pub(crate) fn finish_preview(
        &mut self,
        queued: Option<QueuedPreview>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.message.as_str(), QUEUED | CLOSING_BUSY) {
            self.message.clear();
        }
        let Some(queued) = queued else { return };
        let key = Key::Preview(queued.index);
        if self.layout.owner(key).map(|(r, _)| r.id) != queued.owner {
            return;
        }
        if let Some(id) = queued.owner
            && self
                .layout
                .focused
                .and_then(|k| self.layout.owner(k))
                .is_none_or(|(r, _)| r.id != id)
        {
            return;
        }
        self.activate(key, w, cx);
    }
    fn select_preview(&mut self, i: usize) {
        if self.project.active_entry.replace(i) == Some(i) {
            return;
        }
        let t = &mut self.tabs[i];
        if let Some(pdf) = &mut t.pdf
            && pdf.revision != t.revision
        {
            // Switching previews records the warning on that instance. Keep
            // its last good PDF for export until a new result replaces it.
            pdf.revision = u64::MAX;
        }
    }

    // Keep tab targets and the splitters stationary while switching entries.
    pub(crate) fn preview_status(&self) -> Option<String> {
        let Key::Preview(i) = self.layout.focused? else {
            return None;
        };
        let t = self.tabs.get(i)?;
        let name = t
            .doc
            .path
            .strip_prefix(&self.project.root)
            .unwrap_or(&t.doc.path);
        let suffix = match &t.pdf {
            None => " · 尚未编译",
            Some(pdf) if pdf.revision != t.revision || t.failed => " · 结果已过期，请重新编译",
            _ => "",
        };
        Some(format!("当前预览：{}{suffix}", name.display()))
    }
    pub fn activate(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        if self.preview_busy(key) {
            cx.notify();
            return;
        }
        self.layout.open(key);
        self.focus_view(w, cx)
    }
    pub fn focus_view(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.ai.tray = None;
        if let Some(t) = self.current()
            && t.sequence.multiple()
        {
            let key = Key::Source(self.active);
            if self.layout.owner(key).is_none_or(|(_, g)| g.active != key) {
                t.sequence.hide_multi(&t.editor, cx);
            }
        }
        self.update_composer_source();
        if let Some(key) = self.layout.focused {
            self.restore_follow(key, w, cx)
        }
        if matches!(self.layout.focused, Some(Key::Settings | Key::Relations)) {
            w.focus(&self.focus, cx)
        } else if self.layout.focused == Some(Key::History) {
            self.focus_library(w, cx)
        } else if let Some(Key::Chat(i)) = self.layout.focused {
            self.ai.focus(i, w, cx);
        } else if let Some(key) = self.layout.focused {
            self.active = key.index();
            if key.preview() {
                self.select_preview(self.active)
            }
            let t = &self.tabs[self.active];
            if key.preview() {
                t.pages.focus.focus(w, cx)
            } else {
                t.editor.read(cx).focus_handle(cx).focus(w, cx)
            }
        } else {
            w.focus(&self.focus, cx)
        }
        w.set_window_title(&self.caption());
        cx.notify()
    }
    pub fn close_views(&mut self, key: Key, scope: Scope, w: &mut Window, cx: &mut Context<Self>) {
        if self.building.is_some() {
            self.message = CLOSING_BUSY.into();
            return;
        }
        if !self.finish_history_rename(cx) {
            return;
        }
        let closed = self.layout.close(key, scope);
        if self
            .project
            .active_entry
            .is_some_and(|i| closed.contains(&Key::Preview(i)))
        {
            self.follow.cancel();
            // If all previews close the last entry still owns the compile
            // command. Its position and PDF are kept for reopening.
            if let Some(entry) = self.layout.first_preview() {
                self.select_preview(entry)
            }
        }
        for k in closed {
            if k == Key::Settings {
                self.close_profiles();
                continue;
            }
            if k == Key::Relations {
                continue;
            }
            if k == Key::History {
                self.close_library();
                continue;
            }
            if let Key::Chat(i) = k {
                if let Err(e) = self.ai.save_position(i, cx) {
                    self.message = format!("阅读位置未保存。{e:#}")
                }
                self.ai.close(i);
                continue;
            }
            let t = &mut self.tabs[k.index()];
            if k.preview() {
                t.pages.temporary_inversion = false
            } else {
                t.sequence.hide_multi(&t.editor, cx);
                if !t.dirty {
                    continue;
                }
                self.message = "标签已关闭 · 未保存内容仍保留，重新打开可继续编辑".into()
            }
        }
        self.focus_view(w, cx)
    }
    fn tab_items(&self, g: &Group, cx: &Context<Self>) -> impl IntoElement {
        let p = self.p;
        div()
            .id("tabs")
            .flex()
            .flex_shrink_0()
            .overflow_x_scroll()
            .track_scroll(&g.strip)
            .h(px(32.))
            .w_full()
            .bg(p.panel)
            .children(g.keys.iter().map(|&key| {
                let i = key.index();
                let id = i * 6
                    + match key {
                        Key::Source(_) => 0,
                        Key::Preview(_) => 1,
                        Key::Chat(_) => 2,
                        Key::History => 3,
                        Key::Settings => 4,
                        Key::Relations => 5,
                    };
                let preview =
                    if matches!(key, Key::Source(_)) && storage::tex(&self.tabs[i].doc.path) {
                        self.entry_for(i)
                    } else {
                        None
                    };
                let selected = key == g.active;
                div()
                    // Drop the old hover timer when switching tabs.
                    .id((if selected { "selected-tab" } else { "tab" }, id))
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .h_full()
                    .border_r_1()
                    .border_color(p.line)
                    .text_size(px(13.))
                    .text_color(p.muted)
                    .when(selected, |d| {
                        d.relative().bg(p.bg).text_color(p.ink).child(
                            div().absolute().top_0().left_0().w_full().h(px(2.)).bg(
                                if self.layout.focused == Some(key) {
                                    p.accent
                                } else {
                                    p.muted
                                },
                            ),
                        )
                    })
                    .hover(move |d| d.text_color(p.ink))
                    .when_some(self.ai.tab_indicator(key, cx), |d, dot| d.child(dot))
                    .child(div().max_w(px(220.)).truncate().child(self.label(key)))
                    .tooltip({
                        let weak = cx.weak_entity();
                        move |w, cx| {
                            let title = weak
                                .upgrade()
                                .map(|view| view.read(cx).tab_hint(key))
                                .unwrap_or_default();
                            gpui_component::tooltip::Tooltip::new(title).build(w, cx)
                        }
                    })
                    .when_some(preview, |d, entry| {
                        let opened = self.layout.owner(Key::Preview(entry)).is_some();
                        d.child(
                            div()
                                .id(("eye", i))
                                .tooltip({
                                    let weak = cx.weak_entity();
                                    move |w, cx| {
                                        let title = weak
                                            .upgrade()
                                            .and_then(|view| {
                                                view.read(cx).tabs.get(entry).map(Tab::name)
                                            })
                                            .unwrap_or_default();
                                        let action = if opened {
                                            "显示已打开的预览"
                                        } else {
                                            "打开预览"
                                        };
                                        gpui_component::tooltip::Tooltip::new(format!(
                                            "{action} · {title}"
                                        ))
                                        .build(w, cx)
                                    }
                                })
                                .rounded_sm()
                                .hover(move |d| d.bg(p.hover))
                                .child(
                                    icon(if opened {
                                        IconName::Eye
                                    } else {
                                        IconName::EyeOff
                                    })
                                    .size(px(14.))
                                    .text_color(p.muted),
                                )
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, w, cx| {
                                    cx.stop_propagation();
                                    this.run(Cmd::Tab(Key::Preview(entry)), w, cx)
                                })),
                        )
                    })
                    .child(
                        div()
                            .id(("close", id))
                            .tooltip(|w, cx| {
                                gpui_component::tooltip::Tooltip::new("关闭标签 (Ctrl+F4)")
                                    .build(w, cx)
                            })
                            .size(px(18.))
                            .rounded_sm()
                            .flex()
                            .justify_center()
                            .items_center()
                            .hover(move |d| d.bg(p.hover))
                            .child(if matches!(key, Key::Source(_)) && self.tabs[i].dirty {
                                "●"
                            } else {
                                "×"
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.stop_propagation();
                                this.run(Cmd::Close(key, Scope::One), w, cx)
                            })),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                            if e.click_count == 2
                                && let Key::Chat(i) = key
                            {
                                this.cancel_pointer();
                                this.rename_chat_tab(i, w, cx);
                                cx.stop_propagation();
                                return;
                            }
                            this.gesture = Some(Gesture::Tab {
                                key,
                                start: e.position,
                                drag: None,
                            })
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, _, _| this.gesture = Some(Gesture::Middle(key))),
                    )
                    .on_mouse_up(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                            this.nav.close();
                            this.tab_menu = Some(Popup {
                                key: Subject::Tab(key),
                                version: if let Key::Preview(i) = key {
                                    this.tabs.get(i).and_then(Tab::export_version)
                                } else {
                                    None
                                },
                                pos: e.position,
                                selected: None,
                            });
                            cx.notify()
                        }),
                    )
            }))
    }

    pub fn node_view(&self, n: &Node, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let bounds = n.region.bounds.clone();
        let id = n.region.id;
        let p = self.p;
        let view = div()
            .id(("pane", id))
            .relative()
            .flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                canvas(move |b, _, _| bounds.set(b), |_, _, _, _| {})
                    .absolute()
                    .size_full(),
            );
        match &n.kind {
            Kind::Vacant => view.bg(p.bg).into_any_element(),
            Kind::Leaf(g) => {
                let key = g.active;
                let body = match key {
                    Key::Source(i) => self.source(i, cx),
                    Key::Preview(i) => self.preview(i, cx),
                    Key::Chat(i) => self.chat_view(i, cx),
                    Key::History => self.library_view(cx),
                    Key::Relations => self.relations_view(cx),
                    Key::Settings => self.settings_view(cx),
                };
                view.flex_col()
                    .child(
                        div()
                            .flex()
                            .w_full()
                            .bg(p.panel)
                            .flex_none()
                            .child(self.strip(g, cx))
                            .when_some(
                                if let Key::Chat(i) = key {
                                    Some(i)
                                } else {
                                    None
                                },
                                |d, i| d.child(self.chat_navigation(i, px(width), cx)),
                            ),
                    )
                    .child(
                        body.capture_any_mouse_down(cx.listener(move |this, _, w, cx| {
                            if this.preview_busy(key) {
                                w.prevent_default();
                                cx.stop_propagation();
                                cx.notify();
                                return;
                            }
                            if this.layout.focused != Some(key) {
                                this.layout.focused = Some(key);
                                if let Key::Chat(i) = key {
                                    this.ai.select(i)
                                } else if !matches!(
                                    key,
                                    Key::History | Key::Relations | Key::Settings
                                ) {
                                    this.active = key.index();
                                }
                                if key.preview() {
                                    this.select_preview(key.index())
                                }
                                cx.notify()
                            }
                        })),
                    )
                    .into_any_element()
            }
            Kind::Split {
                rows,
                share,
                children,
            } => {
                let part = |weight: f32| {
                    let mut cell = div().min_w_0().min_h_0().flex_basis(px(0.));
                    cell.style().flex_grow = Some(weight);
                    cell
                };
                let axis_rows = *rows;
                let region = n.region.clone();
                let focus = region.divider.get_or_init(|| cx.focus_handle()).clone();
                let split = div()
                    .id(("split", id))
                    .track_focus(&focus)
                    .tab_index(0)
                    .on_key_down(cx.listener(move |ws, e: &KeyDownEvent, w, cx| {
                        let delta = match (axis_rows, e.keystroke.key.as_str()) {
                            (true, "up") | (false, "left") => -10.,
                            (true, "down") | (false, "right") => 10.,
                            _ => return,
                        };
                        let Some(node) = ws.layout.root.as_mut().and_then(|r| r.node(id)) else {
                            return;
                        };
                        let Kind::Split { share, .. } = node.kind else {
                            return;
                        };
                        let b = region.bounds.get();
                        let mut pos = b.center();
                        if axis_rows {
                            pos.y = b.top() + (b.size.height - px(4.)) * share + px(2. + delta);
                        } else {
                            pos.x = b.left() + (b.size.width - px(4.)) * share + px(2. + delta);
                        }
                        ws.resize(id, pos);
                        w.prevent_default();
                        cx.stop_propagation();
                        cx.notify()
                    }))
                    .flex_shrink_0()
                    .bg(p.line)
                    .hover(move |d| d.bg(p.accent))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, w, cx| {
                            focus.focus(w, cx);
                            this.gesture = Some(Gesture::Resize(id));
                            cx.stop_propagation()
                        }),
                    );
                let split = if *rows {
                    split.h(px(4.)).w_full().cursor_row_resize()
                } else {
                    split.w(px(4.)).h_full().cursor_col_resize()
                };
                view.when(*rows, |d| d.flex_col())
                    .child(part(*share).child(self.node_view(
                        &children[0],
                        if *rows { width } else { (width - 4.) * share },
                        cx,
                    )))
                    .child(split)
                    .child(part(1. - share).child(self.node_view(
                        &children[1],
                        if *rows {
                            width
                        } else {
                            (width - 4.) * (1. - share)
                        },
                        cx,
                    )))
                    .into_any_element()
            }
        }
    }
    pub fn file_popup(&mut self, index: Option<usize>, pos: Pos, cx: &mut Context<Self>) {
        self.nav.close();
        self.tab_menu = Some(Popup {
            key: Subject::File(index),
            version: None,
            pos,
            selected: None,
        });
        cx.notify()
    }
    fn popup_rows(
        &self,
        subject: Subject,
        version: Option<export::Version>,
    ) -> Vec<(&'static str, Cmd, bool)> {
        let key = match subject {
            Subject::Tab(k) => k,
            Subject::File(i) => return self.file_commands(i),
        };
        let mut rows = vec![];
        if key.preview() {
            rows.push((
                export::label(version),
                Cmd::Export(key.index(), version.map(std::sync::Arc::new)),
                version.is_some(),
            ))
        }

        if let Some((_, g)) = self.layout.owner(key) {
            for (name, scope) in [
                ("全部关闭", Scope::All),
                ("关闭其他标签", Scope::Others),
                ("关闭左侧标签", Scope::Left),
                ("关闭右侧标签", Scope::Right),
            ] {
                rows.push((
                    name,
                    Cmd::Close(key, scope),
                    !g.range(key, scope).is_empty(),
                ))
            }
        }
        rows
    }
    pub fn popup_key(&mut self, k: &str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(mut popup) = self.tab_menu else {
            return;
        };
        let rows = self.popup_rows(popup.key, popup.version);
        let enabled: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, row)| row.2.then_some(i))
            .collect();
        let index = enabled.iter().position(|&i| popup.selected == Some(i));
        let n = enabled.len();
        if n == 0 {
            return;
        }
        popup.selected = match k {
            "home" => enabled.first().copied(),
            "end" => enabled.last().copied(),
            "down" => Some(enabled[index.map_or(0, |i| (i + 1) % n)]),
            "up" => Some(enabled[index.map_or(n - 1, |i| (i + n - 1) % n)]),
            "enter" | "space" => {
                if let Some(i) = index {
                    self.run(rows[enabled[i]].1.clone(), w, cx)
                }
                return;
            }
            _ => return,
        };
        self.tab_menu = Some(popup);
    }
    pub fn tab_popup(&self, popup: Popup, w: &Window, cx: &Context<Self>) -> impl IntoElement {
        let Popup {
            pos,
            key,
            selected,
            version,
        } = popup;
        let p = self.p;
        let rows = self.popup_rows(key, version);
        let size = w.viewport_size();
        div()
            .absolute()
            .occlude()
            .id("tab-popup")
            .w(px(212.))
            .left(pos.x.min(size.width - px(216.)).max(px(0.)))
            .top(
                pos.y
                    .min(size.height - px(rows.len() as f32 * 28. + 12.))
                    .max(px(0.)),
            )
            .bg(p.raised)
            .rounded_md()
            .border_1()
            .border_color(p.line)
            .shadow_md()
            .p_1()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.tab_menu = None;
                cx.notify()
            }))
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(i, (name, cmd, enabled))| {
                        div()
                            .id(("tab-action", i))
                            .flex()
                            .items_center()
                            .h(px(28.))
                            .rounded_sm()
                            .px_2()
                            .text_size(px(13.))
                            .when(matches!(cmd, Cmd::Export(..)), |d| {
                                d.border_b_1().border_color(p.line)
                            })
                            .child(name)
                            .when(!enabled, |d| d.text_color(p.disabled))
                            .when(enabled, |d| {
                                d.when(selected == Some(i), |d| d.bg(p.hover))
                                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                        if let Some(menu) = &mut this.tab_menu
                                            && menu.selected != Some(i)
                                        {
                                            menu.selected = Some(i);
                                            cx.notify()
                                        }
                                    }))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.run(cmd.clone(), w, cx)
                                    }))
                            })
                    }),
            )
    }
}
