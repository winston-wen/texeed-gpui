use super::*;
use gpui_component::{
    Disableable, WindowExt,
    button::{Button, ButtonVariants},
    h_flex,
    input::{Input, InputState},
    v_flex,
};

struct SizePicker {
    workspace: WeakEntity<Workspace>,
    editor: Entity<EditorState>,
    revision: u64,
    offset: usize,
    original: Option<(usize, usize)>,
    rows: Entity<InputState>,
    columns: Entity<InputState>,
    hover: Option<(usize, usize)>,
    p: Palette,
}
fn valid(rows: usize, cols: usize) -> bool {
    rows > 0 && cols > 0 && rows < 10000 && cols <= 10000 / (rows + 1)
}
fn create(rows: usize, cols: usize) -> String {
    let empty = format!("|{}", "  |".repeat(cols));
    let rules = format!("|{}", " --- |".repeat(cols));
    format!("{empty}\n{rules}{}", format!("\n{empty}").repeat(rows))
}
fn insert(
    doc: &Document,
    text: &str,
    at: usize,
    rows: usize,
    cols: usize,
) -> Option<(String, usize)> {
    let n = doc.line_at(at);
    let r = &doc.lines[n];
    let raw = &text[r.clone()];
    let column = doc.block_column(text, n);
    let content = r.start + flow::Item::parse(raw).map_or(column, |m| m.width);
    let nested = column > 0 && at >= content;
    // Reuse a list marker when inserting before its first word. Only the
    // continuation indentation belongs on later rows and the trailing prose.
    let indent = if nested { column } else { 0 };
    if indent > 32 * 1024 * 1024 / (rows + 3) {
        return None;
    }
    let pad = " ".repeat(indent);
    let gap = format!("\n\n{pad}");
    let before = if at == r.start || nested && at == content {
        ""
    } else {
        &gap
    };
    let after = if at == r.end { "" } else { &gap };
    let mut table = create(rows, cols);
    if nested {
        table = table.replace('\n', &format!("\n{pad}"));
    }
    Some((format!("{before}{table}{after}"), at + before.len() + 2))
}

