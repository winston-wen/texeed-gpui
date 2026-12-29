mod breaks;
pub(crate) use breaks::spaced;
mod cache;
pub(crate) use cache::check;
pub(crate) mod notation;
pub(crate) use tex::{Asset, Formula, compile};
mod reference;
mod tex;
pub use reference::{Location, Preview};

use crate::Workspace;
use gpui::{prelude::FluentBuilder, *};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::text::{
    InlineElement, InlineRenderContext, MarkdownExtensions, MarkdownNode, MarkdownParseContext,
    MarkdownPlugin, markdown_ast::Node,
};
use notation::Token;
use std::{fmt::Write, ops::Range, sync::Arc};

#[derive(Clone)]
struct Target {
    owner: WeakEntity<Workspace>,
    chat: usize,
    turn: usize,
    identity: Arc<()>,
    document: bool,
}
impl Target {
    fn same(&self, other: &Self) -> bool {
        self.turn == other.turn && Arc::ptr_eq(&self.identity, &other.identity)
    }
    fn refresh(&self, cx: &mut App) {
        let _ = self.owner.update(cx, |workspace, cx| {
            if self.document {
                workspace.document_formula_ready(self.chat, self.turn, &self.identity, cx)
            } else {
                workspace.math_ready(self.chat, self.turn, &self.identity, cx)
            }
        });
    }
}

