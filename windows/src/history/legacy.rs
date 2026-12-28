//! WPF ProjectReadingState is read only when no GPUI snapshot exists. Convert
//! names to relative paths before checking existence, including after a move.
use super::*;
use dock::{Group, Kind, Layout, Node, Role};
use serde_json::Value;
use std::{collections::BTreeMap, ops::Range};

pub(super) struct Selection {
    start: usize,
    end: usize,
    reversed: bool,
}
impl Selection {
    fn new(v: &Value) -> Option<Self> {
        let caret = v["CaretOffset"].as_u64()? as usize;
        let len = v["SelectionLength"].as_u64().unwrap_or(0) as usize;
        let start = if len == 0 {
            caret
        } else {
            v["SelectionStart"].as_u64()? as usize
        };
        Some(Self {
            start,
            end: start.saturating_add(len),
            reversed: len > 0 && caret == start,
        })
    }
    pub(super) fn bytes(&self, text: &str, crlf: bool) -> (Range<usize>, bool) {
        let mut first = None;
        let mut units = 0;
        for (at, c) in text.char_indices() {
            if units >= self.start {
                first.get_or_insert(at);
            }
            if units >= self.end {
                return (first.unwrap_or(at)..at, self.reversed);
            }
            units += c.len_utf16() + usize::from(crlf && c == '\n');
        }
        (first.unwrap_or(text.len())..text.len(), self.reversed)
    }
}
fn strings(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(200)
}
fn num(v: &Value, default: f32) -> f32 {
    v.as_f64()
        .map(|x| x as f32)
        .filter(|x| x.is_finite())
        .unwrap_or(default)
}
fn relative(previous: &Path, path: &Path) -> Option<PathBuf> {
    let mut parts = path.components();
    if path.is_absolute() {
        for base in previous.components() {
            if !storage::same(
                Path::new(base.as_os_str()),
                Path::new(parts.next()?.as_os_str()),
            ) {
                return None;
            }
        }
    }
    let file = parts.as_path();
    if !storage::editable(file)
        || file.components().any(|c| {
            !matches!(c, Component::Normal(_)) || c.as_os_str().to_string_lossy().contains(':')
        })
    {
        return None;
    }
    Some(file.to_owned())
}
struct Import<'a> {
    previous: &'a Path,
    active: Option<&'a str>,
    docs: Vec<Entry>,
    chats: Vec<String>,
    primary: Option<usize>,
}
impl Import<'_> {
    fn file(&mut self, name: &str, entry: bool) -> Option<usize> {
        let file = relative(self.previous, Path::new(name))?;
        if entry && !storage::tex(&file) {
            return None;
        }
        if let Some(i) = self.docs.iter().position(|d| storage::same(&d.file, &file)) {
            self.docs[i].entry |= entry;
            return Some(i);
        }
        if self.docs.len() >= 200 {
            return None;
        }
        self.docs.push(Entry {
            file,
            entry,
            caret: [0, 0],
            offset: [0., 0.],
            page: 0,
            width: None,
            manual_zoom: None,
            paper: None,
            previous: None,
            selections: vec![],
        });
        Some(self.docs.len() - 1)
    }
    fn tab(&mut self, s: &str) -> Option<Key> {
        Some(match s {
            "@texeed:preview" => Key::Preview(self.primary?),
            "@texeed:ai-history" => Key::History,
            "@texeed:ai-settings" => Key::Settings,
            _ if s.starts_with("@texeed:ai-relations:") => Key::Relations,
            _ if s == "@texeed:ai" || s.starts_with("@texeed:ai:") => {
                let id = s.strip_prefix("@texeed:ai:").or(self.active)?;
                let n = self.chats.iter().position(|c| c == id).unwrap_or_else(|| {
                    self.chats.push(id.to_owned());
                    self.chats.len() - 1
                });
                Key::Chat(n)
            }
            _ if s.starts_with("@texeed:preview:") => {
                Key::Preview(self.file(s.strip_prefix("@texeed:preview:")?, true)?)
            }
            _ => Key::Source(self.file(s, false)?),
        })
    }
    fn group(&mut self, tabs: &Value, active: &Value) -> Option<Node> {
        let mut keys = vec![];
        let mut current = None;
        for t in strings(tabs) {
            if let Some(k) = self.tab(t) {
                if active == t {
                    current = Some(k)
                }
                if !keys.contains(&k) {
                    keys.push(k)
                }
            }
        }
        let active = current.unwrap_or(*keys.first()?);
        Some(Node {
            region: Default::default(),
            role: Role::Ordinary,
            kind: Kind::Leaf(Group {
                keys,
                active,
                strip: Default::default(),
            }),
        })
    }
}
fn join(a: Option<Node>, b: Option<Node>, rows: bool, share: f32) -> Option<Node> {
    match (a, b) {
        (Some(x), Some(y)) => Some(Node {
            region: Default::default(),
            role: Role::Ordinary,
            kind: Kind::Split {
                rows,
                share: share.clamp(0.05, 0.95),
                children: Box::new([x, y]),
            },
        }),
        (a, b) => a.or(b),
    }
}
fn tree(node: &Value, groups: &mut BTreeMap<u64, Node>) -> Option<Node> {
    if let Some(id) = node["Group"].as_u64() {
        return groups.remove(&id);
    }
    if !node.is_object() {
        return None;
    }
    join(
        tree(&node["First"], groups),
        tree(&node["Second"], groups),
        node["Rows"] == true,
        num(&node["Share"], 0.5),
    )
}

