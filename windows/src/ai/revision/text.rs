//! Store one row per Markdown block. UTF-16 is the persisted convention;
//! every operation on editor selections works in UTF-8 byte offsets.
use super::*;
use ::markdown::{ParseOptions, mdast::Node};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;
type Extra = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Link {
    pub id: String,
    pub offset: usize,
    pub label: String,
    #[serde(flatten)]
    extra: Extra,
}
impl Link {
    pub fn new(id: String, offset: usize, label: String) -> Self {
        Self {
            id,
            offset,
            label,
            extra: Extra::new(),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Block {
    pub id: String,
    pub segment_id: String,
    pub text: String,
    pub level: u8,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub links: Vec<Link>,
    #[serde(default = "spacing")]
    pub before: String,
    pub document_prefix: Option<String>,
    pub document_suffix: Option<String>,
    original_markup: Option<String>,
    original_text: Option<String>,
    #[serde(default)]
    original_level: u8,
    #[serde(flatten)]
    extra: Extra,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(super) struct Draft {
    pub turn_id: String,
    pub version: String,
    pub rows: Vec<Block>,
    #[serde(flatten)]
    pub extra: Extra,
}
fn spacing() -> String {
    "\n\n".into()
}
fn end(s: &str) -> usize {
    s.encode_utf16().count()
}
impl Block {
    pub(super) fn blank(seg: &str) -> Self {
        Self {
            id: uid(),
            segment_id: seg.into(),
            text: String::new(),
            level: 0,
            locked: false,
            links: vec![],
            before: spacing(),
            document_prefix: None,
            document_suffix: None,
            original_markup: None,
            original_text: None,
            original_level: 0,
            extra: Extra::new(),
        }
    }
    pub fn markup(&self) -> String {
        if let Some(s) = &self.original_markup
            && self.original_level == self.level
            && self.original_text.as_ref() == Some(&self.text)
        {
            return s.clone();
        }
        if self.level == 0 {
            return self.text.clone();
        }
        format!("{} {}", "#".repeat(self.level as usize), self.text)
    }
    pub fn prefix(&self) -> usize {
        if self.level == 0 {
            return 0;
        }
        self.markup().find(&self.text).unwrap_or_default()
    }
    pub fn replace(&mut self, new: String) {
        let (start, removed, added) = delta(&self.text, &new);
        let at = end(&self.text[..start]);
        let deleted = end(&self.text[start..start + removed]);
        let inserted = end(&new[start..start + added]);
        // A citation inside a deleted range stays at its seam.
        for l in &mut self.links {
            if l.offset > at {
                l.offset = at + inserted + l.offset.saturating_sub(at + deleted)
            }
        }
        self.text = new;
    }
}
pub(super) fn delta(old: &str, new: &str) -> (usize, usize, usize) {
    let start = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let tail = old[start..]
        .chars()
        .rev()
        .zip(new[start..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    (start, old.len() - start - tail, new.len() - start - tail)
}
pub(super) fn parse(seg: &str, source: &str) -> Vec<Block> {
    let mut opts = ParseOptions::gfm();
    opts.constructs.math_flow = true;
    opts.constructs.math_text = true;
    let tokens = math::notation::scan(std::iter::once(source));
    let mut rows = vec![];
    let mut prev = 0;
    let mut chars = 0;
    if let Ok(root) = ::markdown::to_mdast(source, &opts) {
        let mut nodes = vec![];
        for n in root.children().into_iter().flatten() {
            if let Node::List(l) = n {
                nodes.extend(l.children.iter())
            } else {
                nodes.push(n)
            }
        }
        for n in nodes {
            let Some(p) = n.position() else { continue };
            let mut start = p.start.offset;
            let stop = p.end.offset;
            if start < prev || stop <= start || stop > source.len() {
                continue;
            }
            let line = source[..start].rfind('\n').map_or(0, |n| n + 1).max(prev);
            if source[line..start].trim().is_empty() {
                start = line
            }
            let raw = &source[start..stop];
            let mut row = Block::blank(seg);
            chars += end(&source[prev..start]);
            row.id = format!("{seg}/{chars}");
            chars += end(raw);
            row.before = source[prev..start].into();
            row.locked = matches!(
                n,
                Node::Table(_) | Node::Code(_) | Node::Definition(_) | Node::Math(_)
            ) || tokens.iter().any(|m| {
                m.formula.as_ref().is_some_and(|f| f.display)
                    && m.range.start >= start
                    && m.range.end <= stop
            });
            row.text = if let Node::Heading(h) = n {
                row.level = h.depth;
                row.original_level = h.depth;
                let mut title = raw.lines().next().unwrap_or("").trim();
                if title.starts_with('#') {
                    title = title.trim_start_matches('#').trim_start();
                    let trimmed = title.trim_end_matches('#');
                    if trimmed.ends_with([' ', '\t']) {
                        title = trimmed.trim_end()
                    }
                }
                title.into()
            } else {
                raw.into()
            };
            if row.markup() != raw {
                row.original_markup = Some(raw.into());
                row.original_text = Some(row.text.clone())
            }
            rows.push(row);
            prev = stop
        }
    }
    if rows.is_empty() {
        let mut row = Block::blank(seg);
        row.text = source.into();
        row.id = format!("{seg}/0");
        rows.push(row);
    } else {
        if !rows[0].before.is_empty() {
            rows[0].document_prefix = Some(rows[0].before.clone())
        }
        if prev < source.len() {
            rows.last_mut().unwrap().document_suffix = Some(source[prev..].into())
        }
    }
    rows
}
pub(super) fn assemble(rows: &[Block], segment: &str) -> (String, Vec<(usize, Range<usize>)>) {
    let mut output = String::new();
    let mut positions = vec![];
    let mut prior: Option<&Block> = None;
    for (index, r) in rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.segment_id == segment)
    {
        if let Some(p) = prior {
            let fuse = p.level == 0
                && r.level == 0
                && (r.original_level > 0 || p.original_level > 0)
                && r.before.matches('\n').count() < 2;
            if fuse || r.before.is_empty() {
                output.push_str(if r.before.contains('\r') {
                    "\r\n\r\n"
                } else {
                    "\n\n"
                })
            } else {
                output.push_str(&r.before)
            }
        } else if let Some(s) = &r.document_prefix {
            output.push_str(s)
        }
        let start = output.len();
        output.push_str(&r.markup());
        positions.push((index, start..output.len()));
        prior = Some(r)
    }
    if let Some(s) = prior.and_then(|r| r.document_suffix.as_ref()) {
        output.push_str(s)
    }
    (output, positions)
}
impl Draft {
    pub fn split(
        &mut self,
        i: usize,
        range: Range<usize>,
        links_on_left: usize,
    ) -> Option<(usize, usize)> {
        let r = self.rows.get_mut(i)?;
        if r.locked {
            return None;
        }
        let right = r.text.get(range.end..)?.to_owned();
        let mut next = Block::blank(&r.segment_id);
        r.text.get(..range.start)?;
        let to = end(r.text.get(..range.end)?);
        next.links = r.links.split_off(links_on_left.min(r.links.len()));
        for l in &mut next.links {
            l.offset = l.offset.saturating_sub(to)
        }
        next.text = right;
        next.document_suffix = r.document_suffix.take();
        r.text.truncate(range.start);
        self.rows.insert(i + 1, next);
        Some((i + 1, 0))
    }
    pub fn remove(&mut self, i: usize, back: bool) -> Option<(usize, usize)> {
        let row = self.rows.get(i)?;
        if row.locked {
            return None;
        }
        let has_left = i > 0 && self.rows[i - 1].segment_id == row.segment_id;
        let has_right = self
            .rows
            .get(i + 1)
            .is_some_and(|r| r.segment_id == row.segment_id);
        if !(has_left || has_right) {
            let row = &mut self.rows[i];
            row.replace(String::new());
            row.level = 0;
            return Some((i, 0));
        }
        if !has_left && !row.links.is_empty() {
            let row = &mut self.rows[i];
            row.replace(String::new());
            row.level = 0;
            return Some((i, 0));
        }
        let old = self.rows.remove(i);
        if has_left {
            let p = &mut self.rows[i - 1];
            let len = end(&p.text);
            p.links.extend(old.links.into_iter().map(|mut link| {
                link.offset = len;
                link
            }));
            if !has_right {
                p.document_suffix = old.document_suffix
            }
        } else {
            self.rows[i].document_prefix = old.document_prefix
        }
        if has_left && (back || !has_right) {
            Some((i - 1, self.rows[i - 1].text.len()))
        } else {
            Some((i, 0))
        }
    }
    pub fn join(&mut self, i: usize, back: bool) -> Option<(usize, usize, Option<usize>)> {
        let a = if back { i.checked_sub(1)? } else { i };
        let b = a + 1;
        if self.rows.get(i)?.locked || self.rows.get(b)?.segment_id != self.rows[a].segment_id {
            return None;
        }
        let keep_first_links = !back
            && (i == 0 || self.rows[i - 1].segment_id != self.rows[i].segment_id)
            && !self.rows[i].links.is_empty()
            && !self.rows[b].locked;
        if self.rows[i].text.trim().is_empty() && !keep_first_links {
            return self.remove(i, back).map(|(j, at)| (j, at, None));
        }
        if self.rows[a].locked || self.rows[b].locked {
            return None;
        }
        let mut right = self.rows.remove(b);
        let left = &mut self.rows[a];
        let at = left.text.len();
        let before = left.links.len();
        let delta = end(&left.text);
        for link in &mut right.links {
            link.offset += delta
        }
        if back {
            left.links.extend(right.links);
            left.text.push_str(&right.text);
            left.document_suffix = right.document_suffix;
        } else {
            // A forward merge keeps the following block's identity, level
            // and metadata. The document prefix stays at the left boundary.
            right.text.insert_str(0, &left.text);
            left.links.append(&mut right.links);
            right.links = std::mem::take(&mut left.links);
            right.document_prefix = left.document_prefix.take();
            right.before = std::mem::take(&mut left.before);
            *left = right;
        }
        Some((a, at, Some(before)))
    }
}
