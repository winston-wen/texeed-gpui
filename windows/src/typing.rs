//! Intercept committed source text, leaving marked text, range conversions,
//! clipboard handling and IME geometry with the actual editor.
use super::*;
use input::RopeExt;
mod multi;
use std::{cell::Cell, ops::Range, rc::Rc};

#[derive(Copy, Clone, PartialEq, Debug)]
enum Kind {
    Text,
    Space,
    Spaces,
    Back,
    Delete,
    Slash,
    Pair,
}

#[derive(Clone, Default)]
pub struct Sequence(Rc<Cell<Option<(Kind, usize)>>>, multi::Multi);

impl Sequence {
    fn end(&self, state: &mut EditorState) {
        if self.0.take().is_some() {
            state.end_undo_group()
        }
    }
    pub fn stop(&self, editor: &Entity<EditorState>, cx: &mut App) {
        if self.0.get().is_some() {
            editor.update(cx, |state, _| self.end(state))
        }
    }
    fn begin(&self, state: &mut EditorState, mut kind: Kind) -> Kind {
        use Kind::*;
        let prev = self
            .0
            .get()
            .filter(|(_, pos)| *pos == state.cursor() && state.selected_range().is_empty())
            .map(|p| p.0);
        if kind == Space && matches!(prev, Some(Space | Spaces)) {
            kind = Spaces
        }
        if !matches!(
            (prev, kind),
            (Some(Text | Space | Slash), Text)
                | (Some(Space | Spaces), Spaces)
                | (Some(Slash), Pair)
                | (Some(Back), Back)
                | (Some(Delete), Delete)
        ) {
            self.end(state);
            state.begin_undo_group();
        }
        self.0.set(Some((kind, state.cursor())));
        kind
    }
    pub fn track(
        &self,
        editor: &Entity<EditorState>,
        w: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Subscription {
        let seq = self.clone();
        let handle = editor.read(cx).focus_handle(cx);
        let editor = editor.clone();
        cx.on_blur(&handle, w, move |this, _, cx| {
            seq.stop(&editor, cx);
            if let Some(page) = this
                .tabs
                .iter_mut()
                .find(|t| t.editor == editor)
                .and_then(|t| t.markdown.as_mut())
            {
                page.focused = false;
                cx.notify()
            }
        })
    }
}

#[derive(Copy, Clone, PartialEq)]
enum Syntax {
    Tex,
    Bib,
    Markdown,
}

struct Handler {
    inner: ElementInputHandler<EditorState>,
    editor: Entity<EditorState>,
    sequence: Sequence,
    currency: bool,
    syntax: Syntax,
    geometry: Option<markdown::Geometry>,
}

pub fn input_layer(tab: &Tab, currency: bool) -> impl IntoElement {
    let editor = tab.editor.clone();
    let sequence = tab.sequence.clone();
    let syntax = if storage::markdown(&tab.doc.path) {
        Syntax::Markdown
    } else if tab
        .doc
        .path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("bib"))
    {
        Syntax::Bib
    } else {
        Syntax::Tex
    };
    layer(
        editor,
        sequence,
        syntax,
        currency,
        tab.markdown.as_ref().and_then(markdown::Page::geometry),
    )
}

/// Attach only to fields whose committed input honors the currency preference.
/// Clipboard data, inline tokens, drafts and IME composition stay with the widget.
pub fn composer_layer<T: EntityInputHandler + Focusable>(
    editor: &Entity<T>,
) -> impl IntoElement + use<T> {
    let editor = editor.clone();
    canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            let focus = editor.read(cx).focus_handle(cx);
            if focus.is_focused(w) {
                w.handle_input(
                    &focus,
                    Currency {
                        inner: ElementInputHandler::new(bounds, editor),
                    },
                    cx,
                )
            }
        },
    )
    .absolute()
    .inset_0()
}

