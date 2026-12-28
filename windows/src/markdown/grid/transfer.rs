use super::*;

pub(super) fn bounds(doc: &Document, at: usize) -> Option<(Range<usize>, Range<usize>)> {
    let Block::Table { lines, .. } = doc.block(doc.line_at(at))? else {
        return None;
    };
    let raw = doc.lines[lines.start].start..doc.lines[lines.end - 1].end;
    let mut cut = raw.clone();
    let prev = lines.start.checked_sub(1);
    // Take one adjacent paragraph separator, never leave two behind.
    if let Some(next) = doc.lines.get(lines.end)
        && (prev.is_none() || !next.is_empty() || lines.end + 1 < doc.lines.len())
    {
        cut.end = next.start;
        if next.is_empty() && prev.is_none_or(|i| doc.lines[i].is_empty()) {
            cut.end = doc.lines.get(lines.end + 1).map_or(next.end, |r| r.start)
        }
    } else if let Some(i) = prev {
        cut.start = if i > 0 && doc.lines[i].is_empty() {
            doc.lines[i - 1].end
        } else {
            doc.lines[i].end
        }
    }
    Some((raw, cut))
}

fn insertion(doc: &Document, r: Range<usize>, table: &str) -> Option<Edit> {
    let parsed = Document::parse(table);
    let [Block::Table { lines, cells }] = parsed.blocks.as_slice() else {
        return None;
    };
    if lines.start != 0 || lines.end != parsed.lines.len() {
        return None;
    }
    let start = doc.line_at(r.start);
    let end = doc.line_at(r.end);
    let before = if r.start != doc.lines[start].start {
        "\n\n"
    } else if start > 0 && !doc.lines[start - 1].is_empty() {
        "\n"
    } else {
        ""
    };
    let after = if r.end != doc.lines[end].end {
        "\n\n"
    } else if doc.lines.get(end + 1).is_some_and(|l| !l.is_empty()) {
        "\n"
    } else {
        ""
    };
    Some(Edit {
        at: r.start + before.len() + cells.first()?.first()?.start,
        range: r,
        text: format!("{before}{table}{after}"),
        cell: true,
    })
}

pub(in crate::markdown) fn paste(
    doc: &Document,
    text: &str,
    mut r: Range<usize>,
    table: &str,
) -> Option<Edit> {
    let first = doc.line_at(r.start);
    if doc.line_at(r.end) != first || !matches!(doc.block(first), Some(Block::Line(_))) {
        return None;
    }
    let line = doc.lines[first].clone();
    let raw = &text[line.clone()];
    if block::LIST.is_match(raw) || block::HEADER.is_match(raw) || raw.trim_start().starts_with('>')
    {
        return None;
    }
    if raw.trim().is_empty() {
        r = line
    }
    if super::super::view::inline_intersects(
        raw,
        r.start - doc.lines[first].start..r.end - doc.lines[first].start,
    ) {
        return None;
    }
    insertion(
        doc,
        r,
        &table
            .trim_end_matches(['\r', '\n'])
            .replace("\r\n", "\n")
            .replace('\r', "\n"),
    )
}

pub(super) fn relocate(doc: &Document, text: &str, at: usize, mut target: usize) -> Option<Edit> {
    let (raw, cut) = bounds(doc, at)?;
    if target == text.len() && text.ends_with('\n') {
        target -= 1
    }
    if target >= cut.start && target <= cut.end || target > text.len() {
        return None;
    }
    let mut op = insertion(doc, target..target, &text[raw])?;
    if target > cut.end {
        op.at -= cut.len();
        op.range.start = cut.start;
        op.text.insert_str(0, &text[cut.end..target]);
    } else {
        op.range.end = cut.end;
        op.text.push_str(&text[target..cut.start])
    }
    Some(op)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn preserves_separators_and_final_newline() {
        let text = "前\n\n| a |\n| - |\n| 1 |\n\n后\n";
        let doc = Document::parse(text);
        let at = text.find('a').unwrap();
        let (raw, cut) = bounds(&doc, at).unwrap();
        let mut out = text.to_owned();
        out.replace_range(cut, "");
        assert_eq!(out, "前\n\n后\n");
        for (target, expected) in [
            (0, "| a |\n| - |\n| 1 |\n\n前\n\n后\n"),
            (text.len(), "前\n\n后\n\n| a |\n| - |\n| 1 |\n"),
        ] {
            let op = relocate(&doc, text, at, target).unwrap();
            let mut out = text.to_owned();
            out.replace_range(op.range, &op.text);
            assert_eq!(out, expected);
            assert!(out[op.at..].starts_with('a'))
        }
        assert!(relocate(&doc, text, at, at).is_none());
        let dest = "ab";
        let value = paste(&Document::parse(dest), dest, 1..1, &text[raw]).unwrap();
        assert_eq!(value.text, "\n\n| a |\n| - |\n| 1 |\n\n");
    }
}
