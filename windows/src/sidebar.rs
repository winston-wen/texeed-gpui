//! Keep the text search shared with labels. Bookmark filtering has its own
//! expansion state, discarded on clearing the query.
mod heading;
use super::*;
use gpui_component::{
    Sizable,
    input::{Input, InputEvent, InputState},
    tooltip::Tooltip,
};
use gpui_kit_assets::IconName;
use latex::catalog::{Catalog, Row};
use std::{
    ops::Range,
    time::{Duration, Instant},
};

pub const DEFAULT_WIDTH: f32 = 294.;
#[derive(Clone, Copy)]
pub struct Drag {
    pub initial: f32,
    from: f32,
    start: Pixels,
    max: f32,
}
impl Drag {
    pub fn width(self, x: Pixels) -> f32 {
        (self.from + f32::from(x - self.start)).clamp(242., self.max)
    }
}
#[derive(Default)]
pub struct Index {
    pub dirty: bool,
    data: Arc<Catalog>,
    job: Option<Task<()>>,
    loading: bool,
    mode: Option<(usize, Option<usize>)>,
    inputs: Option<[Entity<InputState>; 2]>,
    _subs: Vec<Subscription>,
    query: [String; 2],
    scroll: UniformListScrollHandle,
    tree: Tree,
    focus: Option<FocusHandle>,
    selected: Option<usize>,
    last_click: Option<(usize, bool)>,
    hold: Option<heading::Hold>,
    suppress: Option<usize>,
}
type NodeId = (Arc<PathBuf>, u32, Arc<str>);
#[derive(Default)]
struct Tree {
    rows: Vec<Row>,
    parents: Vec<Option<usize>>,
    visible: Vec<usize>,
    matched: Vec<bool>,
    folded: [HashSet<NodeId>; 3],
    slot: usize,
    hierarchy: bool,
    headings: std::collections::HashMap<Arc<PathBuf>, Vec<usize>>,
    todos: Vec<Row>,
    marked: HashSet<usize>,
}
impl Tree {
    fn id(&self, i: usize) -> NodeId {
        let r = &self.rows[i];
        (r.path.clone(), r.line, r.title.clone())
    }
    fn load(&mut self, side: usize, rows: Vec<Row>, query: &str) {
        self.rows = rows;
        self.hierarchy = matches!(side, 0 | 3);
        self.parents.clear();
        let mut stack: Vec<usize> = vec![];
        let filter = if side == 3 {
            query.trim().to_lowercase()
        } else {
            String::new()
        };
        self.slot = if side != 3 {
            0
        } else if filter.is_empty() {
            1
        } else {
            2
        };
        if side == 3 {
            self.folded[2].clear()
        }
        self.matched.clear();
        for (i, row) in self.rows.iter().enumerate() {
            self.matched.push(
                filter.is_empty()
                    || row.title.to_lowercase().contains(&filter)
                    || row.detail.to_lowercase().contains(&filter),
            );
            if matches!(side, 0 | 3) {
                while stack.last().is_some_and(|&j| {
                    self.rows[j].level >= row.level || (side == 0 && self.rows[j].path != row.path)
                }) {
                    stack.pop();
                }
                self.parents.push(stack.last().copied());
                stack.push(i);
            } else {
                self.parents.push(None)
            }
        }
        for i in (0..self.rows.len()).rev() {
            if self.matched[i]
                && let Some(p) = self.parents[i]
            {
                self.matched[p] = true
            }
        }
        self.refresh()
    }
    fn branch(&self, i: usize) -> bool {
        self.parents.get(i + 1) == Some(&Some(i))
    }
    fn collapsed(&self, i: usize) -> bool {
        self.folded[self.slot].contains(&self.id(i))
    }
    fn set(&mut self, i: usize, fold: bool) {
        let key = self.id(i);
        if fold {
            self.folded[self.slot].insert(key);
        } else {
            self.folded[self.slot].remove(&key);
        }
        self.refresh()
    }
    fn all(&mut self, fold: bool) {
        self.folded[self.slot].clear();
        if fold {
            for i in 0..self.rows.len() {
                if self.branch(i) {
                    let id = self.id(i);
                    self.folded[self.slot].insert(id);
                }
            }
        }
        self.refresh()
    }
    fn refresh(&mut self) {
        self.visible.clear();
        self.headings.clear();
        self.marked.clear();
        let mut shown = vec![false; self.rows.len()];
        for i in 0..self.rows.len() {
            if self.matched[i] && self.parents[i].is_none_or(|p| shown[p]) {
                self.visible.push(i);
                if self.hierarchy {
                    self.headings
                        .entry(self.rows[i].path.clone())
                        .or_default()
                        .push(i);
                }
                shown[i] = !self.branch(i) || !self.collapsed(i)
            }
        }
        for rows in self.headings.values_mut() {
            rows.sort_by_key(|&i| self.rows[i].line)
        }
        for todo in &self.todos {
            if let Some(i) = self.owner(&todo.path, todo.line) {
                self.marked.insert(i);
            }
        }
    }
    fn owner(&self, path: &PathBuf, line: u32) -> Option<usize> {
        let ids = self.headings.get(path)?;
        let n = ids.partition_point(|&i| self.rows[i].line <= line);
        n.checked_sub(1).map(|j| ids[j])
    }
    fn viewport(&self, path: &PathBuf, range: Range<usize>) -> HashSet<usize> {
        let mut marked = HashSet::new();
        if let Some(ids) = self.headings.get(path)
            && !range.is_empty()
        {
            let start = ids
                .partition_point(|&i| self.rows[i].line as usize <= range.start)
                .saturating_sub(1);
            let end = ids.partition_point(|&i| (self.rows[i].line as usize) < range.end);
            for &i in &ids[start..end] {
                let mut parent = self.parents[i];
                while let Some(j) = parent {
                    marked.remove(&j);
                    parent = self.parents[j]
                }
                marked.insert(i);
            }
        }
        marked
    }
}
impl Index {
    pub fn new(w: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let inputs = ["搜索项目中的文字或标签", "搜索书签…"]
            .map(|label| cx.new(|cx| InputState::new(w, cx).placeholder(label)));
        let subs = inputs
            .iter()
            .enumerate()
            .map(|(i, field)| {
                cx.subscribe(field, move |ws, field, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        let index = &mut ws.project.index;
                        index.query[i] = field.read(cx).value().to_string();
                        index.mode = None;
                        index.scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify()
                    }
                })
            })
            .collect();
        Self {
            inputs: Some(inputs),
            _subs: subs,
            focus: Some(cx.focus_handle()),
            dirty: true,
            ..Self::default()
        }
    }
    pub fn catalog(&self) -> &Catalog {
        &self.data
    }
    pub fn focus_query(&self, w: &mut Window, cx: &mut App) {
        if let Some(fields) = &self.inputs {
            fields[0].read(cx).focus_handle(cx).focus(w, cx)
        }
    }
    pub fn clear_bookmark_filter(&self, w: &mut Window, cx: &mut App) -> bool {
        if let Some(fields) = &self.inputs
            && !self.query[1].is_empty()
            && fields[1].read(cx).focus_handle(cx).is_focused(w)
        {
            fields[1].update(cx, |e, cx| e.clean(w, cx));
            return true;
        }
        false
    }
}
impl Workspace {
    pub fn refresh_index(&mut self, cx: &mut Context<Self>) {
        if self.tabs.is_empty() || (!self.project.index.dirty && (self.side == 1 || !self.sidebar))
        {
            return;
        }
        let side = if self.sidebar { self.side } else { 1 };
        let index = self.editor_index().unwrap_or(self.active);
        let active = &self.tabs[index].doc.path;
        let mode = (
            side,
            (side == 0 && storage::markdown(active)).then_some(index),
        );
        let index = &mut self.project.index;
        if !index.dirty && index.mode == Some(mode) {
            return;
        }
        let changed = index.mode != Some(mode);
        let reload = index.dirty || index.loading;
        index.loading = reload;
        let active = active.clone();
        let root = self.project.root.clone();
        let buffers = reload.then(|| {
            self.tabs
                .iter()
                .map(|t| (t.doc.path.clone(), t.editor.read(cx).text().clone()))
                .collect()
        });
        let mut data = index.data.clone();
        let query = index.query[usize::from(side == 3)].clone();
        if changed {
            index.tree.load(side, vec![], "");
            index.last_click = None;
            index.selected = None;
            index.scroll.scroll_to_item(0, ScrollStrategy::Top)
        }
        index.mode = Some(mode);
        let delay = if reload && !changed { 100 } else { 0 };
        index.job = Some(cx.spawn(async move |ws, cx| {
            if delay > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await
            }
            let (data, rows, query, todos) = cx
                .background_spawn(async move {
                    if let Some(buffers) = buffers {
                        data = Arc::new(data.update(&root, buffers))
                    }
                    let rows = data.rows(side, &active, &query);
                    let todos = if side == 0 && !storage::markdown(&active) {
                        data.rows(5, &active, "")
                    } else {
                        vec![]
                    };
                    (data, rows, query, todos)
                })
                .await;
            let _ = ws.update(cx, |ws, cx| {
                let index = &mut ws.project.index;
                index.data = data;
                index.tree.todos = todos;
                index.stop_title();
                index.tree.load(side, rows, &query);
                index.selected = None;
                index.last_click = None;
                index.loading = false;
                index.job = None;
                cx.notify()
            });
        }));
        index.dirty = false;
    }

    fn index_jump(&mut self, i: usize, w: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.project.index.tree.rows.get(i) else {
            return;
        };
        let path = row.path.clone();
        let line = row.line;
        self.navigation = None;
        let outline = matches!(self.side, 0 | 3);
        if outline && self.outline_preview(&path, line, w, cx) {
            return;
        }
        self.index_source(&path, line, outline, w, cx)
    }
    pub(crate) fn index_source(
        &mut self,
        path: &Path,
        line: u32,
        outline: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Err(e) = self.open_source(path, w, cx) {
            self.message = format!("{e:#}");
            cx.notify();
            return;
        }
        self.run(Cmd::Jump(line), w, cx);
        if self.tabs[self.active].instant() {
            self.markdown_caret(self.active, w, cx)
        } else if outline {
            // Repeated navigation must resynchronize a manually scrolled
            // preview even if neither the caret nor the viewport changed.
            self.center_outline(line, w, cx);
        }
    }
    fn index_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let state = &mut self.project.index;
        let Some(id) = state.selected else { return };
        let tree = &mut state.tree;
        let Some(at) = tree.visible.iter().position(|&n| n == id) else {
            return;
        };
        let mut next = at;
        match e.keystroke.key.as_str() {
            "enter" => {
                cx.stop_propagation();
                self.index_jump(id, w, cx);
                return;
            }
            "down" => next = (at + 1).min(tree.visible.len() - 1),
            "up" => next = at.saturating_sub(1),
            "left" if tree.branch(id) && !tree.collapsed(id) => tree.set(id, true),
            "left" => {
                if let Some(parent) = tree.parents[id] {
                    next = tree.visible.binary_search(&parent).unwrap_or(at)
                }
            }
            "right" if tree.branch(id) => {
                if tree.collapsed(id) {
                    tree.set(id, false)
                } else if tree
                    .visible
                    .get(at + 1)
                    .is_some_and(|&n| tree.parents[n] == Some(id))
                {
                    next = at + 1
                }
            }
            "home" => next = 0,
            "end" => next = tree.visible.len() - 1,
            _ => return,
        }
        state.selected = Some(tree.visible[next]);
        state.scroll.scroll_to_item(next, ScrollStrategy::Top);
        cx.stop_propagation();
        cx.notify()
    }
    fn viewport_marks(&self, cx: &App) -> HashSet<usize> {
        if !matches!(self.side, 0 | 3) {
            return HashSet::new();
        }
        let Some(tab) = self.editor_tab() else {
            return HashSet::new();
        };
        let range = if let Some(page) = tab.markdown.as_ref().filter(|p| p.instant) {
            page.visible_lines()
        } else {
            tab.editor.read(cx).visible_row_range()
        };
        self.project
            .index
            .tree
            .viewport(&tab.doc.path, range.unwrap_or(0..0))
    }
    fn index_row(
        &self,
        at: usize,
        marks: &HashSet<usize>,
        w: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.p;
        let state = &self.project.index;
        let tree = &state.tree;
        let i = tree.visible[at];
        let r = &tree.rows[i];
        let outline = matches!(self.side, 0 | 3);
        let tip = if outline {
            format!(
                "{}\n{}:{}",
                r.title,
                r.path
                    .strip_prefix(&self.project.root)
                    .unwrap_or(&r.path)
                    .display(),
                r.line + 1
            )
        } else {
            r.detail.to_string()
        };
        let mut depth = 0;
        let mut parent = tree.parents[i];
        while let Some(j) = parent {
            depth += 1;
            parent = tree.parents[j]
        }
        let selected =
            state.selected == Some(i) && state.focus.as_ref().is_some_and(|h| h.is_focused(w));
        let clipped = std::rc::Rc::new(std::cell::Cell::new(false));
        let right = clipped.clone();
        let position = format!(
            "{}:{}",
            r.path.file_name().unwrap_or_default().to_string_lossy(),
            r.line + 1
        );
        let current = outline
            && self.editor_tab().is_some_and(|t| {
                tree.owner(&t.doc.path, t.editor.read(cx).cursor_position().line) == Some(i)
            });
        div()
            .id(("index-row", i))
            .flex()
            .w_full()
            .rounded_sm()
            .cursor_pointer()
            .h(px(if outline { 28. } else { 46. }))
            .px_2()
            .text_size(px(13.))
            .text_color(p.ink)
            .when(outline, |d| {
                d.items_center()
                    .pl(px(5. + depth.min(9) as f32 * 14.))
                    .child(
                        div()
                            .id(("heading-fold", i))
                            .flex_none()
                            .w(px(18.))
                            .h_full()
                            .flex()
                            .items_center()
                            .when(tree.branch(i), |d| {
                                let collapsed = tree.collapsed(i);
                                d.tooltip(move |w, cx| {
                                    Tooltip::new(if collapsed {
                                        "展开子标题"
                                    } else {
                                        "折叠子标题"
                                    })
                                    .build(w, cx)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    let index = &mut this.project.index;
                                    if index.tree.branch(i) {
                                        index.tree.set(i, !collapsed);
                                        cx.notify();
                                    }
                                }))
                                .child(
                                    editor::icon(if tree.collapsed(i) {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .text_color(p.muted),
                                )
                            }),
                    )
            })
            .when(!outline, |d| d.flex_col().justify_center().gap(px(2.)))
            .hover(move |d| d.bg(p.hover))
            .when(selected || marks.contains(&i), |d| {
                d.bg(p.selected).text_color(p.accent)
            })
            .when(self.side == 0, |d| {
                let level = if storage::markdown(&r.path) {
                    r.level as usize
                } else {
                    depth + 1
                };
                d.child(
                    div()
                        .id(("level-badge", i))
                        .tooltip(|w, cx| Tooltip::new("标题层级").build(w, cx))
                        .w(px(21.))
                        .h(px(16.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(10.))
                        .rounded_sm()
                        .border_1()
                        .border_color(p.line)
                        .text_color(p.muted)
                        .mr_1()
                        .child(format!("h{level}")),
                )
            })
            .when(tree.marked.contains(&i), |d| {
                d.child(
                    div()
                        .id(("todo-dot", i))
                        .tooltip(|w, cx| Tooltip::new("此章节有待办事项").build(w, cx))
                        .size(px(5.))
                        .rounded_full()
                        .bg(p.heading)
                        .mr_1(),
                )
            })
            .when(current, |d| {
                d.child(
                    div()
                        .id(("active-heading", i))
                        .tooltip(|w, cx| Tooltip::new("光标所在章节").build(w, cx))
                        .text_color(p.accent)
                        .text_size(px(12.))
                        .mr_1()
                        .child("✎"),
                )
            })
            .when(outline, |d| {
                d.child(state.title(i, clipped.clone(), p.muted))
            })
            .when(!outline, |d| {
                d.child(div().min_w_0().truncate().child(r.title.to_string()))
            })
            .when(!outline, |d| {
                d.child(
                    div()
                        .truncate()
                        .text_size(px(11.))
                        .text_color(p.muted)
                        .child(position),
                )
            })
            .when(!tip.is_empty() && !state.held(i), |d| {
                d.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, w, cx| {
                    let index = &mut this.project.index;
                    index.begin(i, MouseButton::Left, clipped.get(), cx);
                    index.selected = Some(i);
                    if let Some(f) = &index.focus {
                        f.focus(w, cx)
                    }
                    cx.notify()
                }),
            )
            .when(outline, |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        this.project
                            .index
                            .begin(i, MouseButton::Right, right.get(), cx);
                    }),
                )
            })
            .on_click(cx.listener(move |this, e: &ClickEvent, w, cx| {
                let state = &mut this.project.index;
                if i >= state.tree.rows.len() {
                    return;
                }
                if outline {
                    if e.click_count() == 2 {
                        if let Some((last, old)) = state.last_click.take()
                            && last == i
                        {
                            state.tree.set(i, old)
                        }
                    } else {
                        if state.suppress.take() == Some(i) {
                            return;
                        }
                        if state.tree.branch(i) {
                            let old = state.tree.collapsed(i);
                            state.last_click = Some((i, old));
                            state.tree.set(i, !old);
                            cx.notify()
                        }
                        return;
                    }
                }
                this.index_jump(i, w, cx)
            }))
    }
    pub fn sidebar_width(&self, width: f32) -> f32 {
        if self.sidebar && width >= 545. {
            self.project
                .sidebar_width
                .clamp(242., (width - 300.).clamp(242., 1000.))
        } else {
            42.
        }
    }
    pub fn sidebar_panel(&self, window_width: f32, cx: &mut Context<Self>) -> Div {
        let initial = self.project.sidebar_width;
        let from = self.sidebar_width(window_width);
        let p = self.p;
        let dragging = matches!(self.gesture, Some(panes::Gesture::Sidebar(_)));
        div()
            .relative()
            .h_full()
            .flex_none()
            .w(px(from - 42.))
            .child(if self.side == 1 {
                self.file_panel(cx)
            } else {
                self.index_panel(cx)
            })
            .child(
                div()
                    .id("sidebar-splitter")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(4.))
                    .cursor_col_resize()
                    .hover(move |d| d.bg(p.accent))
                    .when(dragging, |d| d.bg(p.accent))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |ws, e: &MouseDownEvent, _, cx| {
                            ws.gesture = Some(panes::Gesture::Sidebar(Drag {
                                initial,
                                from,
                                start: e.position.x,
                                max: (window_width - 300.).clamp(242., 1000.),
                            }));
                            cx.stop_propagation();
                            cx.notify()
                        }),
                    ),
            )
    }
    fn index_panel(&self, cx: &mut Context<Self>) -> Div {
        let state = &self.project.index;
        let p = self.p;
        let mode = self.side;
        let title = [
            "文档大纲",
            "文件",
            "全文搜索",
            "书签",
            "标签与引用",
            "待办事项",
        ][mode];
        let mut header = div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(36.))
            .px_2()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.))
                    .child(title),
            );
        if matches!(mode, 0 | 3) {
            for (id, fold, glyph, tip) in [
                ("expand", false, "﹀", "全部展开"),
                ("collapse", true, "︿", "全部折叠"),
            ] {
                header = header.child(
                    div()
                        .id(id)
                        .size(px(22.))
                        .rounded_sm()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_color(p.muted)
                        .hover(move |d| d.bg(p.hover))
                        .child(glyph)
                        .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let index = &mut this.project.index;
                            index.tree.all(fold);
                            index.selected = None;
                            cx.notify()
                        })),
                )
            }
        }
        let count = state.tree.visible.len();
        let empty = if state.job.is_some() {
            "正在读取…"
        } else {
            match mode {
                0 => "添加章节标题后，大纲会显示在这里",
                2 if state.query[0].trim().is_empty() => "输入文字，在整个项目中查找",
                3 if state.query[1].trim().is_empty() => "文档中暂无书签",
                3 => "没有匹配的书签",
                _ => "暂无条目",
            }
        };
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .w_full()
            .h_full()
            .bg(p.panel)
            .border_r_1()
            .border_color(p.line)
            .px_1()
            .child(header)
            .when(matches!(mode, 2..=4), |d| {
                d.child(
                    div().px_1().mb_2().child(
                        Input::new(&state.inputs.as_ref().unwrap()[usize::from(mode == 3)])
                            .small()
                            .cleanable(mode == 3)
                            .aria_label(if mode == 3 {
                                "搜索书签"
                            } else {
                                "搜索项目中的文字或标签"
                            }),
                    ),
                )
            })
            .when(count == 0, |d| {
                d.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child(empty),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .track_focus(state.focus.as_ref().unwrap())
                    .on_key_down(cx.listener(Self::index_key))
                    .child(
                        uniform_list(
                            ("sidebar-index", mode),
                            count,
                            cx.processor(|this, range: Range<usize>, w, cx| {
                                let marks = this.viewport_marks(cx);
                                range
                                    .filter(|&at| at < this.project.index.tree.visible.len())
                                    .map(|at| this.index_row(at, &marks, w, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&state.scroll)
                        .flex_1()
                        .min_h_0(),
                    )
                    .child(gpui_component::scroll::Scrollbar::vertical(&state.scroll)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn filtered_bookmarks_restore_original_folds() {
        let make = |line: u32, level: i32, title: &str, detail: &str| Row {
            path: Arc::new(PathBuf::from("main.tex")),
            line,
            level,
            title: title.into(),
            rich: None,
            detail: detail.into(),
        };
        let mut tree = Tree::default();
        let data = vec![
            make(0, -1, "Root", "start"),
            make(1, 1, "A", "a"),
            make(2, 2, "B", "needle"),
            make(3, 1, "C", "c"),
        ];
        tree.load(3, data.clone(), "");
        tree.set(1, true);
        assert_eq!(tree.visible, [0, 1, 3]);
        tree.load(3, data.clone(), " NEEdLE ");
        assert_eq!(tree.visible, [0, 1, 2]);
        tree.all(false);
        tree.load(3, data.clone(), "");
        assert_eq!(tree.visible, [0, 1, 3]);
        tree.todos = vec![make(2, 0, "fix", "TODO")];
        tree.load(0, data, "");
        let path = PathBuf::from("main.tex");
        assert_eq!(tree.marked, HashSet::from([2]));
        assert_eq!(tree.owner(&path, 20), Some(3));
        assert_eq!(tree.viewport(&path, 0..4), HashSet::from([2, 3]));
        assert_eq!(tree.visible, [0, 1, 2, 3]);
        tree.all(true);
        assert_eq!(tree.visible, [0]);
        assert_eq!(tree.marked, HashSet::from([0]));
        assert_eq!(tree.viewport(&path, 2..5), HashSet::from([0]));
        tree.all(false);
        assert_eq!(tree.visible, [0, 1, 2, 3])
    }
}