fn convert(v: &Value, root: &Path, active: Option<&str>) -> Result<Snapshot> {
    anyhow::ensure!(
        v.is_object() && (v["Version"].is_null() || v["Version"] == 1),
        "无法识别的旧版布局"
    );
    let entry = v["Entry"].as_str().unwrap_or("");
    let previous = Path::new(entry)
        .parent()
        .filter(|p| p.is_absolute())
        .unwrap_or(root);
    let mut data = Import {
        previous,
        active,
        docs: vec![],
        chats: vec![],
        primary: None,
    };
    data.primary = data.file(entry, true);
    for s in strings(&v["MainEntries"]) {
        data.file(s, true);
    }
    let active_entry = v["ActivePreviewEntry"]
        .as_str()
        .and_then(|s| data.file(s, true));
    let mut groups = BTreeMap::new();
    for (id, side) in [(0, "Left"), (1, "Right")] {
        if let Some(g) = data.group(&v[format!("{side}Tabs")], &v[format!("{side}Active")]) {
            groups.insert(id, g);
        }
    }
    let mut focused = v["FocusedSide"].as_u64().unwrap_or(0);
    let mut extra = vec![];
    for (ix, dock) in v["PreviewDocks"]
        .as_array()
        .into_iter()
        .flatten()
        .take(100)
        .enumerate()
    {
        let id = dock["Group"].as_u64().unwrap_or(2 + ix as u64);
        if groups.contains_key(&id) {
            continue;
        }
        if let Some(g) = data.group(&dock["Tabs"], &dock["Active"]) {
            if dock["Focused"] == true {
                focused = id
            }
            groups.insert(id, g);
            extra.push((id, dock))
        }
    }
    let selected = groups.get(&focused).and_then(|n| match &n.kind {
        Kind::Leaf(g) => Some(g.active),
        _ => None,
    });
    let mut layout = tree(&v["DockLayout"], &mut groups);
    let left = num(&v["LeftWidth"], 1.).max(1.);
    let right = num(&v["RightWidth"], 1.).max(1.);
    let free = layout.is_some();
    let mut columns = [groups.remove(&0), groups.remove(&1)];
    if !free {
        let top = num(&v["PreviewTopShare"], 0.5);
        for (id, dock) in &extra {
            let Some(label) = dock["Corner"]
                .as_str()
                .filter(|s| matches!(*s, "TopLeft" | "BottomLeft" | "TopRight" | "BottomRight"))
            else {
                continue;
            };
            let slot = &mut columns[usize::from(label.ends_with("Right"))];
            if slot
                .as_ref()
                .is_some_and(|n| matches!(n.role, Role::Corner { .. }))
            {
                continue;
            }
            if let Some(dock) = groups.remove(id) {
                let bottom = label.starts_with("Bottom");
                let mut rows = [Some(dock), Some(slot.take().unwrap_or_else(Node::vacant))];
                if bottom {
                    rows.swap(0, 1)
                }
                let [a, b] = rows;
                *slot = join(a, b, true, top);
                slot.as_mut().unwrap().role = Role::Corner { bottom };
            }
        }
        if columns
            .iter()
            .flatten()
            .any(|n| matches!(n.role, Role::Corner { .. }))
        {
            for slot in &mut columns {
                slot.get_or_insert_with(Node::vacant);
            }
        }
    }
    let [first, second] = columns;
    let columns = join(first, second, false, left / (left + right));
    layout = join(layout, columns, false, 0.5);
    for (id, d) in extra {
        if let Some(g) = groups.remove(&id) {
            let edge = d["Edge"].as_str().unwrap_or("Right");
            let rows = matches!(edge, "Top" | "Bottom");
            let share = num(&d["Share"], 0.5);
            let outer = layout.is_some();
            let first = matches!(edge, "Top" | "Left");
            layout = if first {
                join(Some(g), layout, rows, share)
            } else {
                join(layout, Some(g), rows, 1. - share)
            };
            if outer {
                layout.as_mut().unwrap().role = Role::Outer { first }
            }
        }
    }
    for (i, doc) in data.docs.iter_mut().enumerate() {
        let position = |field: &str| {
            v[field].as_object()?.iter().find_map(|(k, val)| {
                storage::same(&relative(previous, Path::new(k))?, &doc.file).then_some(val)
            })
        };
        if let Some(p) = position("Editors") {
            doc.previous = Selection::new(p);
            doc.offset = [
                -num(&p["HorizontalOffset"], 0.),
                -num(&p["VerticalOffset"], 0.),
            ]
        }
        if let Some(p) = position("PreviewPositions")
            .or_else(|| (Some(i) == data.primary).then_some(&v["Preview"]))
            && let Some(n) = p["Page"].as_u64().and_then(|x| x.checked_sub(1))
        {
            doc.page = n as usize;
            if p["FitWidth"] == false {
                doc.manual_zoom = Some(num(&p["Zoom"], 1.))
            }
            doc.paper = Some(zoom::Anchor::from_points(
                doc.page,
                [num(&p["X"], 0.), num(&p["Y"], 0.)],
            ));
        }
    }
    Ok(Snapshot {
        version: 1,
        window: placement::Placement::legacy(v),
        documents: data.docs,
        chats: data.chats,
        layout: Layout {
            free,
            root: layout,
            focused: selected,
        },
        primary: data.primary,
        active_entry,
        active_source: None,
        priority: vec![],
        sidebar: v["SidebarExpanded"] != false,
        sidebar_width: Some(num(&v["SidebarWidth"], 294.)),
        side: crate::rail::IDS
            .iter()
            .position(|&s| v["Sidebar"] == s)
            .unwrap_or(0),
    })
}
pub(super) fn load(root: &Path, entry: &Path, active: Option<&str>) -> Result<Option<Snapshot>> {
    let dir = storage::home().join("reading-history");
    if !dir.try_exists()? {
        return Ok(None);
    }
    let old = storage_id(&entry.to_string_lossy().to_uppercase());
    for key in [id(root), old] {
        let file = dir.join(format!("{key}.json"));
        if file.try_exists()? {
            anyhow::ensure!(
                file.metadata()?.len() <= 8 * 1024 * 1024,
                "旧版布局文件过大"
            );
            let v: Value = serde_json::from_slice(&fs::read(file)?)?;
            return convert(&v, root, active).map(Some);
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[::core::prelude::v1::test]
    fn corner_docks_import_with_shared_row_height() -> Result<()> {
        let old = json!({"Entry":"C:\\Old\\a.tex","MainEntries":["C:\\Old\\a.tex","C:\\Old\\b.tex"],
        "LeftTabs":["C:\\Old\\a.tex"],"PreviewTopShare":0.64,
        "PreviewDocks":[
            {"Corner":"TopLeft","Edge":"Top","Tabs":["@texeed:preview"]},
            {"Corner":"BottomRight","Edge":"Bottom","Tabs":["@texeed:preview:C:\\Old\\b.tex"]}
        ]});
        let mut snap = convert(&old, Path::new("C:\\New"), None)?;
        snap.layout.remap(Some);
        let Kind::Split {
            rows: false,
            children,
            ..
        } = snap.layout.root.unwrap().kind
        else {
            panic!()
        };
        for (i, col) in children.iter().enumerate() {
            assert_eq!(col.role, Role::Corner { bottom: i == 1 });
            assert_eq!(col.corner_share(), Some(0.64));
            let Kind::Split { children, .. } = &col.kind else {
                panic!()
            };
            assert!(matches!(&children[i].kind,Kind::Leaf(g) if g.active==Key::Preview(i)));
        }
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn moved_project_uses_names_once_and_rejects_escaping_sources() -> Result<()> {
        let old = json!({
            "Entry":"C:\\Old\\a.tex","LeftTabs":["C:\\Old\\a.tex","C:\\Else\\data.md","C:\\Old\\..\\hidden.md","D:\\other.tex","@texeed:ai"],
            "RightTabs":["@texeed:preview","@texeed:preview:C:\\old\\b.tex","C:\\Old\\a.tex"],
            "RightActive":"@texeed:preview:C:\\old\\b.tex","FocusedSide":1,
            "MainEntries":["C:\\Old\\a.tex","C:\\Old\\b.tex"],
            "Editors":{"C:\\old\\a.tex":{"CaretOffset":3,"SelectionStart":3,"SelectionLength":3}},
            "PreviewPositions":{"C:\\Old\\b.tex":{"Page":4,"Zoom":1.35,"FitWidth":false,"X":10,"Y":42}},
            "Sidebar":"search","SidebarWidth":330
        });
        let mut snap = convert(&old, Path::new("C:\\New"), Some("answer"))?;
        assert_eq!(snap.documents.len(), 2);
        assert_eq!(snap.chats, ["answer"]);
        let code = "甲\n😀乙。";
        let (range, rev) = snap.documents[0]
            .previous
            .as_ref()
            .unwrap()
            .bytes(code, true);
        assert_eq!(&code[range], "😀乙");
        assert!(rev);
        assert_eq!(snap.documents[1].manual_zoom, Some(1.35));
        assert_eq!(snap.documents[1].paper.unwrap().page, 3);
        assert_eq!(snap.side, 2);
        snap.layout.remap(Some);
        assert_eq!(snap.layout.focused, Some(Key::Preview(1)));
        assert_eq!(snap.layout.owner(Key::Preview(0)).unwrap().1.keys.len(), 2);
        assert!(
            relative(
                Path::new("C:\\Old"),
                Path::new("C:\\Old\\file.txt:other.tex")
            )
            .is_none()
        );
        Ok(())
    }
    #[::core::prelude::v1::test]
    fn disabled_duplicate_groups_never_duplicate_tabs() -> Result<()> {
        let old = json!({"Entry":"C:\\p\\a.md","LeftTabs":["C:\\p\\a.md"],
            "PreviewDocks":[{"Group":4,"Tabs":["@texeed:ai:A","@texeed:ai-history"],"Focused":true}],
            "DockLayout":{"Rows":true,"Share":0.4,"First":{"Group":0},"Second":{"First":{"Group":0},"Second":{"Group":4}}}
        });
        let mut snap = convert(&old, Path::new("D:\\project"), None)?;
        snap.layout.remap(Some);
        assert_eq!(snap.layout.focused, Some(Key::Chat(0)));
        assert_eq!(
            snap.layout.owner(Key::History).unwrap().1.active,
            Key::Chat(0)
        );
        assert!(matches!(
            snap.layout.root.unwrap().kind,
            Kind::Split { rows: true, .. }
        ));
        Ok(())
    }
}
