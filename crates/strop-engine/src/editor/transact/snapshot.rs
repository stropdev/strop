//! The position correspondence of a `Change::Snapshot` (`SnapshotMap`).
use ropey::Rope;
use strop_core::SnapshotMap;

/// Where `offset` of the old text lands in the new one.
pub(crate) fn position(map: &SnapshotMap, before: &Rope, after: &Rope, offset: usize) -> usize {
    match map {
        SnapshotMap::DroppedPrefix { dropped } => usize::try_from(
            u64::try_from(offset)
                .unwrap_or(u64::MAX)
                .saturating_sub(*dropped)
                .min(u64::try_from(after.len_bytes()).unwrap_or(u64::MAX)),
        )
        .unwrap_or(after.len_bytes()),
        SnapshotMap::SameLine => same_line(before, after, offset, None),
        SnapshotMap::Lines(rows) => same_line(before, after, offset, Some(rows)),
    }
}

fn same_line(before: &Rope, after: &Rope, offset: usize, rows: Option<&[(usize, usize)]>) -> usize {
    let content_tail = last_position(after);
    let offset = {
        let offset = offset.min(before.len_bytes());
        let line = before.byte_to_line(offset);
        let column = offset - before.line_to_byte(line);
        let line = rows
            .and_then(|rows| {
                rows.binary_search_by_key(&line, |(old, _)| *old)
                    .ok()
                    .map(|found| rows[found].1)
            })
            .unwrap_or(line);
        let line = line.min(after.len_lines().saturating_sub(1));
        let start = after.line_to_byte(line);
        let mut end = if line + 1 < after.len_lines() {
            after.line_to_byte(line + 1)
        } else {
            after.len_bytes()
        };
        while end > start && matches!(after.byte(end - 1), b'\n' | b'\r') {
            end -= 1;
        }
        start.saturating_add(column).min(end)
    };
    after.char_to_byte(after.byte_to_char(offset.min(content_tail)))
}

pub(crate) fn last_position(rope: &Rope) -> usize {
    let mut line = rope.len_lines().saturating_sub(1);
    if line > 0 && rope.line_to_byte(line) == rope.len_bytes() {
        line -= 1;
    }
    let start = rope.line_to_byte(line);
    let end = if line + 1 < rope.len_lines() {
        rope.line_to_byte(line + 1)
    } else {
        rope.len_bytes()
    };
    let mut end = end;
    while end > start && matches!(rope.byte(end - 1), b'\n' | b'\r') {
        end -= 1;
    }
    if end == start {
        return start;
    }
    let mut cursor = unicode_segmentation::GraphemeCursor::new(end, rope.len_bytes(), true);
    let (mut chunk, mut chunk_start, _, _) = rope.chunk_at_byte(end - 1);
    loop {
        match cursor.prev_boundary(chunk, chunk_start) {
            Ok(Some(byte)) => return byte.max(start),
            Ok(None) => return start,
            Err(unicode_segmentation::GraphemeIncomplete::PrevChunk) => {
                (chunk, chunk_start, _, _) = rope.chunk_at_byte(chunk_start - 1);
            }
            Err(unicode_segmentation::GraphemeIncomplete::PreContext(end)) => {
                let (context, offset, _, _) = rope.chunk_at_byte(end - 1);
                cursor.provide_context(&context[..end - offset], offset);
            }
            Err(other) => unreachable!("backward grapheme traversal: {other:?}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(map: &SnapshotMap, before: &str, after: &str, offset: usize) -> usize {
        position(map, &Rope::from_str(before), &Rope::from_str(after), offset)
    }

    #[test]
    fn dropped_prefix_shifts_back_and_clamps_to_the_new_text() {
        let map = SnapshotMap::DroppedPrefix { dropped: 4 };
        assert_eq!(at(&map, "abcdefgh\n", "efgh\n", 6), 2);
        assert_eq!(at(&map, "abcdefgh\n", "efgh\n", 2), 0);
        assert_eq!(at(&map, "abcdefgh\n", "efgh\n", 9), 5);
    }

    #[test]
    fn same_line_keeps_row_and_column_clamped_to_the_last_character() {
        assert_eq!(
            at(&SnapshotMap::SameLine, "abc\nlonger\n", "xy\nzz\n", 7),
            4
        );
        assert_eq!(
            at(&SnapshotMap::SameLine, "abc\nlonger\n", "xy\nzz\n", 2),
            2
        );
    }

    #[test]
    fn listed_rows_move_and_the_others_stay() {
        let map = SnapshotMap::Lines(vec![(0, 2)]);
        let (before, after) = ("a\nb\n", "b\nc\na\n");
        assert_eq!(at(&map, before, after, 1), 4);
        assert_eq!(at(&map, before, after, 2), 2);
    }
}
