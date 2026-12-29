//! Catalog-only layout. Use the weakly connected component to handle
//! disconnected projects, missing parents, cycles and parallel routes.
use super::*;
use gpui_component::{h_flex, tooltip::Tooltip};
use std::{
    collections::{HashSet, VecDeque},
    rc::Rc,
};
#[derive(Default)]
pub(super) struct Selection {
    current: Option<usize>,
    chosen: Option<usize>,
    scroll: UniformListScrollHandle,
    horizontal: ScrollHandle,
}
impl Selection {
    pub(super) fn new(i: usize) -> Self {
        Self {
            current: Some(i),
            chosen: Some(i),
            ..Self::default()
        }
    }
}
struct Vertex {
    slot: usize,
    depth: usize,
}
#[derive(Debug, PartialEq)]
struct Edge {
    from: usize,
    to: usize,
    lane: usize,
}
struct Graph {
    current: usize,
    nodes: Vec<Vertex>,
    edges: Vec<Edge>,
}
fn layout(current: usize, edges: &[(usize, usize)]) -> Graph {
    let mut neighbors = HashMap::<usize, Vec<usize>>::new();
    let mut incoming = HashSet::new();
    for &(from, to) in edges {
        neighbors.entry(from).or_default().push(to);
        neighbors.entry(to).or_default().push(from);
        incoming.insert(to);
    }
    let distances = |root| {
        let mut depths = HashMap::from([(root, 0)]);
        let mut q = VecDeque::from([root]);
        while let Some(i) = q.pop_front() {
            let d = depths[&i] + 1;
            for &j in neighbors.get(&i).into_iter().flatten() {
                depths.entry(j).or_insert_with(|| {
                    q.push_back(j);
                    d
                });
            }
        }
        depths
    };
    let depth = distances(current);
    let root = depth
        .keys()
        .filter(|i| !incoming.contains(*i))
        .min()
        .copied()
        .unwrap_or(current);
    let depth = if root == current {
        depth
    } else {
        distances(root)
    };
    let mut nodes = vec![];
    let mut row = HashMap::new();
    let mut pending = vec![root];
    while let Some(i) = pending.pop() {
        if row.contains_key(&i) {
            continue;
        }
        row.insert(i, nodes.len());
        nodes.push(Vertex {
            slot: i,
            depth: depth[&i],
        });
        if let Some(children) = neighbors.get(&i) {
            pending.extend(children.iter().rev().copied())
        }
    }
    let mut lanes = HashMap::new();
    let edges = edges
        .iter()
        .filter_map(|(a, b)| {
            let (&from, &to) = (row.get(a)?, row.get(b)?);
            let n = lanes.entry((from.min(to), from.max(to))).or_insert(0);
            let lane = *n;
            *n += 1;
            Some(Edge { from, to, lane })
        })
        .collect();
    Graph {
        current,
        nodes,
        edges,
    }
}
fn graph(book: &Book, selection: &Selection) -> Option<Graph> {
    let ids = book
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.is_null())
        .map(|(i, _)| (book.id(i), i))
        .collect::<HashMap<_, _>>();
    let current = selection
        .current
        .filter(|i| book.rows().get(*i).is_some_and(|r| !r.is_null()))
        .or_else(|| (0..book.rows().len()).find(|i| book.active(*i)))?;
    let links = book
        .rows()
        .iter()
        .enumerate()
        .filter_map(|(i, r)| Some((*ids.get(r["Header"]["ParentConversationId"].as_str()?)?, i)))
        .collect::<Vec<_>>();
    Some(layout(current, &links))
}
fn inset(v: &Vertex) -> f32 {
    90. + v.depth.min(6) as f32 * 42.
}
impl Workspace {
    pub(crate) fn graph_key(&mut self, k: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if !matches!(k, "up" | "down" | "enter") {
            return false;
        }
        let Some(graph) = self.ai.book.as_ref().and_then(|b| graph(b, &self.ai.graph)) else {
            return false;
        };
        let selection = &mut self.ai.graph;
        let pos = graph
            .nodes
            .iter()
            .position(|v| v.slot == selection.chosen.unwrap_or(graph.current))
            .unwrap_or(0);
        if k == "enter" {
            if let Err(e) = self.open_chat(graph.nodes[pos].slot, w, cx) {
                self.message = format!("{e:#}")
            }
        } else {
            let next = if k == "up" {
                pos.saturating_sub(1)
            } else {
                (pos + 1).min(graph.nodes.len() - 1)
            };
            selection.chosen = Some(graph.nodes[next].slot);
            selection.scroll.scroll_to_item(next, ScrollStrategy::Top)
        }
        cx.notify();
        true
    }
    pub(crate) fn relations_view(&self, cx: &Context<Self>) -> Div {
        let p = self.p;
        let view = div().flex_1().min_h_0().min_w_0().bg(p.bg);
        let Some(g) = self.ai.book.as_ref().and_then(|b| graph(b, &self.ai.graph)) else {
            return view.child("暂无会话关系");
        };
        let graph = Rc::new(g);
        let chosen = self.ai.graph.chosen.unwrap_or(graph.current);
        let width = graph.nodes.iter().map(inset).fold(0., f32::max) + 284.;
        let list = uniform_list(
            "relation-nodes",
            graph.nodes.len(),
            cx.processor(move |ws, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|row| {
                        let node = &graph.nodes[row];
                        let i = node.slot;
                        let title = ws.ai.title(i);
                        let label = title.clone();
                        let g = graph.clone();
                        let links = canvas(
                            |_, _, _| (),
                            move |b, _, w, _| {
                                let mut line = |x: f32, y: f32, width: f32, height: f32| {
                                    w.paint_quad(fill(
                                        Bounds::new(
                                            b.origin + point(px(x), px(y)),
                                            size(px(width), px(height)),
                                        ),
                                        p.muted,
                                    ));
                                };
                                for edge in &g.edges {
                                    let lo = edge.from.min(edge.to);
                                    let hi = edge.from.max(edge.to);
                                    if row < lo || row > hi {
                                        continue;
                                    }
                                    let x = inset(&g.nodes[edge.from])
                                        .min(inset(&g.nodes[edge.to]))
                                        - 26.
                                        - 8. * edge.lane as f32;
                                    let y = if row == edge.from { 32. } else { 46. };
                                    let y1 = if row == lo {
                                        if lo == hi { 32. } else { y }
                                    } else {
                                        0.
                                    };
                                    let y2 = if row == hi {
                                        if lo == hi { 46. } else { y }
                                    } else {
                                        78.
                                    };
                                    line(x, y1, 1., y2 - y1);
                                    let right = inset(&g.nodes[row]);
                                    if row == edge.from {
                                        line(x, 32., right - x, 1.)
                                    }
                                    if row == edge.to {
                                        line(x, 46., right - x - 3., 1.);
                                        for step in 0..6 {
                                            let s = step as f32;
                                            line(right - 3. - s, 46. - s * 0.67, 1., 1. + s * 1.34)
                                        }
                                    }
                                }
                            },
                        )
                        .absolute()
                        .inset_0();
                        div()
                            .relative()
                            .w_full()
                            .h(px(78.))
                            .pt(px(12.))
                            .pl(px(inset(node)))
                            .child(links)
                            .child(
                                h_flex()
                                    .id(("relation", i))
                                    .w(px(260.))
                                    .h(px(54.))
                                    .px_3()
                                    .gap_2()
                                    .rounded_md()
                                    .bg(if i == graph.current { p.code } else { p.panel })
                                    .border_1()
                                    .border_color(if i == chosen { p.accent } else { p.line })
                                    .cursor_pointer()
                                    .hover(move |d| d.bg(p.hover))
                                    .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .text_ellipsis()
                                            .text_color(p.ink)
                                            .text_size(px(14.))
                                            .child(title),
                                    )
                                    .when(i == graph.current, |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .text_color(p.heading)
                                                .child("当前"),
                                        )
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |ws, e: &MouseDownEvent, w, cx| {
                                            ws.ai.graph.chosen = Some(i);
                                            w.focus(&ws.focus, cx);
                                            if e.click_count == 2
                                                && let Err(e) = ws.open_chat(i, w, cx)
                                            {
                                                ws.message = format!("{e:#}")
                                            }
                                            cx.notify()
                                        }),
                                    ),
                            )
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.ai.graph.scroll)
        .size_full();
        view.child(
            div()
                .id("relation-scroll")
                .track_scroll(&self.ai.graph.horizontal)
                .size_full()
                .overflow_x_scroll()
                .child(div().min_w(px(width)).size_full().child(list)),
        )
        .child(
            gpui_component::scroll::Scrollbar::horizontal(&self.ai.graph.horizontal)
                .id("relations-x"),
        )
        .child(gpui_component::scroll::Scrollbar::vertical(&self.ai.graph.scroll).id("relations-y"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn routes_and_connected_component() {
        let g = layout(2, &[(1, 2), (2, 1), (2, 2), (7, 8)]);
        assert_eq!(g.nodes.len(), 2);
        assert_eq!(g.nodes[0].slot, 2);
        assert_eq!(g.edges[1].lane, 1);
        assert_eq!(g.edges.len(), 3);
        let g = layout(3, &[(1, 2), (1, 3), (2, 4)]);
        assert_eq!(
            g.nodes.iter().map(|v| v.slot).collect::<Vec<_>>(),
            [1, 2, 4, 3]
        );
        assert_eq!(g.nodes[2].depth, 2);
    }
}
