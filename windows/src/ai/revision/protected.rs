//! The editing surface stores UTF-8 byte ranges. Persisted link offsets count
//! UTF-16 units in the underlying Markdown and exclude the inline objects.
use super::*;
use std::ops::Range;

pub(super) const OBJECT: &str = "\u{fffc}";

pub(super) struct Layout {
    markers: Vec<usize>,
    objects: Vec<Range<usize>>,
}
impl Layout {
    pub fn new(row: &Block) -> Self {
        let mut markers = vec![];
        let mut previous = 0;
        for (n, link) in row.links.iter().enumerate() {
            let byte = marks::utf8(&row.text, link.offset)
                .unwrap_or(row.text.len())
                .max(previous);
            previous = byte;
            markers.push(byte + n * OBJECT.len());
        }
        let mut objects = Vec::new();
        let mut j = 0;
        for r in selection::keep_ranges(&row.text) {
            while j < markers.len() && markers[j] <= r.start + j * OBJECT.len() {
                objects.push(markers[j]..markers[j] + OBJECT.len());
                j += 1
            }
            let start = r.start + j * OBJECT.len();
            // A reference attached inside a formula, code or an image must
            // travel with that same object through replacement and splitting.
            while j < markers.len() && markers[j] < r.end + j * OBJECT.len() {
                j += 1
            }
            objects.push(start..r.end + j * OBJECT.len());
        }
        for &m in &markers[j..] {
            objects.push(m..m + OBJECT.len())
        }
        Self { markers, objects }
    }
    pub fn expand(&self, mut sel: Range<usize>) -> Range<usize> {
        let first = self.objects.partition_point(|o| o.end <= sel.start);
        if let Some(r) = self.objects.get(first)
            && r.start < sel.start
        {
            if sel.is_empty() {
                return r.end..r.end;
            }
            sel.start = r.start
        }
        if let Some(r) = self
            .objects
            .get(self.objects.partition_point(|o| o.end <= sel.end))
            && r.start < sel.end
        {
            sel.end = r.end
        }
        sel
    }
    pub fn neighbor(&self, at: usize, back: bool) -> Option<usize> {
        let p = at.checked_sub(usize::from(back))?;
        let r = self
            .objects
            .get(self.objects.partition_point(|o| o.end <= p))?;
        r.contains(&p).then_some(if back { r.start } else { r.end })
    }
    pub fn source(&self, at: usize) -> usize {
        at - self.markers.partition_point(|m| m + OBJECT.len() <= at) * OBJECT.len()
    }
    pub fn touches(&self, sel: &Range<usize>) -> bool {
        self.objects
            .get(self.objects.partition_point(|r| r.end <= sel.start))
            .is_some_and(|r| r.start < sel.end)
    }
    // Normal typing only moves spans after the changed text. A replacement
    // which touches a protected span is rebuilt from the paragraph instead.
    pub fn shift(&mut self, edit: Range<usize>, new_end: usize) {
        let shift = |at: usize| new_end + (at - edit.end);
        let first = self.objects.partition_point(|r| r.start < edit.end);
        for r in &mut self.objects[first..] {
            *r = shift(r.start)..shift(r.end)
        }
        let first = self.markers.partition_point(|m| *m < edit.end);
        for m in &mut self.markers[first..] {
            *m = shift(*m)
        }
    }
    // An event may be delivered after the field already contains another
    // change. Only use its range when it reproduces this pair of values.
    pub fn edit(
        &self,
        row: &Block,
        raw: &str,
        hint: Option<(Range<usize>, usize)>,
    ) -> (Range<usize>, usize) {
        let was = self.display(row);
        if let Some((r, end)) = hint
            && r.start <= r.end
            && raw.get(r.start..end).is_some()
            && was.get(..r.start) == raw.get(..r.start)
            && was.get(r.end..) == raw.get(end..)
        {
            return (r, end);
        }
        let (at, removed, inserted) = text::delta(&was, raw);
        (at..at + removed, at + inserted)
    }
    pub fn display(&self, row: &Block) -> String {
        let mut out = row.text.clone();
        for &at in &self.markers {
            out.insert_str(at, OBJECT)
        }
        out
    }
    pub fn replace(
        &self,
        draft: &mut Draft,
        i: usize,
        sel: Range<usize>,
        value: &str,
    ) -> (usize, usize) {
        let sel = self.expand(sel);
        let start = self.source(sel.start);
        let row = &mut draft.rows[i];
        let old = std::mem::take(&mut row.text);
        let mut links = std::mem::take(&mut row.links)
            .into_iter()
            .enumerate()
            .peekable();
        let mut text = old[..start].to_owned();
        while links
            .peek()
            .is_some_and(|(idx, _)| self.markers[*idx] < sel.start)
        {
            row.links.push(links.next().unwrap().1)
        }
        let value = value.replace("\r\n", "\n").replace('\r', "\n");
        let mut rows = vec![];
        let mut parts = value.split('\n');
        text.push_str(parts.next().unwrap());
        row.text = text;
        for part in parts {
            let mut r = Block::blank(&row.segment_id);
            r.text = part.into();
            rows.push(r)
        }
        if let Some(last) = rows.last_mut() {
            last.document_suffix = row.document_suffix.take()
        }
        let n = rows.len();
        let dest = rows.last_mut().unwrap_or(row);
        let caret = dest.text.len();
        let mut units = dest.text.encode_utf16().count();
        let mut copy = |r: Range<usize>| {
            let a = self.source(r.start);
            let b = self.source(r.end);
            while links
                .peek()
                .is_some_and(|(idx, _)| self.markers[*idx] < r.end)
            {
                let (idx, mut link) = links.next().unwrap();
                let at = self.markers[idx] - idx * OBJECT.len();
                link.offset = units + old[a..at].encode_utf16().count();
                dest.links.push(link)
            }
            dest.text.push_str(&old[a..b]);
            units += old[a..b].encode_utf16().count()
        };
        for r in self
            .objects
            .iter()
            .filter(|r| r.start >= sel.start && r.start < sel.end)
        {
            copy(r.clone());
        }
        copy(sel.end..old.len() + self.markers.len() * OBJECT.len());
        draft.rows.splice(i + 1..i + 1, rows);
        (i + n, caret)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(s: &str) -> Draft {
        Draft {
            turn_id: "t".into(),
            version: "v".into(),
            rows: parse("s", s),
            extra: Default::default(),
        }
    }
    #[::core::prelude::v1::test]
    fn partial_formula_selects_whole_and_preserves_child_and_literal_marker() {
        let mut draft = sample("甲见 \\eqref{1:x} 和 \\ref{y}乙\u{fffc}");
        let r = &mut draft.rows[0];
        r.links = vec![
            Link::new("left".into(), 1, "1".into()),
            Link::new("in".into(), 6, "2".into()),
            Link::new("after".into(), 20, "3".into()),
        ];
        let layout = Layout::new(r);
        let display = layout.display(r);
        let a = display.find('见').unwrap();
        let b = display.find('y').unwrap();
        let next = layout.replace(&mut draft, 0, a..b, "替\n🙂");
        assert_eq!(next, (1, 4));
        assert_eq!(draft.rows[0].text, "甲替");
        assert_eq!(draft.rows[0].links.len(), 1);
        assert_eq!(draft.rows[1].text, "🙂\\eqref{1:x}\\ref{y}乙\u{fffc}");
        assert_eq!(draft.rows[1].links[0].offset, 5);
        assert_eq!(draft.rows[1].links.len(), 2);
    }
    #[::core::prelude::v1::test]
    fn delayed_edits_shift_markers_only_on_valid_boundaries() {
        let mut d = sample("甲\\eqref{x}乙");
        let row = &mut d.rows[0];
        row.links.push(Link::new("l".into(), 1, "1".into()));
        let mut map = Layout::new(row);
        let mut raw = map.display(row);
        raw.replace_range(..3, "甲🙂");
        let (r, new_end) = map.edit(row, &raw, Some((1..1, 2)));
        assert_eq!((r.clone(), new_end), (3..3, 7));
        map.shift(r, new_end);
        row.text.insert(3, '🙂');
        row.links[0].offset = 3;
        assert_eq!(map.display(row), raw);
        assert_eq!(map.neighbor(7, false), Some(10));
        assert_eq!(map.neighbor(10, false), Some(19));
        let (r, end) = map.edit(row, "甲A乙", Some((0..199, 1)));
        assert!(map.touches(&r));
        assert_eq!((r.clone(), end), (3..19, 4));
        map.replace(&mut d, 0, r, "A");
        assert_eq!(d.rows[0].text, "甲A\\eqref{x}乙");
        assert_eq!(d.rows[0].links[0].offset, 2);
    }
    #[::core::prelude::v1::test]
    fn cursor_moves_over_atoms_and_split_keeps_content() {
        let mut d = sample("A\\eqref{a}B{{text:test}}C");
        let layout = Layout::new(&d.rows[0]);
        assert_eq!(layout.neighbor(10, true), Some(1));
        assert_eq!(layout.neighbor(1, false), Some(10));
        assert_eq!(layout.expand(4..4), 10..10);
        assert_eq!(layout.expand(3..13), 1..24);
        layout.replace(&mut d, 0, 3..13, "\n");
        assert_eq!(d.rows[0].text, "A");
        assert_eq!(d.rows[1].text, "\\eqref{a}{{text:test}}C");
    }
}