fn layer(
    editor: Entity<EditorState>,
    sequence: Sequence,
    syntax: Syntax,
    currency: bool,
    geometry: Option<markdown::Geometry>,
) -> impl IntoElement {
    // GPUI takes the last painted handler for the focused element.
    canvas(
        |_, _, _| (),
        move |bounds, _, w, cx| {
            let focus = editor.read(cx).focus_handle(cx);
            if focus.is_focused(w) {
                sequence.1.paint(editor.read(cx), w);
                w.handle_input(
                    &focus,
                    Handler {
                        inner: ElementInputHandler::new(bounds, editor.clone()),
                        editor,
                        sequence,
                        currency,
                        syntax,
                        geometry,
                    },
                    cx,
                );
            }
        },
    )
    .absolute()
    .inset_0()
}

#[derive(Clone, Copy)]
pub(crate) enum Action {
    Wrap(char),
    Skip,
    Open(&'static str),
    Close(bool),
}
fn delimiter(
    syntax: Syntax,
    text: &str,
    before: &str,
    after: &str,
    selected: bool,
    fresh_slash: bool,
) -> Option<Action> {
    let mut escaped = false;
    for b in before.bytes() {
        if b == b'%' && !escaped && syntax != Syntax::Markdown {
            return None;
        }
        escaped = b == b'\\' && !escaped;
    }
    if syntax != Syntax::Bib && !selected && escaped == (text.len() == 1) {
        match text {
            "(" | "\\(" => return Some(Action::Open("\\)")),
            "[" | "\\[" => return Some(Action::Open("\\]")),
            ")" | "]" | "\\)" | "\\]"
                if after.starts_with(if text.ends_with(')') { "\\)" } else { "\\]" })
                    && (!escaped || fresh_slash) =>
            {
                return Some(Action::Close(escaped));
            }
            _ => {}
        }
    }
    if escaped || syntax == Syntax::Markdown {
        return None;
    }
    match text {
        "{" => Some(Action::Wrap('}')),
        "[" => Some(Action::Wrap(']')),
        "]" | "}" if !selected && after.starts_with(text) => Some(Action::Skip),
        _ => None,
    }
}

fn pair(
    state: &mut EditorState,
    syntax: Syntax,
    geometry: Option<&markdown::Geometry>,
    seq: &Sequence,
    text: &str,
    w: &mut Window,
    cx: &mut Context<EditorState>,
) -> bool {
    if !matches!(
        text,
        "(" | ")" | "[" | "]" | "{" | "}" | "\"" | "'" | "\x60" | "\\(" | "\\[" | "\\)" | "\\]"
    ) {
        return false;
    }
    let range = state.selected_range();
    let pos = state.cursor();
    let rope = state.text();
    let before = rope.slice(pos - rope.offset_to_point(pos).column..pos);
    let after: String = rope.chars_at(pos).take(2).collect();
    let fresh = seq.0.get() == Some((Kind::Slash, pos));
    let code = geometry.and_then(|g| {
        let key = text.chars().next()?;
        g.code_action(range.clone(), key)
            .or_else(|| g.prose_action(range.clone(), key).map(Some))
    });
    let Some(action) = code.unwrap_or_else(|| {
        delimiter(
            syntax,
            text,
            &before.to_string(),
            &after,
            !range.is_empty(),
            fresh,
        )
    }) else {
        return false;
    };
    if matches!(action, Action::Skip) {
        seq.end(state);
        state.set_selected_range(pos + 1..pos + 1, cx);
        return true;
    }
    seq.begin(state, Kind::Pair);
    let next = match action {
        Action::Open(close) => {
            let suffix = if after.starts_with(close) { "" } else { close };
            state.replace_ranges([(range.clone(), format!("{text}{suffix}"))], w, cx);
            pos + text.len()..pos + text.len()
        }
        Action::Close(remove) => {
            if remove {
                state.replace_ranges([(pos - 1..pos, "")], w, cx);
            }
            let end = pos + 2 - usize::from(remove);
            end..end
        }
        Action::Wrap(close) => {
            let insert = format!("{text}{}{close}", state.selected_text());
            state.replace_ranges([(range.clone(), insert)], w, cx);
            range.start + 1..range.end + 1
        }
        Action::Skip => unreachable!(),
    };
    state.set_selected_range_with_direction(
        next,
        code.is_some() && pos == range.start && !range.is_empty(),
        cx,
    );
    seq.end(state);
    true
}

macro_rules! delegate {
    ($($method:ident($($arg:ident:$ty:ty),*) -> $out:ty;)*) => {$(
        fn $method(&mut self,$($arg:$ty,)* w:&mut Window,cx:&mut App)->$out{
            self.inner.$method($($arg,)* w,cx)
        }
    )*};
}

struct Currency<T> {
    inner: ElementInputHandler<T>,
}
impl<T: EntityInputHandler> InputHandler for Currency<T> {
    delegate! {
        selected_text_range(ignore:bool)->Option<UTF16Selection>;
        marked_text_range()->Option<Range<usize>>;
        text_for_range(range:Range<usize>,adjusted:&mut Option<Range<usize>>)->Option<String>;
        text_input_configuration()->TextInputConfiguration;
        text_length_utf16()->Option<usize>;
        text_input_editable_range()->Option<Range<usize>>;
        element_bounds()->Option<Bounds<Pixels>>;
        accepts_text_input()->bool;
        prefers_ime_for_printable_keys()->bool;
        unmark_text()->();
        bounds_for_range(range:Range<usize>)->Option<Bounds<Pixels>>;
        selection_bounds_for_range(range:Range<usize>)->Vec<Bounds<Pixels>>;
        character_index_for_point(point:Point<Pixels>)->Option<usize>;
        set_selected_text_range(range:Range<usize>)->();
        paste(item:ClipboardItem)->();
        replace_and_mark_text_in_range(range:Option<Range<usize>>,text:&str,selected:Option<Range<usize>>)->();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .replace_text_in_range(range, &convert_currency(text, true), w, cx)
    }
}

impl InputHandler for Handler {
    delegate! {
        selected_text_range(ignore:bool)->Option<UTF16Selection>;
        marked_text_range()->Option<Range<usize>>;
        text_for_range(range:Range<usize>,adjusted:&mut Option<Range<usize>>)->Option<String>;

        text_input_configuration()->TextInputConfiguration;
        text_length_utf16()->Option<usize>;
        text_input_editable_range()->Option<Range<usize>>;
        element_bounds()->Option<Bounds<Pixels>>;
        accepts_text_input()->bool;
        prefers_ime_for_printable_keys()->bool;
        unmark_text()->();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        if let Some(g) = &self.geometry {
            return g.caret.get();
        }
        self.inner.bounds_for_range(range, w, cx)
    }
    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        w: &mut Window,
        cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        if let Some(g) = &self.geometry {
            return g.caret.get().into_iter().collect();
        }
        self.inner.selection_bounds_for_range(range, w, cx)
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        if let Some(g) = &self.geometry {
            return g
                .nearest(point)
                .map(|(at, _)| self.editor.read(cx).text().offset_to_offset_utf16(at));
        }
        self.inner.character_index_for_point(point, w, cx)
    }
    fn set_selected_text_range(&mut self, range: Range<usize>, w: &mut Window, cx: &mut App) {
        self.sequence.stop(&self.editor, cx);
        self.inner.set_selected_text_range(range, w, cx)
    }
    fn paste(&mut self, item: ClipboardItem, w: &mut Window, cx: &mut App) {
        self.sequence.stop(&self.editor, cx);
        if let Some(text) = item.text()
            && self.sequence.multi_input(&self.editor, &text, true, w, cx)
        {
            return;
        }
        self.inner.paste(item, w, cx)
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.sequence.stop(&self.editor, cx);
        if range.is_none()
            && self
                .geometry
                .as_ref()
                .is_some_and(|g| g.replace_grid_selection(&self.editor, "", w, cx))
        {
            self.inner
                .replace_and_mark_text_in_range(None, text, selected, w, cx);
            return;
        }
        self.inner
            .replace_and_mark_text_in_range(range, text, selected, w, cx)
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        let converted = convert_currency(text, self.currency);
        if range.is_none()
            && !self.editor.read(cx).is_composing()
            && self
                .sequence
                .multi_input(&self.editor, &converted, false, w, cx)
        {
            return;
        }
        if range.is_none()
            && self
                .geometry
                .as_ref()
                .is_some_and(|g| g.replace_grid_selection(&self.editor, &converted, w, cx))
        {
            self.sequence.stop(&self.editor, cx);
            return;
        }
        let escaped;
        let text = if self.geometry.as_ref().is_some_and(|g| g.in_cell)
            && converted.contains(['|', '\r', '\n'])
        {
            let e = self.editor.read(cx);
            let s = e.value();
            escaped = markdown::cell_input(&converted, &s[..e.selected_range().start]);
            &escaped
        } else {
            converted.as_ref()
        };
        let seq = &self.sequence;
        self.editor.update(cx, |state, cx| {
            if range.is_none()
                && !state.is_composing()
                && state.is_editable()
                && state.selections().len() == 1
                && let Some((insert, at)) = self
                    .geometry
                    .as_ref()
                    .and_then(|g| g.insert_paragraph(state.selected_range(), text))
            {
                seq.end(state);
                state.begin_undo_group();
                let r = state.selected_range();
                state.replace_ranges([(r, insert)], w, cx);
                state.set_selected_range(at..at, cx);
                seq.0.set(Some((
                    if text == "\\" {
                        Kind::Slash
                    } else {
                        Kind::Text
                    },
                    at,
                )));
                return;
            }
            if range.is_some()
                || state.is_composing()
                || !state.is_editable()
                || state.selections().len() != 1
                || text.is_empty()
                || text.contains(['\r', '\n', '\t'])
            {
                seq.end(state);
                state.replace_text_in_range(range, text, w, cx);
                return;
            }
            if let Some(geo) = &self.geometry
                && text.starts_with(['\x60', '~'])
                && state.selected_range().is_empty()
            {
                let pos = state.cursor();
                let start = pos - state.text().offset_to_point(pos).column;
                geo.remember_marker(&state.text().slice(start..pos).to_string(), start, text);
            }
            if pair(state, self.syntax, self.geometry.as_ref(), seq, text, w, cx) {
                return;
            }
            let kind = seq.begin(
                state,
                match text {
                    "\\" if state.selected_range().is_empty() => Kind::Slash,
                    " " => Kind::Space,
                    _ => Kind::Text,
                },
            );
            state.replace_text_in_range(None, text, w, cx);
            seq.0.set(Some((kind, state.cursor())));
        });
    }
}

