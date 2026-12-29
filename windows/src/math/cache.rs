//! Coalesce requests from visible rows. A failed group is bisected so one
//! syntax error cannot suppress the other equations on the page.
use super::{
    Target,
    tex::{self, Asset, Formula},
};
use gpui::*;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    time::Duration,
};

type Outcome = Result<Asset, SharedString>;
type Report = Result<(), SharedString>;
type Reply = futures_channel::oneshot::Sender<Report>;
#[derive(Default)]
struct State {
    pending: VecDeque<Formula>,
    waiting: HashMap<Formula, Vec<Target>>,
    reports: HashMap<Formula, Vec<Reply>>,
    ready: HashMap<Formula, Outcome>,
    order: VecDeque<Formula>,
    bytes: usize,
    workers: u8,
}
#[derive(Default)]
struct Pool(RefCell<State>);
impl Global for Pool {}
fn size(v: &Outcome) -> usize {
    v.as_ref().map_or_else(|e| e.len(), |a| a.svg.len())
}
impl State {
    fn push(&mut self, key: Formula, value: Outcome) -> Vec<Target> {
        let waiting = self.waiting.remove(&key).unwrap_or_default();
        for sender in self.reports.remove(&key).unwrap_or_default() {
            let _ = sender.send(value.as_ref().map(|_| ()).map_err(Clone::clone));
        }
        self.bytes += size(&value);
        self.order.push_back(key.clone());
        self.ready.insert(key, value);
        while self.order.len() > 1024 || self.bytes > 32 * 1024 * 1024 {
            let old = self.order.pop_front().unwrap();
            if let Some(value) = self.ready.remove(&old) {
                self.bytes -= size(&value)
            }
        }
        waiting
    }
    fn next(&mut self) -> Option<Vec<Formula>> {
        let Some(first) = self.pending.pop_front() else {
            self.workers -= 1;
            return None;
        };
        let format = first.format();
        let mut length = first.source.len();
        let mut batch = vec![first];
        let mut left = self.pending.len();
        while left > 0 && batch.len() < 24 && length < 65536 {
            let key = self.pending.pop_front().unwrap();
            left -= 1;
            if key.format() == format {
                length += key.source.len();
                batch.push(key)
            } else {
                self.pending.push_back(key)
            }
        }
        Some(batch)
    }
}
fn render(batch: &[Formula]) -> Vec<Outcome> {
    match tex::compile(batch) {
        Ok(assets) => assets.into_iter().map(Ok).collect(),
        Err(e) if batch.len() > 1 && !e.to_string().starts_with("未找到") => {
            let (a, b) = batch.split_at(batch.len() / 2);
            let mut out = render(a);
            out.extend(render(b));
            out
        }
        Err(e) => {
            let message = e.to_string();
            let brief = message
                .lines()
                .find(|s| s.contains("formula.tex:"))
                .unwrap_or(&message);
            vec![Err(brief.chars().take(240).collect::<String>().into()); batch.len()]
        }
    }
}
pub fn request(key: &Formula, target: &Target, cx: &mut App) -> Option<Outcome> {
    enqueue(key, Some(target), cx)
}
// A proofread request shares the rendering queue with visible rows. The
// caller waits on a reply, without polling the window or retaining a row.
pub(crate) fn check(key: &Formula, cx: &mut App) -> futures_channel::oneshot::Receiver<Report> {
    let (tx, rx) = futures_channel::oneshot::channel();
    if let Some(outcome) = enqueue(key, None, cx) {
        let _ = tx.send(outcome.map(|_| ()));
    } else {
        cx.global::<Pool>()
            .0
            .borrow_mut()
            .reports
            .entry(key.clone())
            .or_default()
            .push(tx);
    }
    rx
}
fn enqueue(key: &Formula, target: Option<&Target>, cx: &mut App) -> Option<Outcome> {
    if !cx.has_global::<Pool>() {
        cx.set_global(Pool::default())
    }
    {
        let mut state = cx.global::<Pool>().0.borrow_mut();
        if let Some(hit) = state.ready.get(key) {
            return Some(hit.clone());
        }
        if let Some(waiters) = state.waiting.get_mut(key) {
            if let Some(target) = target
                && !waiters.iter().any(|t| t.same(target))
            {
                waiters.push(target.clone());
            }
            return None;
        }
        state
            .waiting
            .insert(key.clone(), target.cloned().into_iter().collect());
        state.pending.push_back(key.clone());
        if state.workers >= 2 {
            return None;
        }
        state.workers += 1;
    }
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(16))
            .await;
        while let Some(batch) = cx.update(|cx| cx.global::<Pool>().0.borrow_mut().next()) {
            let results = cx
                .background_spawn(async move {
                    let assets = render(&batch);
                    batch.into_iter().zip(assets)
                })
                .await;
            cx.update(|cx| {
                let mut dirty = Vec::<Target>::new();
                for (key, value) in results {
                    #[cfg(feature = "window-capture")]
                    if std::env::var_os("TEXEED_GPUI_TEST_BACKGROUND").is_some() {
                        println!("math glyphs display={} ok={}", key.display, value.is_ok());
                    }
                    for target in cx.global::<Pool>().0.borrow_mut().push(key, value) {
                        if !dirty.iter().any(|t| t.same(&target)) {
                            dirty.push(target)
                        }
                    }
                }
                for target in dirty {
                    target.refresh(cx)
                }
            });
        }
    })
    .detach();
    None
}
pub fn ready(key: &Formula, cx: &App) -> Option<Asset> {
    cx.try_global::<Pool>()?
        .0
        .borrow()
        .ready
        .get(key)?
        .as_ref()
        .ok()
        .cloned()
}

pub(super) fn pending(target: &Target, cx: &App) -> bool {
    cx.try_global::<Pool>().is_some_and(|pool| {
        pool.0
            .borrow()
            .waiting
            .values()
            .flatten()
            .any(|t| target.same(t))
    })
}
