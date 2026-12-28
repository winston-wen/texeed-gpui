//! Resolve each link against the latest displayed segment. Saved turn identities
//! take precedence over positions, so a deleted target cannot silently retarget.
use super::*;
use math::{Location, Preview};
use std::sync::Arc;

fn split(label: &str) -> Option<(usize, &str)> {
    let (turn, key) = label.split_once(':')?;
    if key.is_empty() || !turn.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((turn.parse::<usize>().ok()?.checked_sub(1)?, key))
}
pub(super) fn binding<'a>(
    turns: &'a [Value],
    n: usize,
    segment: &str,
    label: &'a str,
) -> Option<(usize, &'a str, bool)> {
    let turn = turns.get(n)?;
    let (target, key, scope) = if let Some((number, key)) = split(label) {
        let index = if let Some(id) = turn["EquationReferenceTurns"][label].as_str() {
            turns.iter().position(|v| v["Id"] == id)?
        } else {
            number
        };
        (index, key, label.to_owned())
    } else {
        (n, label, format!("{segment}\n{label}"))
    };
    Some((
        target,
        turn["EquationReferenceAliases"][scope]
            .as_str()
            .unwrap_or(key),
        split(label).is_some(),
    ))
}
impl Session {
    pub fn dismiss_math(&mut self) -> bool {
        self.jump = None;
        self.preview.take().is_some()
    }
    pub fn equation_layer(&self, p: Palette, w: &Window, cx: &mut App) -> Option<AnyElement> {
        self.preview.as_ref().map(|v| v.draw(p, w, cx))
    }
}
impl Workspace {
    pub(crate) fn resolve_math(
        &self,
        i: usize,
        n: usize,
        segment: usize,
        label: &str,
    ) -> Option<Location> {
        let rows = &self.ai.chats.get(&i)?.rows;
        let id = &rows.get(n)?.form.segments.get(segment)?.id;
        let turns = self.ai.book.as_ref()?.turns(i);
        let (target, key, qualified) = binding(turns, n, id, label)?;
        rows.get(target)?
            .math
            .as_ref()?
            .find(key, (!qualified).then_some(segment), n)
    }
    pub(crate) fn open_equation(
        &mut self,
        preview: Preview,
        jump: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ai.dismiss_math();
        cx.notify();
        let Some(loc) = preview.location.as_ref().filter(|_| jump) else {
            self.ai.preview = Some(preview);
            return;
        };
        let (i, n) = (loc.chat, loc.turn);
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(row) = chat.rows.get(n) else { return };
        if !row.math.as_ref().is_some_and(|e| e.owns(&loc.identity)) {
            return;
        }
        chat.marks.jump = None;
        self.reveal_chat_position(i, n, Some((loc.segment, loc.start)), w, cx);
        self.ai.jump = preview.location;
    }
    pub(super) fn reveal_chat_position(
        &mut self,
        i: usize,
        n: usize,
        at: Option<(usize, usize)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let Some(row) = chat.rows.get(n) else { return };
        let view = &mut chat.viewport;
        let ix = folding::visible(&view.items, n);
        let item = view.items[ix];
        let book = self.ai.book.as_mut().unwrap();
        let t = &book.turns(i)[n];
        let expand = t["Collapsed"] == true;
        let local = at.filter(|(s, start)| {
            row.form.segments.get(*s).is_some_and(|segment| {
                segment.headings.iter().any(|h| {
                    h.start <= *start
                        && *start < h.end
                        && t["CollapsedSections"].get(&h.key).is_some()
                })
            })
        });
        if expand || local.is_some() {
            let turns = book.edit_turns(i);
            if item.compact {
                folding::change(turns, item, true)
            }
            if expand {
                folding::change(turns, folding::Item::single(n), false);
            }
            if let Some((s, start)) = local
                && let Some(map) = turns[n]["CollapsedSections"].as_object_mut()
            {
                for h in &row.form.segments[s].headings {
                    if h.start <= start && start < h.end {
                        map.remove(&h.key);
                    }
                }
            }
            if expand {
                if item.compact {
                    view.list.splice(ix..ix + 1, item.last - item.first + 1);
                }
                view.items = std::rc::Rc::new(folding::items(turns));
            }
        }
        view.line.clear();
        let target = folding::visible(&view.items, n);
        view.focus.focus(w, cx);
        view.list.set_follow_mode(FollowMode::Normal);
        view.list.remeasure_items(target..target + 1);
        view.list.scroll_to(ListOffset {
            item_ix: target,
            offset_in_item: px(0.),
        });
        if expand || local.is_some() {
            self.save_chat_later(cx)
        } else {
            cx.notify()
        }
    }
    pub(crate) fn awaiting_equation(&self, identity: &Arc<()>, index: usize) -> bool {
        self.ai
            .jump
            .as_ref()
            .is_some_and(|l| l.index == index && Arc::ptr_eq(&l.identity, identity))
    }
    pub(crate) fn center_equation(
        &mut self,
        identity: &Arc<()>,
        index: usize,
        bounds: Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) {
        if !self.awaiting_equation(identity, index) {
            return;
        }
        let loc = self.ai.jump.take().unwrap();
        let Some(chat) = self.ai.chats.get(&loc.chat) else {
            return;
        };
        if !chat
            .rows
            .get(loc.turn)
            .and_then(|r| r.math.as_ref())
            .is_some_and(|e| e.owns(identity))
        {
            return;
        }
        let list = &chat.viewport.list;
        list.scroll_by(bounds.center().y - list.viewport_bounds().center().y);
        cx.notify()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn stable_bindings_and_aliases() {
        let turns = vec![
            json!({"Id":"source","EquationReferenceTurns":{"2:x":"old","2:y":"gone"},"EquationReferenceAliases":{"2:x":"mass","a\nx":"area"}}),
            json!({"Id":"new"}),
            json!({"Id":"old"}),
        ];
        assert_eq!(binding(&turns, 0, "a", "2:x"), Some((2, "mass", true)));
        assert_eq!(binding(&turns, 0, "a", "2:y"), None);
        assert_eq!(binding(&turns, 0, "a", "x"), Some((0, "area", false)));
        assert_eq!(binding(&turns, 0, "b", "x"), Some((0, "x", false)));
        assert_eq!(
            binding(&turns, 0, "a", "eq:test"),
            Some((0, "eq:test", false))
        );
    }
}

// Every wrapped object contributes the complete original to a partial selection.
// Remove a break only when both its neighbors are slices of that same formula.
fn coalesce<'a>(text: &str, originals: impl Iterator<Item = &'a str>) -> String {
    let mut out = text.to_owned();
    for formula in originals {
        if !out.contains('\u{200b}') {
            break;
        }
        let pair = format!("{formula}\u{200b}{formula}");
        while out.contains(&pair) {
            out = out.replace(&pair, formula)
        }
    }
    out
}
impl Workspace {
    pub(crate) fn math_selection(&self, raw: &str) -> Option<String> {
        if !raw.contains('\u{200b}') {
            return None;
        }
        let formulas = self
            .ai
            .chats
            .values()
            .flat_map(|c| &c.rows)
            .filter_map(|row| row.math.as_ref())
            .flat_map(|math| math.originals());
        let value = coalesce(raw, formulas);
        (value != raw).then_some(value)
    }
}
#[::core::prelude::v1::test]
fn preserve_source_and_real_zero_width_spaces() {
    let formula = r"$a+b+c$";
    let text = format!("原\u{200b}文 {formula}\u{200b}{formula}\u{200b}{formula}。");
    assert_eq!(
        coalesce(&text, [formula].into_iter()),
        format!("原\u{200b}文 {formula}。")
    );
}
