use super::*;

impl Node {
    pub(crate) fn vacant() -> Self {
        Self {
            role: Role::Ordinary,
            region: Region::default(),
            kind: Kind::Vacant,
        }
    }
    pub(super) fn release_grid(&mut self) {
        self.role = Role::Ordinary;
        if let Kind::Split { children, .. } = &mut self.kind {
            for child in children.iter_mut() {
                child.release_grid()
            }
        }
    }
    fn grid_mut(&mut self) -> &mut Self {
        let mut base = self;
        while let Role::Outer { first } = base.role {
            let Kind::Split { children, .. } = &mut base.kind else {
                unreachable!()
            };
            base = &mut children[usize::from(first)];
        }
        base
    }
    pub(crate) fn corner_share(&self) -> Option<f32> {
        if let Kind::Split {
            share, children, ..
        } = &self.kind
        {
            if matches!(self.role, Role::Corner { .. }) {
                return Some(*share);
            }
            return children.iter().find_map(Node::corner_share);
        }
        None
    }
    pub(crate) fn resize_corners(&mut self, to: f32) {
        if let Kind::Split {
            share, children, ..
        } = &mut self.kind
        {
            if matches!(self.role, Role::Corner { .. }) {
                *share = to
            }
            for child in children.iter_mut() {
                child.resize_corners(to)
            }
        }
    }
    fn pair(&mut self, rows: bool, first: bool, share: f32, role: Role) {
        let mut children = [std::mem::replace(self, Node::vacant()), Node::vacant()];
        if first {
            children.swap(0, 1)
        }
        self.role = role;
        self.kind = Kind::Split {
            rows,
            share,
            children: Box::new(children),
        };
    }
    fn cell(&mut self, right: bool, bottom: bool) -> Option<&mut Self> {
        if !matches!(self.kind, Kind::Split { .. }) {
            let existing_on_right =
                matches!(&self.kind,Kind::Leaf(g) if g.keys.iter().all(|k|k.preview()));
            self.pair(false, existing_on_right, 0.5, Role::Ordinary)
        }
        let top = self.corner_share().unwrap_or(0.5);
        let Kind::Split {
            rows: false,
            children,
            ..
        } = &mut self.kind
        else {
            return None;
        };
        let column = &mut children[usize::from(right)];
        if !matches!(column.kind, Kind::Split { .. }) {
            column.pair(true, !bottom, top, Role::Corner { bottom })
        }
        let Kind::Split {
            rows: true,
            children,
            ..
        } = &mut column.kind
        else {
            return None;
        };
        Some(&mut children[usize::from(bottom)])
    }
    pub(crate) fn supports_grid(&self) -> bool {
        match (self.role, &self.kind) {
            (Role::Outer { first }, Kind::Split { children, .. }) => {
                children[usize::from(first)].supports_grid()
            }
            (
                Role::Ordinary,
                Kind::Split {
                    rows: false,
                    children,
                    ..
                },
            ) => children.iter().all(Self::is_column),
            (Role::Ordinary, Kind::Vacant | Kind::Leaf(_)) => true,
            _ => false,
        }
    }
    fn is_column(&self) -> bool {
        match (self.role, &self.kind) {
            (
                Role::Corner { .. },
                Kind::Split {
                    rows: true,
                    children,
                    ..
                },
            ) => children
                .iter()
                .all(|n| matches!(n.kind, Kind::Vacant | Kind::Leaf(_))),
            (Role::Ordinary, Kind::Vacant | Kind::Leaf(_)) => true,
            _ => false,
        }
    }
}

