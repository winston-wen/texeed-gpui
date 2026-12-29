//! Documents outlive their views. Only a completed drop changes the tree.
use gpui::{Bounds, Pixels, ScrollHandle};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::HashSet,
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
pub enum Key {
    Source(usize),
    Preview(usize),
    Chat(usize),
    History,
    Relations,
    Settings,
}
impl Key {
    pub fn index(self) -> usize {
        match self {
            Self::Source(i) | Self::Preview(i) | Self::Chat(i) => i,
            Self::History | Self::Relations | Self::Settings => 0,
        }
    }
    pub fn preview(self) -> bool {
        matches!(self, Self::Preview(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}
impl Edge {
    pub fn nearest(x: f32, y: f32, band: f32) -> Option<Self> {
        let dx = x.min(1. - x);
        let dy = y.min(1. - y);
        if dx.min(dy) > band || dx.min(dy) < 0. {
            return None;
        }
        Some(if dx < dy {
            if x < 0.5 { Self::Left } else { Self::Right }
        } else if y < 0.5 {
            Self::Top
        } else {
            Self::Bottom
        })
    }
    pub fn rows(self) -> bool {
        matches!(self, Self::Top | Self::Bottom)
    }
    pub fn first(self) -> bool {
        matches!(self, Self::Top | Self::Left)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drop {
    Insert(usize),
    Merge,
    Split(Edge),
    Outer(Edge),
    Corner { right: bool, bottom: bool },
    Fill,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    One,
    All,
    Others,
    Left,
    Right,
}

#[derive(Clone)]
pub struct Region {
    pub id: usize,
    pub divider: Rc<std::cell::OnceCell<gpui::FocusHandle>>,
    pub bounds: Rc<Cell<Bounds<Pixels>>>,
}
impl Default for Region {
    fn default() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            divider: Default::default(),
            bounds: Default::default(),
        }
    }
}
#[derive(Clone, Default)]
pub struct Strip {
    handle: ScrollHandle,
    pub revealed: Rc<Cell<Option<(Key, usize, Pixels)>>>,
    pub tracking: Rc<Cell<bool>>,
}
impl std::ops::Deref for Strip {
    type Target = ScrollHandle;
    fn deref(&self) -> &ScrollHandle {
        &self.handle
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Group {
    pub keys: Vec<Key>,
    pub active: Key,
    #[serde(skip)]
    pub strip: Strip,
}
impl Group {
    fn select(&mut self, key: Key) {
        if let Some(i) = self.keys.iter().position(|k| *k == key) {
            self.active = key;
            self.strip.scroll_to_item(i);
        }
    }
    pub fn range(&self, key: Key, scope: Scope) -> Vec<Key> {
        let Some(i) = self.keys.iter().position(|k| *k == key) else {
            return vec![];
        };
        self.keys
            .iter()
            .enumerate()
            .filter_map(|(j, &k)| {
                match scope {
                    Scope::One => i == j,
                    Scope::All => true,
                    Scope::Others => i != j,
                    Scope::Left => j < i,
                    Scope::Right => j > i,
                }
                .then_some(k)
            })
            .collect()
    }
    fn remove(&mut self, keys: &[Key]) {
        let i = self
            .keys
            .iter()
            .position(|k| *k == self.active)
            .unwrap_or(0);
        self.keys.retain(|k| !keys.contains(k));
        if !self.keys.is_empty() && keys.contains(&self.active) {
            self.select(self.keys[i.min(self.keys.len() - 1)])
        }
    }
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Node {
    #[serde(default)]
    pub role: Role,
    #[serde(skip)]
    pub region: Region,
    pub kind: Kind,
}
// Only corner columns share their horizontal divider. An ordinary split
// permanently hands placement to the free-form layout for this workspace.
#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub enum Role {
    #[default]
    Ordinary,
    Outer {
        first: bool,
    },
    Corner {
        bottom: bool,
    },
}

#[derive(Clone, Serialize, Deserialize)]
pub enum Kind {
    Vacant,
    Leaf(Group),
    Split {
        rows: bool,
        share: f32,
        children: Box<[Node; 2]>,
    },
}
mod corners;
impl Node {
    fn leaf(key: Key) -> Self {
        Self {
            role: Role::Ordinary,
            region: Region::default(),
            kind: Kind::Leaf(Group {
                keys: vec![key],
                active: key,
                strip: Strip::default(),
            }),
        }
    }
    fn split(&mut self, key: Key, edge: Edge) {
        let mut children = [self.clone(), Self::leaf(key)];
        if edge.first() {
            children.swap(0, 1)
        }
        *self = Self {
            role: Role::Ordinary,
            region: Region::default(),
            kind: Kind::Split {
                rows: edge.rows(),
                share: 0.5,
                children: Box::new(children),
            },
        }
    }
    pub fn find(&self, f: &impl Fn(&Group) -> bool) -> Option<(&Region, &Group)> {
        match &self.kind {
            Kind::Vacant => None,
            Kind::Leaf(g) => f(g).then_some((&self.region, g)),
            Kind::Split { children, .. } => children.iter().find_map(|n| n.find(f)),
        }
    }
    pub fn node(&mut self, id: usize) -> Option<&mut Self> {
        if self.region.id == id {
            return Some(self);
        }
        match &mut self.kind {
            Kind::Vacant | Kind::Leaf(_) => None,
            Kind::Split { children, .. } => children.iter_mut().find_map(|n| n.node(id)),
        }
    }
    fn prune(mut self) -> Option<Self> {
        match self.kind {
            Kind::Vacant => None,
            Kind::Leaf(ref g) => {
                if g.keys.is_empty() {
                    None
                } else {
                    Some(self)
                }
            }
            Kind::Split {
                children,
                share,
                rows,
            } => {
                let [a, b] = *children;
                let mut pair = [a.prune(), b.prune()];
                if let Role::Corner { bottom } = self.role {
                    if pair[usize::from(bottom)].is_some() {
                        pair[usize::from(!bottom)].get_or_insert_with(Node::vacant);
                    }
                } else if self.role == Role::Ordinary
                    && !rows
                    && pair
                        .iter()
                        .flatten()
                        .any(|c| matches!(c.role, Role::Corner { .. }))
                {
                    for side in &mut pair {
                        side.get_or_insert_with(Node::vacant);
                    }
                }
                let [a, b] = pair;
                match (a, b) {
                    (Some(a), Some(b)) => {
                        self.kind = Kind::Split {
                            children: Box::new([a, b]),
                            share,
                            rows,
                        };
                        Some(self)
                    }
                    (a, b) => a.or(b),
                }
            }
        }
    }
    fn remap(&mut self, map: &impl Fn(Key) -> Option<Key>, used: &mut HashSet<Key>) {
        match &mut self.kind {
            Kind::Vacant => (),
            Kind::Leaf(g) => {
                g.keys = g
                    .keys
                    .iter()
                    .filter_map(|k| map(*k))
                    .filter(|k| used.insert(*k))
                    .collect();
                if let Some(&first) = g.keys.first() {
                    g.select(
                        map(g.active)
                            .filter(|k| g.keys.contains(k))
                            .unwrap_or(first),
                    );
                }
            }
            Kind::Split {
                children, share, ..
            } => {
                *share = share.clamp(0.05, 0.95);
                for child in children.iter_mut() {
                    child.remap(map, used)
                }
            }
        }
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Layout {
    #[serde(default)]
    pub free: bool,
    pub root: Option<Node>,
    pub focused: Option<Key>,
}
impl Layout {
    pub fn owner(&self, key: Key) -> Option<(&Region, &Group)> {
        self.root.as_ref()?.find(&|g| g.keys.contains(&key))
    }
    fn group(&mut self, id: usize) -> Option<&mut Group> {
        if let Kind::Leaf(g) = &mut self.root.as_mut()?.node(id)?.kind {
            Some(g)
        } else {
            None
        }
    }
    // A PDF index identifies a compile entry. It may be unrelated to the
    // document in the last editor, even in a two-pane layout.
    pub fn visible_editor(&self, last: Option<usize>) -> Option<usize> {
        if let Some(Key::Source(i)) = self.focused
            && self.owner(Key::Source(i))?.1.active == Key::Source(i)
        {
            return Some(i);
        }
        if let Some(i) = last
            && self
                .owner(Key::Source(i))
                .is_some_and(|(_, g)| g.active == Key::Source(i))
        {
            return Some(i);
        }
        let (_, group) = self
            .root
            .as_ref()?
            .find(&|g| matches!(g.active, Key::Source(_)))?;
        Some(group.active.index())
    }
    pub fn cycle(&self, reverse: bool) -> Option<Key> {
        let (_, g) = self.owner(self.focused?)?;
        let i = g.keys.iter().position(|k| *k == g.active)?;
        let n = g.keys.len();
        Some(g.keys[(i + if reverse { n - 1 } else { 1 }) % n])
    }
    pub fn select(&mut self, key: Key) {
        let Some((r, _)) = self.owner(key) else {
            return;
        };
        self.group(r.id).unwrap().select(key);
        self.focused = Some(key)
    }
    pub fn open(&mut self, key: Key) {
        if self.owner(key).is_none() {
            if let Some(root) = &self.root {
                let target = if matches!(key, Key::Chat(_) | Key::History | Key::Relations) {
                    self.focused
                        .and_then(|key| self.owner(key))
                        .or_else(|| root.find(&|_| true))
                } else {
                    root.find(&|g| {
                        g.keys.iter().any(|k| match key {
                            Key::Settings | Key::Preview(_) => {
                                matches!(k, Key::Settings | Key::Preview(_))
                            }
                            _ => matches!(k, Key::Source(_)),
                        })
                    })
                };
                if let Some((r, _)) = target {
                    self.group(r.id).unwrap().keys.push(key);
                } else {
                    self.root.as_mut().unwrap().split(
                        key,
                        if key.preview() || key == Key::Settings {
                            Edge::Right
                        } else {
                            Edge::Left
                        },
                    );
                }
            } else {
                self.root = Some(Node::leaf(key))
            }
        }
        self.select(key)
    }
    fn prune(&mut self) {
        self.root = self.root.take().and_then(Node::prune);
        if self.focused.is_none_or(|k| self.owner(k).is_none()) {
            self.focused = self
                .root
                .as_ref()
                .and_then(|n| n.find(&|_| true))
                .map(|(_, g)| g.active)
        }
    }
    /// Preview selection follows tab order, independently of keyboard focus.
    pub fn first_preview(&self) -> Option<usize> {
        let (_, group) = self
            .root
            .as_ref()?
            .find(&|g| g.keys.iter().any(|k| k.preview()))?;
        group.keys.iter().find_map(|k| match k {
            Key::Preview(i) => Some(*i),
            _ => None,
        })
    }
    pub fn close(&mut self, key: Key, scope: Scope) -> Vec<Key> {
        let Some((r, g)) = self.owner(key) else {
            return vec![];
        };
        let removed = g.range(key, scope);
        let old = self.focused;
        let g = self.group(r.id).unwrap();
        g.remove(&removed);
        if old.is_some_and(|k| removed.contains(&k)) {
            self.focused = (!g.keys.is_empty()).then_some(g.active)
        }
        self.prune();
        removed
    }
    pub fn relocate(&mut self, key: Key, target: usize, action: Drop) {
        let Some((r, g)) = self.owner(key) else {
            return;
        };
        let source = r.id;
        if let Drop::Corner { right, bottom } = action {
            if key.preview() && !self.free {
                self.place_corner(key, right, bottom);
            }
            return;
        }
        if action == Drop::Fill {
            let Some(root) = self.root.as_mut() else {
                return;
            };
            if let Some(slot) = root.node(target).filter(|s| matches!(s.kind, Kind::Vacant)) {
                *slot = Node::leaf(key);
                self.group(source).unwrap().remove(&[key]);
                self.prune();
                self.select(key)
            }
            return;
        }
        if source == target {
            match action {
                Drop::Insert(i) => {
                    let old = g.keys.iter().position(|k| *k == key).unwrap();
                    let g = self.group(target).unwrap();
                    g.keys.remove(old);
                    g.keys
                        .insert((i - usize::from(i > old)).min(g.keys.len()), key);
                    g.select(g.active);
                    return;
                }
                Drop::Merge => return,
                Drop::Split(_) if g.keys.len() == 1 => return,
                _ => {}
            }
        }
        if !matches!(action, Drop::Outer(_)) && self.group(target).is_none() {
            return;
        }
        self.group(source).unwrap().remove(&[key]);
        match action {
            Drop::Corner { .. } | Drop::Fill => unreachable!(),
            Drop::Split(edge) => {
                self.free = true;
                let root = self.root.as_mut().unwrap();
                root.release_grid();
                root.node(target).unwrap().split(key, edge)
            }
            Drop::Outer(edge) => {
                let root = self.root.as_mut().unwrap();
                root.split(key, edge);
                root.role = Role::Outer {
                    first: edge.first(),
                };
            }
            Drop::Merge | Drop::Insert(_) => {
                let g = self.group(target).unwrap();
                let idx = if let Drop::Insert(i) = action {
                    i.min(g.keys.len())
                } else {
                    g.keys.len()
                };
                g.keys.insert(idx, key);
            }
        }
        self.prune();
        self.select(key)
    }
    pub fn remap(&mut self, map: impl Fn(Key) -> Option<Key>) {
        if let Some(root) = &mut self.root {
            root.remap(&map, &mut HashSet::new());
            self.focused = self
                .focused
                .and_then(map)
                .and_then(|k| self.owner(k).map(|(_, g)| g.active));
            self.prune();
        } else {
            self.focused = None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Key::*;
    fn pair() -> Layout {
        let mut tree = Layout::default();
        for i in 0..2 {
            tree.open(Preview(i));
            tree.open(Source(i))
        }
        tree
    }
    fn group(tree: &Layout, key: Key) -> &Group {
        tree.owner(key).unwrap().1
    }
    fn drop_on(tree: &mut Layout, key: Key, to: Key, action: Drop) {
        let id = tree.owner(to).unwrap().0.id;
        tree.relocate(key, id, action)
    }
    #[test]
    fn edit_commands_resolve_a_visible_document_independently_of_preview() {
        let mut tree = pair();
        assert_eq!(tree.visible_editor(Some(0)), Some(1));
        tree.select(Preview(0));
        assert_eq!(tree.visible_editor(Some(0)), Some(1));
        drop_on(&mut tree, Source(0), Source(1), Drop::Split(Edge::Bottom));
        tree.select(Preview(1));
        assert_eq!(tree.visible_editor(Some(0)), Some(0));
        assert_eq!(tree.visible_editor(Some(1)), Some(1));
        tree.close(Source(0), Scope::One);
        assert_eq!(tree.visible_editor(Some(0)), Some(1));
        tree.close(Source(1), Scope::One);
        assert_eq!(tree.visible_editor(Some(1)), None);
    }
    #[test]
    fn new_chat_follows_the_focused_group_and_existing_chat_keeps_its_owner() {
        let mut tree = pair();
        tree.select(Preview(1));
        tree.open(Chat(0));
        assert_eq!(group(&tree, Preview(0)).active, Chat(0));
        tree.select(Source(1));
        tree.open(Chat(1));
        tree.open(Chat(0));
        assert_eq!(group(&tree, Source(1)).active, Chat(1));
        assert_eq!(tree.focused, Some(Chat(0)));
        assert_eq!(tree.cycle(true), Some(Preview(1)));
        tree.close(Chat(0), Scope::One);
        assert!(tree.owner(Chat(1)).is_some());
    }
    #[test]
    fn nearest_edge_relative_and_ties_use_rows() {
        assert_eq!(Edge::nearest(0.24, 0.5, 0.24), Some(Edge::Left));
        assert_eq!(Edge::nearest(0.241, 0.5, 0.24), None);
        assert_eq!(Edge::nearest(0.1, 0.1, 0.24), Some(Edge::Top));
        assert_eq!(Edge::nearest(0.85, 0.70, 0.24), Some(Edge::Right));
        assert_eq!(Edge::nearest(0.5, 0.96, 0.07), Some(Edge::Bottom));
    }
    #[test]
    fn reorder_keeps_selection_and_focus_and_cycle_stays_local() {
        let mut t = pair();
        t.open(Source(2));
        t.select(Preview(0));
        drop_on(&mut t, Source(0), Source(1), Drop::Insert(3));
        assert_eq!(group(&t, Source(2)).keys, [Source(1), Source(2), Source(0)]);
        assert_eq!(group(&t, Source(2)).active, Source(2));
        assert_eq!(t.cycle(true), Some(Preview(1)));
        drop_on(&mut t, Source(2), Preview(1), Drop::Insert(1));
        assert_eq!(t.focused, Some(Source(2)));
        assert_eq!(t.cycle(true), Some(Preview(0)));
        assert_eq!(t.cycle(false), Some(Preview(1)));
        assert_eq!(group(&t, Source(1)).active, Source(0))
    }
    #[test]
    fn four_panes_restore_remap_and_prune() {
        let mut t = pair();
        drop_on(&mut t, Preview(1), Source(1), Drop::Split(Edge::Top));
        drop_on(&mut t, Source(1), Preview(0), Drop::Split(Edge::Bottom));
        let Kind::Split {
            rows: false,
            children,
            ..
        } = &t.root.as_ref().unwrap().kind
        else {
            panic!()
        };
        for (n, keys) in children
            .iter()
            .zip([[Preview(1), Source(0)], [Preview(0), Source(1)]])
        {
            let Kind::Split {
                rows: true,
                children,
                ..
            } = &n.kind
            else {
                panic!()
            };
            for (pane, k) in children.iter().zip(keys) {
                assert_eq!(pane.find(&|_| true).unwrap().1.keys, [k])
            }
        }
        let mut restored: Layout =
            serde_json::from_slice(&serde_json::to_vec(&t).unwrap()).unwrap();
        restored.remap(|k| match k {
            Source(1) => Some(Source(0)),
            Preview(1) => Some(Preview(0)),
            _ => None,
        });
        assert_eq!(restored.focused, Some(Source(0)));
        drop_on(&mut restored, Preview(0), Source(0), Drop::Merge);
        assert!(matches!(
            restored.root.as_ref().unwrap().kind,
            Kind::Leaf(_)
        ));
        restored.close(Preview(0), Scope::One);
        assert_eq!(restored.focused, Some(Source(0)));
        restored.close(Source(0), Scope::All);
        assert!(restored.root.is_none() && restored.focused.is_none())
    }
    #[test]
    fn remaining_preview_uses_tab_order_and_preserves_source_focus() {
        let mut t = pair();
        t.open(Preview(2));
        t.select(Source(1));
        assert_eq!(t.close(Preview(1), Scope::Left), [Preview(0)]);
        assert_eq!(t.first_preview(), Some(1));
        assert_eq!(t.focused, Some(Source(1)));
        assert_eq!(t.close(Preview(2), Scope::Others), [Preview(1)]);
        assert_eq!(t.first_preview(), Some(2));
        t.close(Preview(2), Scope::All);
        assert_eq!(t.first_preview(), None);
        assert_eq!(t.focused, Some(Source(1)));
    }
    #[test]
    fn close_ranges_apply_only_within_one_group() {
        for (scope, want) in [
            (Scope::Others, vec![Source(0), Source(2)]),
            (Scope::Left, vec![Source(0)]),
            (Scope::Right, vec![Source(2)]),
        ] {
            let mut t = pair();
            t.open(Source(2));
            assert_eq!(t.close(Source(1), scope), want);
            assert_eq!(group(&t, Preview(0)).keys, [Preview(0), Preview(1)])
        }
    }
}
#[cfg(test)]
mod row_tests {
    use super::{Drop, Edge, Key::*, Kind, Layout};

    #[test]
    fn split_rows_into_columns_and_move_preview_outside() {
        let mut t = Layout::default();
        for i in 0..2 {
            t.open(Source(i));
        }
        let source = t.owner(Source(1)).unwrap().0.id;
        t.relocate(Source(0), source, Drop::Split(Edge::Top));
        t.open(Preview(0));
        let top = t.owner(Source(0)).unwrap().0.id;
        t.relocate(Preview(0), top, Drop::Split(Edge::Right));
        t.open(Preview(1));
        let lower = t.owner(Source(1)).unwrap().0.id;
        t.relocate(Preview(1), lower, Drop::Split(Edge::Left));
        let root = t.root.as_ref().unwrap();
        let Kind::Split {
            rows: true,
            children,
            ..
        } = &root.kind
        else {
            panic!()
        };
        for row in children.iter() {
            assert!(matches!(row.kind, Kind::Split { rows: false, .. }))
        }
        t.relocate(Preview(1), root.region.id, Drop::Outer(Edge::Right));
        let Kind::Split {
            rows: false,
            children,
            ..
        } = &t.root.as_ref().unwrap().kind
        else {
            panic!()
        };
        assert_eq!(children[1].find(&|_| true).unwrap().1.keys, [Preview(1)]);
        assert!(matches!(children[0].kind, Kind::Split { rows: true, .. }))
    }
}