pub(crate) type Projection = (
    String,
    Vec<(Range<usize>, Range<usize>)>,
    MarkdownExtensions,
);
pub struct Equations {
    data: Arc<Data>,
    extensions: MarkdownExtensions,
}
struct Data {
    target: Target,
    prefix: String,
    tokens: Vec<Token>,
}
impl Equations {
    pub fn new(
        owner: WeakEntity<Workspace>,
        chat: usize,
        turn: usize,
        parts: impl Iterator<Item = impl AsRef<str>>,
    ) -> Option<Self> {
        let tokens = notation::scan(parts);
        if tokens.is_empty() {
            return None;
        }
        let target = Target {
            owner,
            chat,
            turn,
            identity: Arc::new(()),
            document: false,
        };
        let data = Arc::new(Data {
            target,
            prefix: format!("TE{}M", uuid::Uuid::new_v4().simple()),
            tokens,
        });
        let extensions = MarkdownExtensions::default()
            .plugin(Notation::<false>(data.clone()))
            .plugin(Notation::<true>(data.clone()));
        Some(Self { data, extensions })
    }
    pub fn originals(&self) -> impl Iterator<Item = &str> {
        self.data
            .tokens
            .iter()
            .filter(|t| t.formula.as_ref().is_some_and(|f| !f.display))
            .map(|t| t.original.as_str())
    }
    pub fn pending(&self, cx: &App) -> bool {
        cache::pending(&self.data.target, cx)
    }
    pub fn owns(&self, identity: &Arc<()>) -> bool {
        Arc::ptr_eq(&self.data.target.identity, identity)
    }
    /// Ready formula boxes in source order, in the same units as inline glyphs.
    pub(crate) fn inline_extents<'a>(
        &'a self,
        segment: usize,
        em: f32,
        cx: &'a App,
    ) -> impl Iterator<Item = (Range<usize>, f32, f32)> + 'a {
        self.data
            .tokens
            .iter()
            .filter(move |t| t.segment == segment)
            .filter_map(move |t| {
                let key = t.formula.as_ref().filter(|key| !key.display)?;
                let a = cache::ready(key, cx)?;
                let mut left = 0.;
                let mut widest = 0f32;
                for x in a.cuts.iter().map(|&(_, x)| x).chain([a.width]) {
                    let padding = (u8::from(left == 0.) + u8::from(x == a.width)) as f32;
                    widest = widest.max((x - left) * em + padding);
                    left = x;
                }
                Some((t.range.clone(), a.width * em + 2., widest))
            })
    }
    pub(crate) fn projected(
        &self,
        segment: usize,
        text: &str,
        range: Range<usize>,
        cx: &App,
    ) -> Projection {
        let mut cursor = range.start;
        let mut source = String::new();
        let mut spans = vec![];
        for (index, t) in self.data.tokens.iter().enumerate() {
            if t.segment != segment || t.range.start < cursor || t.range.end > range.end {
                continue;
            }
            source.push_str(&text[cursor..t.range.start]);
            let start = source.len();
            if t.formula.as_ref().is_some_and(|f| f.display) {
                write!(source, "\n\n$$\n{}{index}\n$$\n\n", self.data.prefix).unwrap()
            } else {
                let pieces = t.formula.as_ref().and_then(|key| {
                    let asset = cache::ready(key, cx)?;
                    let offset = t.original.find(&key.source)?;
                    Some((offset, asset))
                });
                let mut start = 0;
                let mut previous = 0.;
                if let Some((offset, asset)) = pieces {
                    for &(tail, x) in asset.cuts.iter() {
                        self.data
                            .inline(&mut source, index, start, offset + tail, previous, x);
                        source.push('\u{200b}');
                        previous = x;
                        start = offset + tail;
                    }
                }
                self.data
                    .inline(&mut source, index, start, t.original.len(), previous, 0.);
            }
            spans.push((start..source.len(), t.range.clone()));
            cursor = t.range.end;
        }
        source.push_str(&text[cursor..range.end]);
        (source, spans, self.extensions.clone())
    }
}
// Adjacent dollar fences would form one Markdown delimiter run. Alternate
// inline node delimiters and associate every slice with the same source token.
impl Data {
    fn inline(
        &self,
        out: &mut String,
        index: usize,
        start: usize,
        end: usize,
        left: f32,
        right: f32,
    ) {
        let mark = if out.ends_with('$') { '\x60' } else { '$' };
        write!(
            out,
            "{mark}{}{index}:{start}:{end}:{left}:{right}{mark}",
            self.prefix
        )
        .unwrap();
    }
}
#[derive(Clone, Copy)]
struct Piece {
    index: usize,
    left: f32,
    right: f32,
}
fn slice(a: &tex::Asset, part: Piece, em: Pixels, color: Hsla) -> Div {
    let last = part.right == 0.;
    if part.left == 0. && last {
        return glyph(a, em, color);
    }
    let end = if last { a.width } else { part.right };
    let left = if part.left == 0. { px(1.) } else { px(0.) };
    let right = if last { px(1.) } else { px(0.) };
    div()
        .w(em * (end - part.left) + left + right)
        .h(em * a.height + px(2.))
        .flex_none()
        .overflow_hidden()
        .child(
            svg()
                .data(&a.svg)
                .absolute()
                .left(left - em * part.left)
                .top(px(1.))
                .w(em * a.width)
                .h(em * a.height)
                .text_color(color),
        )
}
struct Notation<const BLOCK: bool>(Arc<Data>);
pub(crate) fn glyph(a: &tex::Asset, em: Pixels, color: Hsla) -> Div {
    div()
        .p(px(1.))
        .flex_none()
        .w(em * a.width + px(2.))
        .h(em * a.height + px(2.))
        .child(svg().data(&a.svg).size_full().text_color(color))
}
impl<const BLOCK: bool> MarkdownPlugin for Notation<BLOCK> {
    fn name(&self) -> &str {
        if BLOCK { "tex-display" } else { "tex-inline" }
    }
    fn is_block(&self) -> bool {
        BLOCK
    }
    fn parse(&self, node: &Node, _: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let value = match node {
            Node::Math(m) if BLOCK => &m.value,
            Node::InlineMath(m) if !BLOCK => &m.value,
            Node::InlineCode(m) if !BLOCK => &m.value,
            _ => return None,
        };
        let mut fields = value.trim().strip_prefix(&self.0.prefix)?.split(':');
        let index = fields.next()?.parse::<usize>().ok()?;
        let t = self.0.tokens.get(index)?;
        if !BLOCK {
            let start = fields.next()?.parse::<usize>().ok()?;
            let end = fields.next()?.parse::<usize>().ok()?;
            let text = t.original.clone();
            t.original.get(start..end)?;
            let piece = Piece {
                index,
                left: fields.next()?.parse().ok()?,
                right: fields.next()?.parse().ok()?,
            };
            return Some(
                MarkdownNode::new(self.name().to_owned(), piece)
                    .text(text.clone())
                    .markdown(text),
            );
        }
        Some(
            MarkdownNode::new(self.name().to_owned(), index)
                .text(t.original.clone())
                .markdown(t.original.clone()),
        )
    }
    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let i = *node.data::<usize>().unwrap();
        let t = &self.0.tokens[i];
        let key = t.formula.as_ref().unwrap();
        let Some(owner) = self.0.target.owner.upgrade() else {
            return div();
        };
        let p = owner.read(cx).p;
        let asset = match cache::request(key, &self.0.target, cx) {
            Some(Ok(a)) => glyph(&a, px(18. * 1.15), p.ink),
            Some(Err(e)) => div().text_color(p.error).child(key.source.clone()).child(e),
            None => div().text_color(p.muted).child(key.source.clone()),
        };
        div()
            .flex()
            .w_full()
            .min_w_0()
            .items_center()
            .pl(px(72.))
            .gap_2()
            .child(
                div()
                    .id(("display", i))
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_x_scrollbar()
                    .id(("equation-scroll", i))
                    .child(asset),
            )
            .child(reference::number(t.tag.as_deref().unwrap_or("")))
            .when(
                self.0
                    .target
                    .owner
                    .upgrade()
                    .is_some_and(|v| v.read(cx).awaiting_equation(&self.0.target.identity, i)),
                |d| {
                    let target = self.0.target.clone();
                    d.on_children_prepainted(move |boxes, w, cx| {
                        if let Some(&b) = boxes.first() {
                            let target = target.clone();
                            w.defer(cx, move |_, cx| {
                                let _ = target.owner.update(cx, |this, cx| {
                                    this.center_equation(&target.identity, i, b, cx)
                                });
                            });
                        }
                    })
                },
            )
    }
    fn render_inline(
        &self,
        node: &MarkdownNode,
        ctx: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let part = *node.data::<Piece>()?;
        let t = self.0.tokens.get(part.index)?;
        let em = ctx.font_size();
        if let Some(key) = &t.formula {
            let asset = cache::request(key, &self.0.target, cx)?.ok()?;
            return Some(
                InlineElement::new(slice(&asset, part, em, ctx.text_style().color))
                    .with_baseline(em * asset.baseline + px(1.)),
            );
        }
        self.0.reference(part.index, em, cx)
    }
}
pub(crate) fn document(
    key: &Formula,
    owner: WeakEntity<Workspace>,
    tab: usize,
    block: usize,
    identity: Arc<()>,
    cx: &mut App,
) -> Option<Result<Asset, SharedString>> {
    cache::request(
        key,
        &Target {
            owner,
            chat: tab,
            turn: block,
            identity,
            document: true,
        },
        cx,
    )
}
pub(crate) fn ready(key: &Formula, cx: &App) -> Option<Asset> {
    cache::ready(key, cx)
}
pub(crate) fn slices<'a>(a: &'a Asset, em: Pixels, color: Hsla) -> impl Iterator<Item = Div> + 'a {
    let mut left = 0.;
    a.cuts
        .iter()
        .map(|&(_, x)| x)
        .chain([0.])
        .map(move |right| {
            let d = slice(
                a,
                Piece {
                    index: 0,
                    left,
                    right,
                },
                em,
                color,
            );
            left = right;
            d
        })
}
