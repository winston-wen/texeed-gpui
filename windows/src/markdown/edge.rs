//! Cursor outside a file-edge block. Moving there changes neither the buffer
//! nor undo. The first actual insertion supplies missing paragraph breaks.
use super::*;

#[derive(Clone, Copy)]
pub(super) struct Edge {
    pub at: usize,
    pub before: bool,
}
impl Edge {
    pub fn insert(self, value: &str) -> (String, usize) {
        let value = value.replace("\r\n", "\n").replace('\r', "\n");
        let nl = if self.before {
            value.len() - value.trim_end_matches('\n').len()
        } else {
            value.len() - value.trim_start_matches('\n').len()
        };
        let missing = "\n".repeat(2usize.saturating_sub(nl));
        if self.before {
            (format!("{value}{missing}"), self.at + value.len())
        } else {
            let at = self.at + missing.len() + value.len();
            (format!("{missing}{value}"), at)
        }
    }
}
impl Page {
    pub(super) fn leave_code(
        &mut self,
        k: &str,
        editor: &Entity<EditorState>,
        w: &mut Window,
        cx: &mut App,
    ) -> bool {
        let e = editor.read(cx);
        if !matches!(k, "up" | "down" | "left" | "right" | "escape")
            || k != "escape" && !e.selected_range().is_empty()
        {
            return false;
        }
        let at = e.cursor();
        let n = self.doc.line_at(at);
        let Some(Block::Code(lines)) = self.doc.block(n) else {
            return false;
        };
        let first = self.doc.lines[lines.start].start;
        let last = self.doc.lines[lines.end - 1].end;
        let before = matches!(k, "up" | "left");
        if let Some(edge) = self.geometry.outside.get().filter(|edge| edge.at == at) {
            if edge.before != before && k != "escape" {
                self.geometry.outside.set(None);
                self.select(editor, at, at, w, cx);
            }
            return true;
        }
        if !match k {
            "escape" => true,
            "up" => n == lines.start,
            "left" => at == first,
            "down" => n == lines.end - 1,
            _ => at == last,
        } {
            return false;
        }
        let next = if before {
            lines.start.checked_sub(1).map(|j| self.doc.lines[j].end)
        } else {
            self.doc.lines.get(lines.end).map(|line| line.start)
        };
        let dest = next.unwrap_or(if before { first } else { last });
        self.select(editor, dest, dest, w, cx);
        if next.is_none() {
            self.geometry.outside.set(Some(Edge { at: dest, before }));
        }
        self.reveal(dest);
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn first_insert_only_adds_missing_breaks() {
        let before = Edge {
            at: 0,
            before: true,
        };
        let after = Edge {
            at: 12,
            before: false,
        };
        assert_eq!(before.insert("甲\r\n"), ("甲\n\n".into(), 3 + 1));
        assert_eq!(before.insert("甲\n\n"), ("甲\n\n".into(), 5));
        assert_eq!(after.insert("乙"), ("\n\n乙".into(), 17));
        assert_eq!(after.insert("\n乙"), ("\n\n乙".into(), 17));
        assert_eq!(after.insert(""), ("\n\n".into(), 14));
    }
}
