//! The first visible turn, rather than a pixel count through unmeasured
//! history, is the scroll anchor. Its sidecar is independent of transcript writes.
use super::*;
use anyhow::Context as _;
use std::{cell::Cell, rc::Rc, time::Duration};

type Anchor = (usize, Pixels);

#[derive(Default)]
struct Wheel {
    remainder: i64,
}
impl Wheel {
    fn lines(&mut self, amount: f32, viewport: Pixels) -> Pixels {
        // GPUI has already applied the Windows wheel setting. Preserve sub-line
        // deltas in 120ths, clearing residual movement on a direction change.
        let page = amount.abs() > 1_000_000.;
        let amount = if page {
            amount / u32::MAX as f32
        } else {
            amount
        };
        let delta = (amount * 120.).round() as i64;
        if delta.signum() != self.remainder.signum() {
            self.remainder = 0;
        }
        self.remainder += delta;
        let whole = self.remainder / 120;
        self.remainder %= 120;
        (if page { viewport } else { px(16.) }) * -(whole as f32)
    }
}
pub(super) struct Reading {
    pub focus: FocusHandle,
    pub line: Rc<marks::Line>,
    wheel: Wheel,
    pub list: ListState,
    pub items: Rc<Vec<folding::Item>>,
    path: PathBuf,
    width: Rc<Cell<Pixels>>,
    seen: Rc<Cell<Option<Anchor>>>,
    saved: Cell<Option<Anchor>>,
    timer: Option<Task<()>>,
}

