//! Heading numbers span the visible answer segments in one turn, while the
//! extent of a collapsed heading ends at the next peer or its segment boundary.
use super::*;
use ::markdown::mdast::Node;
use form::Segment;
use std::ops::Range;

#[derive(Clone, Debug)]
pub(super) struct Heading {
    pub key: String,
    pub number: String,
    pub title: Range<usize>,
    pub start: usize,
    pub body: usize,
    pub end: usize,
    depth: usize,
}
pub(super) fn scan(root: &Node, source: &str) -> Vec<Heading> {
    let mut result: Vec<Heading> = vec![];
    let mut parents: Vec<usize> = vec![];
    for node in root.children().into_iter().flatten() {
        let Node::Heading(h) = node else { continue };
        let Some(p) = h.position.as_ref() else {
            continue;
        };
        let start = p.start.offset;
        let level = usize::from(h.depth);
        while let Some(&i) = parents.last()
            && result[i].depth >= level
        {
            result[i].end = start;
            parents.pop();
        }
        let end = p.end.offset;
        let title = h
            .children
            .first()
            .and_then(Node::position)
            .zip(h.children.last().and_then(Node::position))
            .map_or(end..end, |(a, b)| a.start.offset..b.end.offset);
        let body = end
            + source[end..]
                .bytes()
                .take_while(|b| matches!(b, b'\r' | b'\n'))
                .count();
        parents.push(result.len());
        result.push(Heading {
            key: String::new(),
            number: String::new(),
            title,
            start,
            body,
            end: source.len(),
            depth: level,
        })
    }
    result
}
pub(super) fn number(segments: &mut [Segment], turn: &str) {
    number_from(segments, turn, [0usize; 6])
}
pub(super) fn continue_numbering(prev: &[Segment], next: &mut Segment) {
    let mut counts = [0usize; 6];
    for h in prev.iter().flat_map(|s| &s.headings) {
        counts[h.depth - 1] += 1;
        counts[h.depth..].fill(0);
    }
    number_from(std::slice::from_mut(next), "", counts);
}
fn number_from(segments: &mut [Segment], turn: &str, mut counts: [usize; 6]) {
    for segment in segments {
        let mut last = 0;
        let mut offset = 0;
        for h in &mut segment.headings {
            offset += segment.text[last..h.start].encode_utf16().count();
            last = h.start;
            h.key = if segment.id.is_empty() {
                format!("{turn}-answer:{offset}")
            } else {
                format!("{}:{offset}", segment.id)
            };
            counts[h.depth - 1] += 1;
            counts[h.depth..].fill(0);
            h.number = counts[..h.depth]
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(".");
        }
    }
}
impl Workspace {
    pub(super) fn toggle_section(&mut self, i: usize, n: usize, key: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.ai.chats.get(&i) else {
            return;
        };
        let Some(row) = chat.rows.get(n) else { return };
        if !row.live.has(key)
            && !row
                .form
                .segments
                .iter()
                .any(|s| s.headings.iter().any(|h| h.key == key))
        {
            return;
        }
        let turns = self.ai.book.as_mut().unwrap().edit_turns(i);
        let state = &mut turns[n]["CollapsedSections"];
        if state.is_null() {
            *state = json!({})
        }
        if !state.is_object() {
            self.message = "此会话的折叠记录无法识别，已保留原记录。".into();
            cx.notify();
            return;
        }
        state[key] = json!(state[key] != true);
        let view = &chat.viewport;
        let item = folding::visible(&view.items, n);
        view.list.set_follow_mode(FollowMode::Normal);
        view.list.remeasure_items(item..item + 1);
        self.save_chat_later(cx)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn offsets_levels_and_segment_boundaries() {
        let turn = json!({"Id":"turn","Segments":[
            {"Id":"request","Text":"# prompt"},
            {"Kind":"status","Text":"# status"},
            {"Id":"a","Text":"引😀\r\n\r\n## 同名\n\n正文\n\n#### 内部\n\n## 同名\n\n~~~\n# 代码\n~~~\n"},
            {"Id":"b","Text":"标题\n====\n\n***\n\n### 跳级"},
            {"Id":"c","Text":"# 结尾"}]});
        let schema = form::Schema::read(&turn, &[]);
        let headings = schema
            .segments
            .iter()
            .flat_map(|s| s.headings.iter())
            .collect::<Vec<_>>();
        assert_eq!(
            headings
                .iter()
                .map(|h| h.number.as_str())
                .collect::<Vec<_>>(),
            ["0.1", "0.1.0.1", "0.2", "1", "1.0.1", "2"]
        );
        assert_eq!(headings[0].key, "a:7");
        assert_eq!(headings[0].end, headings[2].start);
        assert_eq!(headings[1].end, headings[2].start);
        assert_eq!(headings[2].end, schema.segments[0].text.len());
        assert_eq!(&schema.segments[1].text[headings[3].title.clone()], "标题");
        assert_eq!(headings[5].key, "c:0");
        let legacy = json!({"Id":"t","Answer":"# 标题\n\n段落"});
        assert_eq!(
            form::Schema::read(&legacy, &[]).segments[0].headings[0].key,
            "t-answer:0"
        );
    }
}