pub fn convert_currency(text: &str, enabled: bool) -> std::borrow::Cow<'_, str> {
    static CURRENCY: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\p{Sc}").unwrap());
    if enabled && !text.is_ascii() {
        CURRENCY.replace_all(text, regex::NoExpand("$"))
    } else {
        text.into()
    }
}

fn backspace(tab: &Tab, w: &mut Window, cx: &mut App) -> bool {
    let editor = tab.editor.read(cx);
    let pos = editor.cursor();
    if !editor.focus_handle(cx).is_focused(w)
        || !editor.is_editable()
        || editor.is_composing()
        || !editor.selected_range().is_empty()
        || pos == 0
        || pos == editor.text().len()
        || storage::markdown(&tab.doc.path)
        || editor.selections().len() != 1
    {
        return false;
    }
    let left = editor.text().chars_at(pos).reversed().next();
    let right = editor.text().chars_at(pos).next();
    if !matches!(
        (left, right),
        (Some('{'), Some('}')) | (Some('['), Some(']'))
    ) {
        return false;
    }
    tab.editor.update(cx, |e, cx| {
        e.replace_ranges([(pos - 1..pos + 1, "")], w, cx);
        e.set_selected_range(pos - 1..pos - 1, cx)
    });
    true
}

impl Workspace {
    // Bound input actions run before capture_key_down. Close an edit sequence
    // before a cursor move, undo, paste or delete can change the selection.
    pub fn source_key(&mut self, event: &KeystrokeEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = event.keystroke.key.as_str();
        let m = event.keystroke.modifiers;
        if (self.stop_auto(cx) && k == "escape")
            || self.unlock_key(&event.keystroke, w, cx)
            || self.answer_tab(&event.keystroke, w, cx)
        {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if ((k == "menu" && m == Modifiers::default()) || (k == "f10" && m == Modifiers::shift()))
            && self.tab_menu.is_none()
            && self.nav.group.is_none()
            && self.nav.panel.is_none()
            && self
                .current()
                .is_some_and(|t| t.editor.read(cx).focus_handle(cx).is_focused(w))
        {
            self.source_popup_at(self.active, None, None, w, cx);
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.find_key(&event.keystroke, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if k == "escape" && self.cancel_table_move() {
            w.prevent_default();
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.mention_key(&event.keystroke, w, cx) || self.tray_key(&event.keystroke, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if k == "v" && m == Modifiers::control() && self.paste_chat(w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if matches!(
            k,
            "enter"
                | "escape"
                | "backspace"
                | "delete"
                | "z"
                | "y"
                | "s"
                | "left"
                | "right"
                | "up"
                | "down"
        ) && self.revision_key(&event.keystroke, w, cx)
        {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if !m.modified() && self.intercept_mark_key(k, w, cx) {
            return;
        }
        if self.message_key(&event.keystroke, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if !(m.control
            || m.alt
            || m.platform
            || matches!(
                k,
                "left"
                    | "right"
                    | "up"
                    | "down"
                    | "home"
                    | "end"
                    | "pageup"
                    | "pagedown"
                    | "enter"
                    | "tab"
                    | "insert"
                    | "escape"
                    | "backspace"
                    | "delete"
            ))
        {
            return;
        }
        if k == "g"
            && m == Modifiers::control()
            && let Some(i) = self.ai.focused_chat(w, cx)
            && self.open_marks(i, true, w, cx)
        {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.markdown_focused(w, cx)
            && self.tabs[self.active]
                .editor
                .read(cx)
                .presentation()
                .is_readonly()
        {
            if !matches!(
                k,
                "left"
                    | "right"
                    | "down"
                    | "up"
                    | "pageup"
                    | "pagedown"
                    | "home"
                    | "end"
                    | "c"
                    | "a"
                    | "escape"
            ) {
                w.prevent_default();
                cx.stop_propagation();
            }
            return;
        }
        // Leave formatting to KeyDown, where auto-repeat is distinguishable.
        if self.emphasis_key(&event.keystroke, w, cx) {
            return;
        }
        if self.multi_key(&event.keystroke, w, cx) || self.markdown_key(&event.keystroke, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        let Some(t) = self
            .current()
            .filter(|t| t.editor.read(cx).focus_handle(cx).is_focused(w))
        else {
            return;
        };
        t.sequence.stop(&t.editor, cx);
        if t.editor.read(cx).completion_menu_state().open && k == "tab" {
            return;
        }
        if k == "backspace" && !m.modified() && backspace(t, w, cx)
            || k == "tab"
                && !m.control
                && !m.alt
                && !m.platform
                && !storage::markdown(&t.doc.path)
                && t.editor.update(cx, |e, cx| source::tab(e, m.shift, w, cx))
        {
            w.prevent_default();
            cx.stop_propagation();
        }
    }
}