fn restore(saved: &Value, turns: &[Value]) -> Option<Anchor> {
    let id = saved["TurnId"].as_str().filter(|id| !id.is_empty())?;
    let y = saved["TurnOffset"].as_f64()?;
    if !(0.0..=100_000_000.).contains(&y) {
        return None;
    }
    let n = turns.iter().position(|t| text(&t["Id"]) == id)?;
    Some((n, px(y as f32)))
}
impl Reading {
    pub fn new(book: &Book, i: usize, rows: &[Row], cx: &mut App) -> Result<Self> {
        let turns = book.turns(i);
        let path = book.position_path(i);
        // Keep the adjacent viewport measured so a reverse wheel burst or
        // two-button drag can cross an unseen turn without losing distance.
        let items = Rc::new(folding::items(turns));
        let list = ListState::new(items.len(), ListAlignment::Top, px(1200.));
        let saved = if path.try_exists()? {
            serde_json::from_slice::<Value>(&std::fs::read(&path)?).unwrap_or_default()
        } else {
            let h = book.header(i);
            json!({"TurnId":h["ReadingTurnId"],"TurnOffset":h["ReadingTurnOffset"]})
        };
        let mark = restore(&saved, turns);
        let line = mark
            .map(|(n, offset)| marks::Line::load(&saved["gpuiLine"], rows, n, offset))
            .unwrap_or_default();
        if let Some((n, offset_in_item)) = mark {
            list.scroll_to(ListOffset {
                item_ix: folding::visible(&items, n),
                offset_in_item,
            })
        }
        Ok(Self {
            focus: cx.focus_handle(),
            line: Rc::new(line),
            wheel: Wheel::default(),
            items,
            list,
            path,
            width: Rc::new(Cell::new(px(0.))),
            seen: Rc::new(Cell::new(mark)),
            saved: Cell::new(mark),
            timer: None,
        })
    }
    pub fn wheel(&mut self, e: &ScrollEvent, cx: &mut Context<Workspace>) {
        cx.stop_propagation();
        if e.modifiers.control || e.modifiers.alt || e.modifiers.shift {
            return;
        }
        let d = match e.delta {
            ScrollDelta::Pixels(p) => -p.y,
            ScrollDelta::Lines(p) => self
                .wheel
                .lines(p.y, self.list.viewport_bounds().size.height),
        };
        if d != px(0.) {
            self.line.clear();
            self.list.scroll_by(d);
            cx.notify()
        }
    }
    pub fn key(&self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Workspace>) {
        if e.keystroke.modifiers.modified() {
            return;
        }
        let h = self.list.viewport_bounds().size.height;
        match e.keystroke.key.as_str() {
            "up" => self.list.scroll_by(px(-16.)),
            "down" => self.list.scroll_by(px(16.)),
            "pageup" => self.list.scroll_by(-h),
            "pagedown" => self.list.scroll_by(h),
            "home" => self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            }),
            "end" => self.list.scroll_to_end(),
            _ => return,
        }
        self.line.clear();
        w.prevent_default();
        cx.stop_propagation();
        cx.notify()
    }
    pub fn store(&self, turns: &[Value], rows: &[Row], cx: &App) -> Result<()> {
        let Some(anchor @ (n, offset)) = self.seen.get() else {
            return Ok(());
        };
        if self.saved.get() == Some(anchor) {
            return Ok(());
        }
        let Some(turn) = turns.get(n) else {
            return Ok(());
        };
        let id = text(&turn["Id"]);
        if id.is_empty() {
            return Ok(());
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?
        }
        let mut contents = if self.path.try_exists()? {
            let value: Value = serde_json::from_slice(&std::fs::read(&self.path)?)
                .context("无法读取已有会话阅读位置")?;
            anyhow::ensure!(value.is_object(), "阅读位置格式异常");
            value
        } else {
            json!({})
        };
        if contents["TurnId"] != id
            || contents["TurnOffset"].as_f64() != Some(f32::from(offset) as f64)
        {
            contents.as_object_mut().unwrap().remove("Text");
        }
        if let Some(line) = self.line.save(n, offset, rows, cx) {
            contents["gpuiLine"] = line;
        } else {
            contents.as_object_mut().unwrap().remove("gpuiLine");
        }
        contents["TurnId"] = json!(id);
        contents["TurnOffset"] = json!(f32::from(offset));
        contents["Offset"] =
            json!(f32::from(-self.list.scroll_px_offset_for_scrollbar().y).max(0.));
        storage::replace(&self.path, &serde_json::to_vec(&contents)?)?;
        self.saved.set(Some(anchor));
        Ok(())
    }
    pub fn tracker(
        &self,
        i: usize,
        idle: bool,
        cx: &Context<Workspace>,
    ) -> impl IntoElement + use<> {
        let list = self.list.clone();
        let items = self.items.clone();
        let line = self.line.clone();
        let seen = self.seen.clone();
        let width = self.width.clone();
        let weak = cx.weak_entity();
        canvas(
            |_, _, _| (),
            move |_, _, w, _| {
                if idle && list.is_following_tail() {
                    list.set_follow_mode(FollowMode::Normal);
                }
                let p = list.logical_scroll_top();
                if p.item_ix >= list.item_count() || list.viewport_bounds().size.height <= px(0.) {
                    return;
                }
                let size = list.viewport_bounds().size;
                // GPUI invalidates every height hint at the first layout and
                // on width changes. Supply estimates after prepaint so distant
                // turns remain reachable via the scrollbar.
                let resized = width.replace(size.width) != size.width;
                if resized {
                    let _ = list.clone().with_uniform_item_height(size.height);
                }
                let Some(row) = items.get(p.item_ix) else {
                    return;
                };
                let anchor = (row.n, p.offset_in_item.max(px(0.)));
                let unchanged = seen.get() == Some(anchor);
                if line.finish_frame(
                    row.n,
                    resized,
                    idle && seen.get().is_some_and(|(n, _)| n == row.n),
                    &list,
                ) {
                    w.refresh();
                    return;
                }
                if !line.corrected() && !resized && !unchanged {
                    line.clear();
                }
                if seen.replace(Some(anchor)) == Some(anchor) {
                    return;
                }
                // Also captures scrollbar drags, explicit jumps, and pan gestures.
                // Never synchronously update the workspace during list layout.
                w.on_next_frame(move |_, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let Some(chat) = this.ai.chats.get_mut(&i) else {
                            return;
                        };
                        if !Rc::ptr_eq(&chat.viewport.seen, &seen) {
                            return;
                        }
                        let delay = cx.background_executor().timer(Duration::from_millis(300));
                        chat.viewport.timer = Some(cx.spawn(async move |this, cx| {
                            delay.await;
                            let _ = this.update(cx, |this, cx| {
                                if let Err(err) = this.ai.save_position(i, cx) {
                                    this.message = format!("阅读位置未保存。{err:#}");
                                    cx.notify()
                                }
                            });
                        }));
                    });
                })
            },
        )
        .absolute()
        .inset_0()
    }
}
impl Session {
    pub fn save_positions(&self, cx: &App) {
        for &i in self.chats.keys() {
            if let Err(e) = self.save_position(i, cx) {
                eprintln!("阅读位置未保存。{e:#}")
            }
        }
    }
    pub fn save_position(&self, i: usize, cx: &App) -> Result<()> {
        if let Some(chat) = self.chats.get(&i)
            && let Some(b) = &self.book
        {
            chat.viewport.store(b.turns(i), &chat.rows, cx)?
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn wheel_accumulates_partial_ticks_but_changes_direction_immediately() {
        let mut w = Wheel::default();
        let h = px(512.);
        assert_eq!(w.lines(0.75, h), px(0.));
        assert_eq!(w.lines(0.75, h), px(-16.));
        assert_eq!(w.lines(-0.75, h), px(0.));
        assert_eq!(w.lines(-0.25, h), px(16.));
        assert_eq!(w.lines(3., h), px(-48.));
        assert_eq!(w.lines(-(u32::MAX as f32), h), h);
    }
    #[::core::prelude::v1::test]
    fn restore_uses_turn_identity_and_validates_offsets() {
        let turns = [json!({"Id":"b"}), json!({"Id":"a"})];
        let mark = json!({"TurnId":"a","TurnOffset":85.5,"Offset":99999});
        assert_eq!(restore(&mark, &turns), Some((1, px(85.5))));
        assert_eq!(restore(&mark, &turns[..1]), None);
        assert_eq!(
            restore(&json!({"TurnId":"b","TurnOffset":-1}), &turns),
            None
        );
    }
}
