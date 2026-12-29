//! Add navigation targets at source boundaries. GPUI handles line wrapping.
//! An empty MarkdownNode::text keeps the target out of selection and copying.
use super::*;
use gpui_component::text::{
    MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use marks::Region;
use std::sync::Arc;
#[derive(Clone, Copy)]
enum Destination {
    Chat(usize),
    Turn(usize),
    Draft(bool),
}
struct Link {
    region: Region,
    end: usize,
    order: (usize, usize),
    label: String,
    target: Destination,
}
pub(super) struct Links {
    prefix: String,
    links: Vec<Link>,
}
fn span(
    region: Region,
    rows: &[Row],
    anchor: &Value,
    before: &Value,
    after: &Value,
) -> Option<usize> {
    let src = &rows[region.n].form.segments[region.s?].text;
    let mark = json!({"Anchor":anchor,"ContextBefore":before,"ContextAfter":after});
    let at = marks::resolve(src, &mark)?;
    Some(
        at + anchor["gpuiSource"]
            .as_str()
            .unwrap_or_else(|| text(&anchor["Quote"]))
            .len(),
    )
}
impl Links {
    pub fn build(book: &Book, i: usize, rows: &[Row]) -> Option<Arc<Self>> {
        let mut links = vec![];
        let turns = book.turns(i);
        let mut add = |anchor: &Value,
                       before: &Value,
                       after: &Value,
                       label: String,
                       target: Destination,
                       id: String| {
            let Some(n) = turns.iter().position(|t| t["Id"] == anchor["TurnId"]) else {
                return;
            };
            let loc = revision::link_position(&turns[n], &id);
            let order = loc.as_ref().map_or((usize::MAX, links.len()), |l| l.2);
            let Some(s) = rows[n].form.segments.iter().position(|seg| {
                seg.id
                    == loc
                        .as_ref()
                        .map_or_else(|| text(&anchor["SegmentId"]), |l| l.0.as_str())
                    || seg.id.is_empty()
                        && anchor["SegmentId"] == format!("{}-answer", text(&anchor["TurnId"]))
            }) else {
                return;
            };
            let region = Region::answer(i, n, s);
            if let Some(end) = loc
                .map(|l| l.1)
                .or_else(|| span(region, rows, anchor, before, after))
            {
                links.push(Link {
                    region,
                    end,
                    order,
                    label,
                    target,
                });
            }
        };
        for (j, r) in book.rows().iter().enumerate() {
            let h = &r["Header"];
            if h["ParentConversationId"] == book.id(i) {
                add(
                    &h["BranchAnchor"],
                    &h["BranchContextBefore"],
                    &h["BranchContextAfter"],
                    text(&h["Title"]).to_owned(),
                    Destination::Chat(j),
                    book.id(j).to_owned(),
                )
            }
        }
        for (n, t) in turns.iter().enumerate() {
            for (index, e) in array(&t["SentAnnotations"]).iter().enumerate() {
                let meta = &e[branch::META];
                if e["AnswerAnchor"].is_object()
                    && (meta.is_null() || meta["SourceConversationId"] == book.id(i))
                {
                    add(
                        &e["AnswerAnchor"],
                        &meta["ContextBefore"],
                        &meta["ContextAfter"],
                        format!("[{}]", n + 1),
                        Destination::Turn(n),
                        format!("turn:{}:{index}", text(&t["Id"])),
                    )
                }
            }
        }
        links.sort_by_key(|l| (l.end, l.order));
        (!links.is_empty()).then(|| {
            Arc::new(Self {
                prefix: format!("TE{}L", uuid::Uuid::new_v4().simple()),
                links,
            })
        })
    }
    pub fn draft(region: Region, items: impl Iterator<Item = (usize, String, bool)>) -> Arc<Self> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        let links = items
            .enumerate()
            .map(|(i, item)| {
                item.hash(&mut hash);
                let (end, label, bookmark) = item;
                Link {
                    region,
                    end,
                    label,
                    order: (0, i),
                    target: Destination::Draft(bookmark),
                }
            })
            .collect();
        Arc::new(Self {
            prefix: format!("TED{:x}L", hash.finish()),
            links,
        })
    }
    pub fn insertions<'a>(
        &'a self,
        region: Region,
        range: &'a std::ops::Range<usize>,
    ) -> impl DoubleEndedIterator<Item = (usize, usize)> + 'a {
        self.links
            .iter()
            .enumerate()
            // Mapping::display already advances past inserted links at the
            // same position. Visit ties in their stored paragraph order.
            .filter(move |(_, l)| {
                l.region == region
                    && (l.end > range.start || l.end == 0 && range.start == 0)
                    && l.end <= range.end
            })
            .map(|(ix, l)| (ix, l.end))
    }
}
pub(super) struct Plugin {
    pub owner: WeakEntity<Workspace>,
    pub links: Arc<Links>,
}
impl Plugin {
    pub fn token(&self, index: usize, previous: Option<u8>, next: Option<u8>) -> String {
        let mark = if previous == Some(b'\x60') || next == Some(b'\x60') {
            '$'
        } else {
            '\x60'
        };
        format!("{mark}{}{index}{mark}", self.links.prefix)
    }
}
impl MarkdownPlugin for Plugin {
    fn name(&self) -> &str {
        "texeed-conversation"
    }
    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let s = match node {
            Node::InlineCode(c) => &c.value,
            Node::InlineMath(m) => &m.value,
            _ => return None,
        };
        let idx = s.strip_prefix(&self.links.prefix)?.parse::<usize>().ok()?;
        let l = self.links.links.get(idx)?;
        Some(
            MarkdownNode::new("texeed-conversation", idx)
                .text("")
                .accessibility_label(l.label.clone()),
        )
    }
    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let j = *node.data::<usize>().unwrap();
        let link = &self.links.links[j];
        let target = link.target;
        let owner = self.owner.clone();
        let i = link.region.i;
        let color = owner
            .read_with(cx, |ws, _| ws.p.heading)
            .unwrap_or_else(|_| gpui::white());
        let mark = if matches!(target, Destination::Draft(true)) {
            "◆"
        } else {
            "🗨️"
        };
        let entry = div()
            .id(("excerpt-link", j))
            .text_color(color)
            .child(format!("{mark} {}", link.label));
        if matches!(target, Destination::Draft(_)) {
            return entry;
        }
        entry
            .cursor_pointer()
            .hover(|d| d.underline())
            .on_click(move |_, w, cx| {
                let _ = owner.update(cx, |ws, cx| match target {
                    Destination::Chat(j) => {
                        if let Err(e) = ws.open_chat(j, w, cx) {
                            ws.message = format!("{e:#}")
                        }
                    }
                    Destination::Turn(n) => ws.reveal_chat_position(i, n, None, w, cx),
                    Destination::Draft(_) => {}
                });
                cx.stop_propagation()
            })
    }
}
impl Session {
    pub(super) fn refresh_links(&mut self) {
        let Some(b) = self.book.as_ref() else { return };
        for (&i, c) in &mut self.chats {
            let links = Links::build(b, i, &c.rows);
            if c.links.is_none() && links.is_none() {
                continue;
            }
            let mut touched = vec![];
            for l in c.links.iter().chain(&links).flat_map(|l| &l.links) {
                let item = folding::visible(&c.viewport.items, l.region.n);
                if !touched.contains(&item) {
                    c.viewport.list.remeasure_items(item..item + 1);
                    touched.push(item)
                }
            }
            c.links = links;
        }
    }
}