impl SizePicker {
    fn value(&self, cx: &App) -> (usize, usize) {
        let number = |e: &Entity<InputState>| {
            e.read(cx)
                .value()
                .trim()
                .parse::<usize>()
                .unwrap_or_default()
        };
        (number(&self.rows), number(&self.columns))
    }
    fn accept(&self, rows: usize, cols: usize, w: &mut Window, cx: &mut Context<Self>) {
        if !valid(rows, cols) {
            return;
        }
        w.close_dialog(cx);
        let _ =
            self.workspace.update(cx, |this, cx| {
                let Some(tab) = this.tabs.iter_mut().find(|t| {
                    t.editor == self.editor && t.instant() && t.revision == self.revision
                }) else {
                    return;
                };
                let page = tab.markdown.as_mut().unwrap();
                let at = self.offset;
                if self.original.is_some() {
                    tab.sequence.stop(&tab.editor, cx);
                    if !page.apply_structure(
                        &tab.editor,
                        at,
                        grid::Action::Size(rows + 1, cols),
                        false,
                        w,
                        cx,
                    ) {
                        this.message = "无法安全调整表格，请检查源码中的分隔符。".into()
                    }
                    cx.notify();
                    return;
                }
                let Some((value, new_at)) = insert(&page.doc, &page.text, at, rows, cols) else {
                    this.message = "表格过大。".into();
                    return;
                };
                page.cell = Some(new_at);
                tab.sequence.stop(&tab.editor, cx);
                tab.editor.update(cx, |e, cx| {
                    e.end_undo_group();
                    e.replace_ranges([(at..at, value)], w, cx);
                    e.end_undo_group();
                    e.set_selected_range(new_at..new_at, cx);
                    e.focus(w, cx)
                });
                cx.notify()
            });
    }
}
impl Render for SizePicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.p;
        let (rows, cols) = self.value(cx);
        let ok = valid(rows, cols);
        let (h, w) = self.hover.unwrap_or((rows, cols));
        let mut grid =
            v_flex()
                .gap(px(2.))
                .id("grid")
                .on_hover(cx.listener(|this, over: &bool, _, cx| {
                    if !*over {
                        this.hover = None;
                        cx.notify()
                    }
                }));
        for row in 1..=10 {
            let mut line = h_flex().gap(px(2.));
            for col in 1..=6 {
                line = line.child(
                    div()
                        .id(("table-size", row * 6 + col))
                        .flex_1()
                        .h(px(19.))
                        .rounded_sm()
                        .border_1()
                        .border_color(p.line)
                        .cursor_pointer()
                        .when(row <= h && col <= w, |d| d.bg(p.accent))
                        .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                            if *over {
                                this.hover = Some((row, col));
                                cx.notify()
                            }
                        }))
                        .on_click(cx.listener(move |this, _, w, cx| this.accept(row, col, w, cx))),
                )
            }
            grid = grid.child(line)
        }
        v_flex()
            .gap_2()
            .text_size(px(14.))
            .capture_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "enter" {
                    cx.stop_propagation();
                    w.prevent_default();
                    this.accept(rows, cols, w, cx)
                }
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child("列")
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.columns).aria_label("列")),
                    )
                    .child("数据行")
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.rows).aria_label("数据行")),
                    ),
            )
            .child(div().text_color(p.muted).child("另有一行表头"))
            .child(grid)
            .when(
                ok && self.original.is_some_and(|(h, w)| rows + 1 < h || cols < w),
                |d| d.child(div().text_color(p.error).child("超出新范围的内容将被删除")),
            )
            .when(!ok, |d| {
                d.child(div().text_color(p.error).child("请输入正整数，最多一万格"))
            })
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("cancel")
                            .label("取消")
                            .on_click(|_, w, cx| w.close_dialog(cx)),
                    )
                    .child(
                        Button::new("insert")
                            .label("确定")
                            .primary()
                            .disabled(!ok)
                            .on_click(
                                cx.listener(move |this, _, w, cx| this.accept(rows, cols, w, cx)),
                            ),
                    ),
            )
    }
}
impl Workspace {
    pub fn insert_table(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.current().filter(|t| t.instant()) else {
            return;
        };
        let page = tab.markdown.as_ref().unwrap();
        let e = tab.editor.read(cx);
        let offset = e.cursor();
        if !e.selected_range().is_empty()
            || !e.is_editable()
            || !matches!(
                page.doc.block(page.doc.line_at(offset)),
                Some(Block::Line(_))
            )
        {
            return;
        }
        self.pick_table(offset, None, w, cx)
    }
    pub(super) fn pick_table(
        &self,
        offset: usize,
        original: Option<(usize, usize)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.current().filter(|t| t.instant()) else {
            return;
        };
        let (h, c) = original.unwrap_or((3, 3));
        let columns = cx.new(|cx| InputState::new(w, cx).default_value(c.to_string()));
        let rows = cx
            .new(|cx| InputState::new(w, cx).default_value(h.saturating_sub(1).max(1).to_string()));
        let workspace = cx.weak_entity();
        let picker = cx.new(|cx| {
            for field in [&columns, &rows] {
                cx.subscribe(field, |_: &mut SizePicker, _, e: &input::InputEvent, cx| {
                    if matches!(e, input::InputEvent::Change) {
                        cx.notify()
                    }
                })
                .detach()
            }
            SizePicker {
                workspace,
                rows,
                columns: columns.clone(),
                editor: tab.editor.clone(),
                revision: tab.revision,
                offset,
                original,
                p: self.p,
                hover: None,
            }
        });
        w.open_dialog(cx, move |d, _, _| {
            let choose = picker.clone();
            d.width(px(310.))
                .title(if original.is_some() {
                    "调整表格大小"
                } else {
                    "插入表格"
                })
                .child(picker.clone())
                .on_ok(move |_, w, cx| {
                    choose.update(cx, |this, cx| {
                        let (r, c) = this.value(cx);
                        this.accept(r, c, w, cx)
                    });
                    false
                })
        });
        w.on_next_frame(move |w, cx| {
            columns.update(cx, |e, cx| {
                e.focus(w, cx);
                e.select_all(w, cx)
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn dialog_in_a_list_keeps_the_marker_and_trailing_text() {
        let lead = "- 父\n  1. ";
        let text = format!("{lead}AB");
        let doc = Document::parse(&text);
        for i in 0..=2 {
            let at = lead.len() + i;
            let (table, caret) = insert(&doc, &text, at, 2, 2).unwrap();
            let mut edited = text.clone();
            edited.insert_str(at, &table);
            let parsed = Document::parse(&edited);
            assert_eq!(parsed.table(caret).unwrap()[0][0].start, caret);
            assert_eq!(parsed.list_level(parsed.line_at(caret)), 2);
            assert_eq!(
                edited.lines().filter(|s| s.starts_with("     |")).count(),
                if i == 0 { 3 } else { 4 }
            );
            if i < 2 {
                assert!(edited.ends_with(&format!("\n\n     {}", &text[at..])));
            }
        }
    }
    #[::core::prelude::v1::test]
    fn capacity_includes_header() {
        assert!(!valid(0, 1));
        assert!(!valid(1, 0));
        assert!(valid(99, 100));
        assert!(!valid(100, 100));
        assert!(!valid(usize::MAX, usize::MAX));
        let d = Document::parse(&create(2, 3));
        let table = d.table(2).unwrap();
        assert_eq!(table.len(), 3);
        assert_eq!(table[0].len(), 3);
        assert_eq!(table[0][0], 2..2);
    }
}
