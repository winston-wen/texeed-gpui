use super::*;
use gpui_component::{
    menu::{PopupMenu, PopupMenuItem},
    tooltip::Tooltip,
};
#[derive(Clone, Copy)]
pub(crate) struct Target {
    slot: usize,
    editor: EntityId,
    revision: u64,
    at: usize,
    row: usize,
    col: usize,
    rows: usize,
    cols: usize,
}
#[derive(Clone, Copy)]
enum Tool {
    Change(Action),
    Resize,
    Copy,
    Cut,
    More,
    Move,
}

impl Target {
    pub(in crate::markdown) fn new(
        slot: usize,
        editor: EntityId,
        revision: u64,
        cells: &[Vec<Range<usize>>],
        at: usize,
    ) -> Option<Self> {
        let (row, col) = address(cells, at)?;
        Some(Self {
            slot,
            editor,
            revision,
            at,
            row,
            col,
            rows: cells.len(),
            cols: cells.first()?.len(),
        })
    }
    pub(crate) fn at(
        ws: &mut Workspace,
        slot: usize,
        pointer: Option<Point<Pixels>>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Self> {
        let tab = &mut ws.tabs[slot];
        let page = tab.markdown.as_mut().filter(|p| p.instant)?;
        let mut at = if let Some(pt) = pointer {
            let (at, true) = page.geometry.nearest(pt)? else {
                return None;
            };
            at
        } else {
            tab.editor.read(cx).cursor()
        };
        let cells = page.doc.table(at)?;
        let selection = tab.editor.read(cx).selected_range();
        let keep = selection.start <= at
            && at <= selection.end
            && address(cells, selection.start).is_some()
            && address(cells, selection.end).is_some();
        if keep && pointer.is_some() {
            at = selection.start
        }
        let target = Self::new(slot, tab.editor.entity_id(), tab.revision, cells, at)?;
        if tab.editor.read(cx).is_editable() {
            page.cell = Some(at);
            if !keep && pointer.is_some() {
                page.select(&tab.editor, at, at, w, cx)
            }
        }
        Some(target)
    }
    fn valid(self, ws: &Workspace) -> bool {
        ws.tabs.get(self.slot).is_some_and(|t| {
            t.editor.entity_id() == self.editor && t.revision == self.revision && t.instant()
        })
    }
    fn run(
        self,
        ws: &mut Workspace,
        tool: Tool,
        pt: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        if !self.valid(ws) {
            return;
        }
        let i = self.slot;
        ws.activate(Key::Source(i), w, cx);
        let tab = &mut ws.tabs[i];
        if !tab.editor.read(cx).is_editable() && !matches!(tool, Tool::Copy) {
            return;
        }
        let page = tab.markdown.as_mut().unwrap();
        page.focused = true;
        tab.sequence.stop(&tab.editor, cx);
        match tool {
            Tool::Resize => ws.pick_table(self.at, Some((self.rows, self.cols)), w, cx),
            Tool::More => ws.source_popup_at(i, Some(pt), Some(self), w, cx),
            Tool::Copy | Tool::Cut => {
                let Some((raw, cut)) = transfer::bounds(&page.doc, self.at) else {
                    return;
                };
                let text = page.text[raw].replace('\n', "\r\n");
                if clipboard::write(w, &text, true, None).is_none() {
                    ws.message = "剪贴板暂时不可用，请重试。".into()
                } else if matches!(tool, Tool::Cut) {
                    page.cell = None;
                    edit(&tab.editor, change(cut, ""), w, cx)
                }
            }
            Tool::Move => page.begin_move(self.at, pt),
            Tool::Change(action) => {
                if !page.apply_structure(&tab.editor, self.at, action, false, w, cx) {
                    ws.message = "无法安全调整表格，请检查源码中的分隔符。".into()
                }
            }
        }
        cx.notify()
    }

    pub(crate) fn menu(
        self,
        mut menu: PopupMenu,
        owner: WeakEntity<Workspace>,
        editable: bool,
        range: bool,
    ) -> PopupMenu {
        use Action::*;
        use Tool::*;
        for (label, shortcut, tool, divider) in [
            ("在上方插入行", "", Change(Above), false),
            ("在下方插入行", "Ctrl+Enter", Change(Below), false),
            ("上移行", "Alt+↑", Change(Row(-1)), false),
            ("下移行", "Alt+↓", Change(Row(1)), false),
            ("删除行", "Ctrl+Shift+Backspace", Change(Remove), false),
            ("在左侧插入列", "", Change(Left), true),
            ("在右侧插入列", "", Change(Right), false),
            ("左移列", "Alt+←", Change(Col(-1)), false),
            ("右移列", "Alt+→", Change(Col(1)), false),
            ("删除列", "", Change(RemoveCol), false),
            ("默认对齐", "", Change(Align(Alignment::Default)), true),
            ("调整表格大小", "", Resize, false),
            ("剪切表格", "", Cut, false),
            ("复制表格", "", Copy, false),
            ("格式化表格源码", "", Change(Format), false),
            ("删除表格", "", Change(Delete), true),
        ] {
            if divider {
                menu = menu.separator()
            }
            let enabled = match tool {
                Change(a) => editable && a.enabled(self.row, self.col, self.rows, self.cols),
                Copy => true,
                _ => editable,
            };
            let label = match tool {
                Change(Remove) if range => format!("删除第 {} 行", self.row + 1),
                Change(RemoveCol) if range => format!("删除第 {} 列", self.col + 1),
                _ => label.to_owned(),
            };
            let host = owner.clone();
            let title = label.clone();
            let item = PopupMenuItem::element(move |_, cx| {
                use gpui_component::ActiveTheme;
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .w_full()
                    .child(title.clone())
                    .child(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .text_size(px(12.))
                            .child(shortcut),
                    )
            })
            .accessibility_label(label)
            .disabled(!enabled)
            .on_click(move |_, w, cx| {
                let host = host.clone();
                w.defer(cx, move |w, cx| {
                    let _ = host.update(cx, |ws, cx| self.run(ws, tool, Point::default(), w, cx));
                })
            });
            menu = menu.item(item)
        }
        menu.scrollable(true).max_h(px(800.))
    }
    pub(in crate::markdown) fn bar(
        self,
        p: Palette,
        owner: WeakEntity<Workspace>,
        alignment: Alignment,
    ) -> impl IntoElement {
        use Alignment::*;
        use Tool::*;
        let mut bar = div()
            .absolute()
            .top(px(-26.))
            .left_0()
            .w_full()
            .h(px(26.))
            .flex()
            .items_center()
            .bg(p.bg)
            .text_color(p.editor)
            .cursor_default()
            .on_mouse_down(MouseButton::Left, |_, w, cx| {
                w.prevent_default();
                cx.stop_propagation()
            });
        for (id, (name, glyph, tool)) in [
            ("调整表格大小", "\u{e80a}", Resize),
            ("左对齐", "\u{e8e4}", Change(Action::Align(Left))),
            ("居中对齐", "\u{e8e3}", Change(Action::Align(Center))),
            ("右对齐", "\u{e8e2}", Change(Action::Align(Right))),
            ("拖动以移动表格", "\u{e7c2}", Move),
            ("剪切表格", "\u{e8c6}", Cut),
            ("更多表格操作", "\u{e712}", More),
            ("删除表格", "\u{e74d}", Change(Action::Delete)),
        ]
        .into_iter()
        .enumerate()
        {
            if matches!(tool, More) {
                bar = bar.child(div().flex_1())
            }
            let host = owner.clone();
            let selected = matches!(tool,Change(Action::Align(a)) if a==alignment);
            let button = div()
                .id(("sheet-tool", id))
                .role(Role::Button)
                .aria_label(name)
                .w(px(28.))
                .min_w_0()
                .h_full()
                .rounded(px(4.))
                .flex()
                .items_center()
                .justify_center()
                .font_family("Segoe Fluent Icons")
                .text_size(px(14.))
                .child(glyph)
                .hover(move |d| d.bg(p.hover))
                .tooltip(move |w, cx| Tooltip::new(name).build(w, cx))
                .when(selected, |d| {
                    d.bg(p.raised)
                        .border_1()
                        .border_color(p.accent)
                        .text_color(p.accent)
                });
            bar = bar.child(if matches!(tool, Move) {
                button.cursor(CursorStyle::ClosedHand).on_mouse_down(
                    MouseButton::Left,
                    move |e, w, cx| {
                        w.prevent_default();
                        cx.stop_propagation();
                        let _ = host.update(cx, |ws, cx| self.run(ws, tool, e.position, w, cx));
                    },
                )
            } else {
                button.cursor_pointer().on_click(move |e, w, cx| {
                    cx.stop_propagation();
                    let _ = host.update(cx, |ws, cx| self.run(ws, tool, e.position(), w, cx));
                })
            })
        }
        bar
    }
    pub(crate) fn ranges(self, tab: &Tab) -> Option<(Range<usize>, Range<usize>)> {
        let doc = &tab.markdown.as_ref()?.doc;
        let cell = doc.table(self.at)?.get(self.row)?.get(self.col)?.clone();
        Some((cell, transfer::bounds(doc, self.at)?.0))
    }
}
