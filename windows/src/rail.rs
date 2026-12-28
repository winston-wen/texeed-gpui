//! The saved order is independent of the currently open panel. The gesture
//! carries only a preview. Dropping it or cancelling never mutates the project.
use super::*;
use std::{cell::Cell, fs, rc::Rc};
use windows_sys::Win32::UI::{
    HiDpi::GetSystemMetricsForDpi,
    WindowsAndMessaging::{SM_CXDRAG, SM_CYDRAG},
};

const IDS: [&str; 6] = ["outline", "files", "search", "bookmarks", "labels", "todos"];
type Order = [usize; IDS.len()];
const DEFAULT: Order = [0, 1, 2, 3, 4, 5];
pub const SIZE: f32 = 33.;
const GAP: f32 = 4.;

pub struct Rail {
    order: Order,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
}
impl Default for Rail {
    fn default() -> Self {
        Self {
            order: DEFAULT,
            bounds: Default::default(),
        }
    }
}
#[derive(Clone, Copy)]
pub struct Drag {
    pub key: usize,
    start: Point<Pixels>,
    threshold: Point<Pixels>,
    target: Option<usize>,
}
impl Drag {
    pub fn begin(key: usize, start: Point<Pixels>) -> Self {
        // GPUI pointer coordinates are logical pixels.
        let metric = |id| px(unsafe { GetSystemMetricsForDpi(id, 96) }.max(1) as f32);
        Self {
            key,
            start,
            threshold: point(metric(SM_CXDRAG), metric(SM_CYDRAG)),
            target: None,
        }
    }
    pub fn moved(&self) -> bool {
        self.target.is_some()
    }
}
fn settings_path(root: &Path) -> Result<PathBuf> {
    let dir = root.join(".texeed");
    let path = dir.join("sidebar-order.json");
    for p in [&dir, &path] {
        match fs::symlink_metadata(p) {
            Ok(m) => anyhow::ensure!(
                !latex::reparse(&m),
                "侧栏设置路径不能包含目录联接或符号链接。"
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}
fn normalized(ids: &[String]) -> Order {
    let mut order = DEFAULT;
    let mut index = 0;
    for id in ids {
        if let Some(next) = order[index..].iter().position(|&k| IDS[k] == id) {
            order[index..=index + next].rotate_right(1);
            index += 1;
        }
    }
    order
}
fn load(root: &Path) -> Result<Order> {
    let path = settings_path(root)?;
    anyhow::ensure!(path.metadata()?.len() <= 65536, "侧栏配置过大");
    let data = fs::read(path)?;
    let values: Vec<String> =
        serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))?;
    Ok(normalized(&values))
}
impl Rail {
    pub fn open(root: &Path) -> Self {
        Self {
            order: load(root).unwrap_or(DEFAULT),
            ..Default::default()
        }
    }
    fn slot(&self, pos: Point<Pixels>) -> Option<usize> {
        let b = self.bounds.get();
        if !b.contains(&pos) {
            return None;
        }
        Some(
            ((f32::from(pos.y - b.top()) - GAP) / (SIZE + GAP))
                .floor()
                .clamp(0., (IDS.len() - 1) as f32) as usize,
        )
    }
    pub fn update(&self, drag: &mut Drag, pos: Point<Pixels>) {
        if !drag.moved()
            && (pos.x - drag.start.x).abs() < drag.threshold.x
            && (pos.y - drag.start.y).abs() < drag.threshold.y
        {
            return;
        }
        if let Some(slot) = self.slot(pos) {
            drag.target = Some(slot)
        } else if !drag.moved() {
            drag.target = self.order.iter().position(|&k| k == drag.key)
        }
    }
    pub fn preview(&self, gesture: Option<panes::Gesture>) -> Order {
        let mut order = self.order;
        if let Some(panes::Gesture::Rail(Drag {
            key,
            target: Some(to),
            ..
        })) = gesture
            && let Some(from) = order.iter().position(|&k| k == key)
        {
            if from < to {
                order[from..=to].rotate_left(1)
            } else {
                order[to..=from].rotate_right(1)
            }
        }
        order
    }
    pub fn release(&mut self, root: &Path, drag: Drag, pos: Point<Pixels>) -> Result<bool> {
        let Some(row) = self.slot(pos) else {
            return Ok(false);
        };
        if !drag.moved() {
            return Ok(self.order[row] == drag.key);
        }
        let order = self.preview(Some(panes::Gesture::Rail(drag)));
        if order != self.order {
            let path = settings_path(root)?;
            fs::create_dir_all(path.parent().unwrap())?;
            storage::replace(&path, &serde_json::to_vec_pretty(&order.map(|i| IDS[i]))?)?;
            self.order = order;
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn sidebar_drag_only_commits_inside_project_rail() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let mut rail = Rail::open(root);
        rail.bounds
            .set(Bounds::new(point(px(0.), px(40.)), size(px(42.), px(700.))));
        let at = |x, y| point(px(x), px(y));
        let mut drag = Drag::begin(1, at(20., 96.));
        rail.update(&mut drag, at(20., 96.));
        assert!(rail.release(root, drag, at(20., 96.))?);
        rail.update(&mut drag, at(20., 2e2));
        assert_eq!(
            rail.preview(Some(panes::Gesture::Rail(drag))),
            [0, 2, 3, 4, 1, 5]
        );
        assert!(!rail.release(root, drag, at(120., 96.))?);
        assert!(!root.join(".texeed").exists());
        rail.update(&mut drag, at(20., 710.));
        assert!(!rail.release(root, drag, at(20., 710.))?);
        assert_eq!(Rail::open(root).order, [0, 2, 3, 4, 5, 1]);
        let names = ["bad", "todos", "files", "todos", "search"].map(str::to_string);
        assert_eq!(normalized(&names), [5, 1, 2, 0, 3, 4]);
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn failed_write_keeps_original_order() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join(".texeed"), "existing")?;
        let mut rail = Rail::open(dir.path());
        rail.bounds
            .set(Bounds::new(point(px(0.), px(0.)), size(px(42.), px(600.))));
        let mut drag = Drag::begin(0, point(px(20.), px(18.)));
        let p = point(px(20.), px(115.));
        rail.update(&mut drag, p);
        assert!(rail.release(dir.path(), drag, p).is_err());
        assert_eq!(rail.order, DEFAULT);
        assert_eq!(fs::read_to_string(dir.path().join(".texeed"))?, "existing");
        Ok(())
    }
}