impl Layout {
    pub(super) fn place_corner(&mut self, key: Key, right: bool, bottom: bool) {
        let Some(root) = self.root.as_mut().filter(|node| node.supports_grid()) else {
            return;
        };
        let Some((owner, _)) = root.find(&|g| g.keys.contains(&key)) else {
            return;
        };
        let owner = owner.id;
        let base = root.grid_mut();
        // Moving the only tab from a corner dock to the opposite row
        // swaps the rows, leaving the main column's other tabs together.
        if let Kind::Split { children, .. } = &mut base.kind {
            let col = &mut children[usize::from(right)];
            if let Role::Corner { bottom: old } = col.role
                && old != bottom
                && let Kind::Split { children, .. } = &mut col.kind
                && matches!(&children[usize::from(old)].kind,Kind::Leaf(g) if g.keys==[key])
            {
                col.role = Role::Corner { bottom };
                children.swap(0, 1);
                self.select(key);
                return;
            }
        }
        let Some(cell) = base.cell(right, bottom) else {
            return;
        };
        if cell.region.id != owner {
            match &mut cell.kind {
                Kind::Leaf(g) => g.keys.push(key),
                Kind::Vacant => *cell = Node::leaf(key),
                Kind::Split { .. } => return,
            }
            self.group(owner).unwrap().remove(&[key]);
        }
        self.prune();
        self.select(key);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use Key::*;
    #[test]
    fn quarter_shortcuts_survive_outer_dock_reflow_and_vacant_base() {
        let mut l = Layout::default();
        l.open(Source(0));
        for i in 0..4 {
            l.open(Preview(i))
        }
        let root = l.root.as_ref().unwrap().region.id;
        l.relocate(Preview(0), root, Drop::Outer(Edge::Top));
        for i in 0..4 {
            l.relocate(
                Preview(i),
                root,
                Drop::Corner {
                    right: i % 2 == 1,
                    bottom: i >= 2,
                },
            );
        }
        let ids = (0..4)
            .map(|i| l.owner(Preview(i)).unwrap().0.id)
            .collect::<HashSet<_>>();
        assert_eq!(ids.len(), 4);
        l.root.as_mut().unwrap().resize_corners(0.61);
        l = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        l.remap(Some);
        let Kind::Split {
            rows: false,
            children,
            ..
        } = &l.root.as_ref().unwrap().kind
        else {
            panic!()
        };
        for (col, c) in children.iter().enumerate() {
            assert_eq!(c.corner_share(), Some(0.61));
            let Kind::Split {
                rows: true,
                children,
                ..
            } = &c.kind
            else {
                panic!()
            };
            for (row, r) in children.iter().enumerate() {
                assert!(matches!(&r.kind,Kind::Leaf(g) if g.active==Preview(col+2*row)));
            }
        }
        l.close(Preview(3), Scope::One);
        let Kind::Split { children, .. } = &l.root.as_ref().unwrap().kind else {
            panic!()
        };
        let Kind::Split { children, .. } = &children[1].kind else {
            panic!()
        };
        assert!(matches!(children[1].kind, Kind::Vacant));
        let id = children[1].region.id;
        l.relocate(Preview(2), id, Drop::Fill);
        assert!(l.owner(Preview(2)).is_some());
        l.close(Preview(0), Scope::One);
        l.close(Preview(1), Scope::One);
        assert!(l.root.as_ref().unwrap().corner_share().is_none());
    }
    #[test]
    fn only_explicit_splits_release_grid() {
        let mut l = Layout::default();
        for k in [Source(0), Preview(0), Preview(1)] {
            l.open(k)
        }
        l.relocate(
            Preview(0),
            0,
            Drop::Corner {
                right: true,
                bottom: true,
            },
        );
        l.relocate(
            Preview(0),
            0,
            Drop::Corner {
                right: true,
                bottom: false,
            },
        );
        let id = l.owner(Source(0)).unwrap().0.id;
        l.relocate(Preview(1), id, Drop::Split(Edge::Bottom));
        assert!(l.free);
        let old = serde_json::to_value(&l).unwrap();
        l.relocate(
            Preview(0),
            0,
            Drop::Corner {
                right: true,
                bottom: true,
            },
        );
        assert_eq!(old, serde_json::to_value(&l).unwrap());
    }
}
