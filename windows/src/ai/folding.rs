//! Collapsing changes one turn. Compacting changes only the presentation of
//! an already folded run. Row indices in the transcript never change.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Item {
    pub n: usize,
    pub first: usize,
    pub last: usize,
    pub compact: bool,
}
impl Item {
    pub fn single(n: usize) -> Self {
        Self {
            n,
            first: n,
            last: n,
            compact: false,
        }
    }
    pub fn label(self) -> String {
        let n = self.n + 1;
        match self.last - self.n {
            1 if self.compact => format!("[{n}, {}]", self.last + 1),
            _ if self.compact => format!("[{n} ~ {}]", self.last + 1),
            _ => format!("[{n}]"),
        }
    }
    pub fn hint(self) -> Option<&'static str> {
        if self.compact {
            Some("展开")
        } else if self.first != self.last && (self.n == self.first || self.n == self.last) {
            Some("收纳")
        } else {
            None
        }
    }
}
fn group(t: &Value) -> Option<&str> {
    t["FoldGroup"]
        .as_str()
        .filter(|s| !s.is_empty() && t["Collapsed"] == true)
}
fn member(turns: &[Value], n: usize) -> Option<&str> {
    let id = group(turns.get(n)?)?;
    let same = |k| turns.get(k).and_then(group) == Some(id);
    (n.checked_sub(1).is_some_and(same) || same(n + 1)).then_some(id)
}
pub fn items(turns: &[Value]) -> Vec<Item> {
    let mut rows = Vec::with_capacity(turns.len());
    let mut first = 0;
    while first < turns.len() {
        if turns[first]["Collapsed"] != true {
            rows.push(Item::single(first));
            first += 1;
            continue;
        }
        let id = member(turns, first);
        let mut last = first;
        while last + 1 < turns.len()
            && turns[last + 1]["Collapsed"] == true
            && member(turns, last + 1) == id
        {
            last += 1;
        }
        let compact = id.is_some();
        for n in first..=if compact { first } else { last } {
            rows.push(Item {
                n,
                first,
                last,
                compact,
            });
        }
        first = last + 1;
    }
    rows
}
pub fn visible(rows: &[Item], n: usize) -> usize {
    rows.partition_point(|r| r.n <= n).saturating_sub(1)
}
pub(super) fn change(turns: &mut [Value], item: Item, hint: bool) {
    let Item {
        n,
        first,
        last,
        compact,
    } = item;
    if hint || compact {
        if item.hint().is_none() {
            return;
        }
        let new = if compact { Value::Null } else { json!(uid()) };
        for t in &mut turns[first..=last] {
            t["FoldGroup"] = new.clone()
        }
    } else if turns[n]["Collapsed"] == true {
        turns[n]["Collapsed"] = json!(false);
        turns[n]["FoldGroup"] = Value::Null;
    } else {
        let left = n
            .checked_sub(1)
            .and_then(|i| member(turns, i))
            .map(str::to_owned);
        let right = member(turns, n + 1).map(str::to_owned);
        turns[n]["Collapsed"] = json!(true);
        turns[n]["FoldGroup"] = json!(left.as_ref().or(right.as_ref()));
        if let (Some(l), Some(r)) = (left, right)
            && l != r
        {
            for t in &mut turns[n + 1..] {
                if group(t) != Some(&r) {
                    break;
                }
                t["FoldGroup"] = json!(l);
            }
        }
    }
}

pub fn stamp(raw: &Value) -> String {
    let Some(t) = store::instant(text(raw)) else {
        return "未记录".into();
    };
    let zone = format!("{:+.2}", t.offset().whole_minutes() as f32 / 60.);
    format!(
        "{} ({}) {:02}:{:02}:{:02}",
        t.date(),
        zone.trim_end_matches('0').trim_end_matches('.'),
        t.hour(),
        t.minute(),
        t.second()
    )
}

impl Workspace {
    fn toggle_fold(
        &mut self,
        i: usize,
        item: Item,
        hint: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = self.ai.chats.get_mut(&i) else {
            return;
        };
        let view = &mut chat.viewport;
        let ix = visible(&view.items, item.n);
        if view.items.get(ix) != Some(&item) {
            return;
        }
        let list = &view.list;
        let top = list
            .bounds_for_item(ix)
            .map(|b| b.top() - list.viewport_bounds().top());
        list.set_follow_mode(FollowMode::Normal);
        let turns = self.ai.book.as_mut().unwrap().edit_turns(i);
        change(turns, item, hint);
        if chat.snapshot.is_some_and(|(n, _)| n == item.n) {
            chat.snapshot = None
        }
        let next = items(turns);
        let start = view
            .items
            .iter()
            .zip(&next)
            .take_while(|(a, b)| a == b)
            .count();
        let same_end = view.items[start..]
            .iter()
            .rev()
            .zip(next[start..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        if start < view.items.len() || start < next.len() {
            list.splice(
                start..view.items.len() - same_end,
                next.len() - start - same_end,
            );
        }
        let target = visible(&next, if hint { item.first } else { item.n });
        let row = next[target];
        view.items = std::rc::Rc::new(next);
        list.remeasure_items(target..target + 1);
        if let Some(y) = top.filter(|&y| y >= px(0.) && y < list.viewport_bounds().size.height) {
            list.scroll_to(ListOffset {
                item_ix: target,
                offset_in_item: px(0.),
            });
            list.scroll_by(-y);
        }
        chat.rows[row.n].fold[usize::from(hint && row.hint().is_some())].focus(w, cx);
        self.save_chat_later(cx)
    }
    pub(super) fn fold_action(
        &self,
        i: usize,
        item: Item,
        part: turn::Part,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let hint = part == turn::Part::Hint;
        let focus = self.ai.chats[&i].rows[item.n].fold[part.focus()].clone();
        let mouse_focus = focus.clone();
        div()
            .id((
                part.id(),
                item.compact as usize * 2
                    + usize::from(
                        self.ai.book.as_ref().unwrap().turns(i)[item.n]["Collapsed"] == true,
                    ),
            ))
            .when(part != turn::Part::Number, |d| d.track_focus(&focus))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                    mouse_focus.focus(w, cx);
                    cx.stop_propagation();
                    if e.click_count == 2 {
                        this.toggle_fold(i, item, hint, w, cx)
                    } else if e.click_count == 1 && hint && w.is_window_active() {
                        this.ai.fold_press = Some(Press {
                            chat: i,
                            item,
                            origin: e.position,
                            start: std::time::Instant::now(),
                            outside: false,
                        });
                    }
                }),
            )
            .on_key_down(cx.listener(move |this, e: &KeyDownEvent, w, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    w.prevent_default();
                    if !e.is_held {
                        this.toggle_fold(i, item, hint, w, cx)
                    }
                }
            }))
    }
}

