//! A typed opener must not borrow a closing row from a later code block.
//! Keep its line and the next pre-existing opener through edits and undo.
//! A manual closer before that boundary belongs to the draft.
use super::*;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug)]
pub(super) struct Draft {
    pub row: usize,
    limit: Option<usize>,
}

pub(super) fn header(raw: &str) -> Option<(&str, &str)> {
    let mut s = raw;
    loop {
        s = s.trim_start_matches([' ', '\t', '>']);
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
        let list = if rest.len() == s.len() {
            s.strip_prefix(['+', '-', '*'])
        } else {
            rest.strip_prefix(['.', ')'])
        };
        if let Some(next) = list.filter(|v| v.starts_with([' ', '\t'])) {
            s = next;
        } else {
            break;
        }
    }
    let marker = s.chars().next().filter(|c| matches!(c, '\x60' | '~'))?;
    let len = s.len() - s.trim_start_matches(marker).len();
    (len >= 3).then(|| (&raw[..raw.len() - s.len()], &s[..len]))
}

pub(super) fn opening(raw: &str) -> Option<(&str, &str)> {
    let (prefix, marker) = header(raw)?;
    (marker.starts_with('~') || !raw[prefix.len() + marker.len()..].contains('\x60'))
        .then_some((prefix, marker))
}

pub(super) fn closing(raw: &str, prefix: &str, marker: &str) -> bool {
    let Some((left, candidate)) = header(raw) else {
        return false;
    };
    candidate.starts_with(marker)
        && left.trim_matches([' ', '\t', '>']).is_empty()
        && left.matches('>').count() == prefix.matches('>').count()
        && raw[left.len() + candidate.len()..].trim().is_empty()
}

pub(super) fn suffix(raw: &str, split: bool) -> Option<(String, usize)> {
    let (prefix, mark) = opening(raw)?;
    let indent: String = prefix
        .chars()
        .map(|ch| match ch {
            '>' | '\t' => ch,
            _ => ' ',
        })
        .collect();
    let inner = if prefix.trim().is_empty() {
        ""
    } else {
        &indent
    };
    let mut s = format!("\n{inner}\n{indent}{mark}");
    if split {
        s.push('\n');
        s.push_str(inner)
    }
    Some((s, 1 + inner.len()))
}

impl Geometry {
    pub fn remember_marker(&self, before: &str, start: usize, text: &str) {
        if !text.starts_with(['~', '\x60']) || text.contains(['\n', '\r']) {
            return;
        }
        if let Some((left, mark)) = header(&format!("{before}{text}"))
            && (left.len()..left.len() + 3).contains(&before.len())
        {
            self.typed.set(Some((start, mark.as_bytes()[0])));
        }
    }
}

pub(super) fn update(page: &Page, lines: &[Range<usize>], text: &str) -> Vec<Draft> {
    let old = &page.doc;
    let typed = page.geometry.typed.take();
    if old.drafts.is_empty() && typed.is_none() {
        return vec![];
    }
    let raw = |i: usize| &text[lines[i].clone()];
    let was = |i: usize| &page.text[old.lines[i].clone()];
    let mut drafts = vec![];
    if !old.drafts.is_empty() {
        let count = old.lines.len().min(lines.len());
        let first = (0..count).take_while(|&i| raw(i) == was(i)).count();
        let tail = (0..count - first)
            .take_while(|n| raw(lines.len() - 1 - n) == was(old.lines.len() - 1 - n))
            .count();
        let map = |i: usize| {
            if i >= old.lines.len() - tail {
                Some(lines.len() - (old.lines.len() - i))
            } else if i <= first && i < lines.len() - tail {
                Some(i)
            } else {
                None
            }
        };
        for draft in &old.drafts {
            if let Some(row) = map(draft.row)
                && header(raw(row)).is_some()
            {
                let limit = draft
                    .limit
                    .and_then(map)
                    .filter(|&l| l > row && header(raw(l)).is_some());
                drafts.push(Draft { row, limit });
            }
        }
    }
    if let Some((at, ch)) = typed
        && let Ok(row) = lines.binary_search_by_key(&at, |r| r.start)
        && header(raw(row)).is_some_and(|(_, m)| m.as_bytes()[0] == ch)
        && !matches!(old.block(row), Some(Block::Code(_) | Block::Table { .. }))
        && !drafts.iter().any(|d| d.row == row)
    {
        let limit = old.blocks.iter().find_map(|b| match b {
            Block::Code(r)
                if r.start > row
                    && r.start < lines.len()
                    && header(was(r.start)).is_some_and(|(_, m)| m.as_bytes()[0] == ch) =>
            {
                Some(r.start)
            }
            _ => None,
        });
        drafts.push(Draft { row, limit });
        drafts.sort_unstable_by_key(|d| d.row)
    }
    drafts
}

pub(super) fn mask<'a>(text: &'a str, lines: &[Range<usize>], drafts: &[Draft]) -> Cow<'a, str> {
    let mut masked = Cow::Borrowed(text);
    let mut through = 0;
    for d in drafts {
        if d.row < through {
            continue;
        }
        let range = lines[d.row].clone();
        let Some((prefix, mark)) = header(&text[range.clone()]) else {
            continue;
        };
        if let Some(end) = (d.row + 1..d.limit.unwrap_or(lines.len()))
            .find(|&n| closing(&text[lines[n].clone()], prefix, mark))
        {
            through = end + 1;
        } else {
            // Preserve offsets even if an unfinished header precedes CJK prose.
            masked
                .to_mut()
                .replace_range(range.clone(), &" ".repeat(range.len()));
        }
    }
    masked
}

// Before a manual closer is typed, the first blank is an editable closing
// row. The next blank belongs to the following paragraph. Preserve the same
// header/body baselines as the completed frame, without drawing the frame.
pub(super) fn reserved(
    lines: &[Range<usize>],
    raw: &str,
    masked: &str,
    drafts: &[Draft],
) -> Vec<Range<usize>> {
    let mut ranges: Vec<Range<usize>> = vec![];
    for d in drafts {
        if ranges.last().is_some_and(|r| r.end > d.row)
            || !masked[lines[d.row].clone()].trim().is_empty()
        {
            continue;
        }
        let mut end = d.row + 1;
        while end < d.limit.unwrap_or(lines.len()) {
            let line = &raw[lines[end].clone()];
            if header(line).is_some() && !line.trim().chars().all(|ch| matches!(ch, '~' | '\x60')) {
                break;
            }
            end += 1;
            if line.trim().is_empty() || line.trim().chars().all(|ch| matches!(ch, '~' | '\x60')) {
                break;
            }
        }
        ranges.push(d.row..end)
    }
    ranges
}
impl Document {
    pub(super) fn pending(&self, n: usize) -> Option<&Range<usize>> {
        self.pending
            .get(self.pending.partition_point(|r| r.end <= n))
            .filter(|r| r.contains(&n))
    }
}