pub(super) struct Press {
    chat: usize,
    item: Item,
    origin: Point<Pixels>,
    start: std::time::Instant,
    outside: bool,
}
#[derive(PartialEq, Debug)]
enum Motion {
    Cancel,
    Wait,
    Return,
    Activate,
}

fn gesture(ms: u128, x: f32, y: f32, outside: bool) -> Motion {
    let near = x * x + y * y <= 16.;
    if ms > 800 || x.abs() > 28. || y.abs() > 8. || (ms < 450 && !near) {
        Motion::Cancel
    } else if ms >= 450 && x.abs() >= 8. {
        Motion::Return
    } else if outside && near {
        Motion::Activate
    } else {
        Motion::Wait
    }
}
impl Session {
    pub fn end_press(&mut self) {
        self.fold_press = None
    }
}
impl Workspace {
    pub fn move_fold(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut Context<Self>) {
        let Some(press) = self.ai.fold_press.as_mut() else {
            return;
        };
        let (i, item) = (press.chat, press.item);
        let delta = e.position - press.origin;
        if !e.dragging()
            || !w.is_window_active()
            || self.layout.focused != Some(Key::Chat(i))
            || !self
                .ai
                .chats
                .get(&i)
                .and_then(|c| c.rows.get(item.n))
                .is_some_and(|row| row.fold[1].is_focused(w))
        {
            self.ai.end_press();
            return;
        }
        match gesture(
            press.start.elapsed().as_millis(),
            delta.x.into(),
            delta.y.into(),
            press.outside,
        ) {
            Motion::Cancel => self.ai.end_press(),
            Motion::Wait => (),
            Motion::Return => press.outside = true,
            Motion::Activate => {
                self.ai.end_press();
                self.toggle_fold(i, item, true, w, cx);
                cx.stop_propagation();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn shake_thresholds() {
        assert_eq!(gesture(449, 8., 0., false), Motion::Cancel);
        assert_eq!(gesture(450, 8., 8., false), Motion::Return);
        assert_eq!(gesture(800, 4., 0., true), Motion::Activate);
        for (ms, x, y) in [(801, 0., 0.), (515, 12., 9.), (556, -29., 0.)] {
            assert_eq!(gesture(ms, x, y, true), Motion::Cancel);
        }
        assert_eq!(gesture(625, 2., 0., false), Motion::Wait);
    }
    #[::core::prelude::v1::test]
    fn fold_only_joins_existing_groups_and_leaves_content_intact() {
        let mut turns = (0..5)
            .map(|n| json!({"Id":n,"Draft":"内容","Collapsed":n!=2}))
            .collect::<Vec<_>>();
        for n in [4, 0] {
            let row = items(&turns).into_iter().find(|r| r.n == n).unwrap();
            change(&mut turns, row, true)
        }
        let rows = items(&turns);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].label(), "[4, 5]");
        change(&mut turns, rows[1], false);
        let compact = items(&turns);
        assert_eq!(compact.len(), 1);
        assert_eq!(compact[0].label(), "[1 ~ 5]");
        assert_eq!(visible(&compact, 4), 0);
        change(&mut turns, compact[0], false);
        let rows = items(&turns);
        assert_eq!(rows.iter().filter(|r| r.hint().is_some()).count(), 2);
        assert_eq!(rows[0].hint(), Some("收纳"));
        assert_eq!(rows[2].hint(), None);
        change(&mut turns, rows[2], false);
        assert_eq!(turns[2]["Collapsed"], false);
        assert_eq!(items(&turns).len(), 5);
        assert!(
            turns
                .iter()
                .enumerate()
                .all(|(n, t)| t["Id"] == n && t["Draft"] == "内容")
        );
    }
    #[::core::prelude::v1::test]
    fn zone_display_and_chronology() {
        let a = "2026-12-01T12:00:00+05:45";
        let b = "2026-12-01T07:00:00Z";
        assert!(store::instant(a) < store::instant(b));
        assert_eq!(stamp(&json!(a)), "2026-12-01 (+5.75) 12:00:00");
        assert_eq!(stamp(&json!(b)), "2026-12-01 (+0) 07:00:00");
    }
}
