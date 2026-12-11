//! Indent scopes, not a tab-stop lattice. Equal-indent text without an opener
//! has no rail; jumps introduce only the actual parent column. Work is performed
//! against a frozen rope by the analysis worker, never during row rendering.
use imbl::Vector;
use ropey::Rope;
use strop_core::id::DisplayColumn;

struct Run {
    first: usize,
    end: usize,
    columns: Vector<DisplayColumn>,
}
#[derive(Default)]
pub struct IndentGuides {
    runs: Vec<Run>,
    prefixes: Vec<usize>,
}
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct GuideFrame {
    pub first_line: usize,
    pub rows: Vec<Vec<DisplayColumn>>,
}
impl GuideFrame {
    pub fn columns(&self, line: usize) -> &[DisplayColumn] {
        line.checked_sub(self.first_line)
            .and_then(|line| self.rows.get(line))
            .map_or(&[], Vec::as_slice)
    }
}
impl IndentGuides {
    pub fn build(rope: &Rope, tab: usize, cancelled: impl Fn() -> bool) -> Option<Self> {
        let mut runs: Vec<Run> = Vec::new();
        let mut prefixes = Vec::with_capacity(rope.len_lines());
        let mut scopes = Vector::new();
        let mut previous = None;
        let mut blank_start = None;
        let tab = tab.max(1);
        for (row, line) in rope.lines().enumerate() {
            if row % 128 == 0 && cancelled() {
                return None;
            }
            let mut indent = 0usize;
            let mut content = false;
            let mut prefix = 0_usize;
            for ch in line.chars() {
                if prefix.is_multiple_of(2048) && cancelled() {
                    return None;
                }
                match ch {
                    ' ' => indent = indent.saturating_add(1),
                    '\t' => {
                        indent = indent.saturating_add(
                            tab.saturating_sub(indent.checked_rem(tab).unwrap_or(0)),
                        );
                    }
                    '\n' | '\r' => break,
                    _ => {
                        content = true;
                        break;
                    }
                }
                prefix = prefix.saturating_add(ch.len_utf8());
            }
            prefixes.push(prefix);
            if !content {
                blank_start.get_or_insert(row);
                continue;
            }
            while scopes
                .back()
                .is_some_and(|column: &DisplayColumn| column.get() >= indent)
            {
                scopes.pop_back();
            }
            if let Some(parent) = previous.filter(|parent| *parent < indent) {
                let column = DisplayColumn::new(parent);
                if scopes.back() != Some(&column) {
                    scopes.push_back(column);
                }
            }
            previous = Some(indent);
            let first = blank_start.take().unwrap_or(row);
            if let Some(last) = runs.last_mut().filter(|last| last.columns == scopes) {
                last.end = row.saturating_add(1);
            } else {
                runs.push(Run {
                    first,
                    end: row.saturating_add(1),
                    columns: scopes.clone(),
                });
            }
        }
        if let Some(first) = blank_start {
            runs.push(Run {
                first,
                end: rope.len_lines(),
                columns: Vector::new(),
            });
        }
        (!cancelled()).then_some(Self { runs, prefixes })
    }
    /// A same-line edit strictly after the first content byte cannot change
    /// nesting. Most ordinary typing reuses the complete guide index.
    pub fn unaffected_by(&self, edit: &strop_core::InputEdit) -> bool {
        edit.start_point.0 == edit.old_end_point.0
            && edit.start_point.0 == edit.new_end_point.0
            && self
                .prefixes
                .get(edit.start_point.0)
                .is_some_and(|prefix| edit.start_point.1 > *prefix)
    }
    pub fn frame(&self, first: usize, end: usize, left: usize, right: usize) -> GuideFrame {
        let mut result = GuideFrame {
            first_line: first,
            rows: Vec::with_capacity(end.saturating_sub(first)),
        };
        let mut run = self.runs.partition_point(|run| run.end <= first);
        for line in first..end {
            while self.runs.get(run).is_some_and(|run| run.end <= line) {
                run = run.saturating_add(1);
            }
            result.rows.push(
                self.runs
                    .get(run)
                    .filter(|run| run.first <= line)
                    .map_or_else(Vec::new, |run| {
                        run.columns
                            .iter()
                            .copied()
                            .filter(|column| column.get() >= left && column.get() < right)
                            .collect()
                    }),
            );
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alignment_does_not_invent_intermediate_rails() {
        let rope = Rope::from_str("    flat\n    aligned\n            deeper\n\n    back\n");
        let index = IndentGuides::build(&rope, 4, || false).unwrap();
        let frame = index.frame(0, 5, 0, 40);
        assert_eq!(
            frame.rows,
            vec![vec![], vec![], vec![DisplayColumn::new(4)], vec![], vec![]]
        );
    }
    #[test]
    fn nested_tabs_and_dedents_use_display_columns() {
        let rope = Rope::from_str("root\n\tchild\n\t\tinner\n\tpeer\nend\n");
        let frame = IndentGuides::build(&rope, 4, || false)
            .unwrap()
            .frame(0, 5, 0, 8);
        assert_eq!(
            frame.rows,
            vec![
                vec![],
                vec![DisplayColumn::new(0)],
                vec![DisplayColumn::new(0), DisplayColumn::new(4)],
                vec![DisplayColumn::new(0)],
                vec![]
            ]
        );
    }
    #[test]
    fn blank_rows_follow_the_surrounding_scope_not_the_previous_indent() {
        let rope = Rope::from_str("root\n\n    child\n        nested\n\n    peer\n\nend\n");
        let frame = IndentGuides::build(&rope, 4, || false)
            .unwrap()
            .frame(0, 8, 0, 20);
        assert_eq!(frame.columns(1), &[DisplayColumn::new(0)]);
        assert_eq!(frame.columns(4), &[DisplayColumn::new(0)]);
        assert!(frame.columns(6).is_empty());
    }

    fn columns(rows: &[Vec<DisplayColumn>]) -> Vec<Vec<usize>> {
        rows.iter()
            .map(|row| row.iter().map(|column| column.get()).collect())
            .collect()
    }

    #[test]
    fn a_tab_advances_to_the_next_stop_from_any_column() {
        // " \t" and "  \t" both reach column 4: the rail of what follows is 4
        for lead in [" \t", "  \t", "   \t"] {
            let rope = Rope::from_str(&format!("x\n{lead}y\n{lead}\tz\n"));
            let frame = IndentGuides::build(&rope, 4, || false)
                .unwrap()
                .frame(0, 3, 0, 20);
            assert_eq!(
                columns(&frame.rows),
                [vec![], vec![0], vec![0, 4]],
                "{lead:?}"
            );
        }
        let rope = Rope::from_str("x\n  \ty\n");
        let frame = IndentGuides::build(&rope, 8, || false)
            .unwrap()
            .frame(0, 2, 0, 20);
        assert_eq!(columns(&frame.rows), [vec![], vec![0]]);
        let rope = Rope::from_str("x\n    y\n \tz\n");
        let frame = IndentGuides::build(&rope, 4, || false)
            .unwrap()
            .frame(0, 3, 0, 20);
        assert_eq!(columns(&frame.rows), [vec![], vec![0], vec![0]]);
    }

    #[test]
    fn lines_of_one_scope_are_one_run_to_the_last_of_them() {
        let rope = Rope::from_str("root\n    a\n    b\n    c\nend\n");
        let frame = IndentGuides::build(&rope, 4, || false)
            .unwrap()
            .frame(0, 5, 0, 20);
        assert_eq!(
            columns(&frame.rows),
            [vec![], vec![0], vec![0], vec![0], vec![]]
        );
    }

    #[test]
    fn the_frame_shows_only_the_columns_in_its_window() {
        let rope = Rope::from_str("a\n  b\n    c\n      d\n");
        let index = IndentGuides::build(&rope, 2, || false).unwrap();
        let frame = index.frame(0, 4, 2, 4);
        assert_eq!(columns(&frame.rows), [vec![], vec![], vec![2], vec![2]]);
        let frame = index.frame(2, 4, 0, 4);
        assert_eq!(frame.first_line, 2);
        assert_eq!(columns(&frame.rows), [vec![0, 2], vec![0, 2]]);
        assert_eq!(frame.columns(3).len(), 2);
        assert!(frame.columns(1).is_empty());
        assert!(frame.columns(9).is_empty());
    }

    #[test]
    fn a_build_asks_whether_to_stop_at_a_steady_rate() {
        use std::cell::Cell;
        let calls = |text: &str| {
            let count = Cell::new(0);
            let rope = Rope::from_str(text);
            let built = IndentGuides::build(&rope, 4, || {
                count.set(count.get() + 1);
                false
            });
            assert!(built.is_some());
            count.get()
        };
        // a check per 128 rows, one at the first byte of every line, one at the end
        assert_eq!(calls(&"x\n".repeat(300)), 3 + 300 + 1);
        assert_eq!(calls(&"\n".repeat(300)), 3 + 300 + 1);
        assert_eq!(calls(""), 1 + 1);
        // and one per 2048 bytes of indent within a line
        assert_eq!(calls(&format!("{}x\n", " ".repeat(5000))), 1 + 3 + 1);
        // stopping at any of them gives no index
        for stop_after in 0..8 {
            let count = Cell::new(0);
            let rope = Rope::from_str(&"x\n".repeat(300));
            assert!(IndentGuides::build(&rope, 4, || {
                count.set(count.get() + 1);
                count.get() > stop_after
            })
            .is_none());
        }
    }

    fn edit(
        start: (usize, usize),
        old_end: (usize, usize),
        new_end: (usize, usize),
    ) -> strop_core::InputEdit {
        strop_core::InputEdit {
            start_byte: 0,
            old_end_byte: 0,
            new_end_byte: 0,
            start_point: start,
            old_end_point: old_end,
            new_end_point: new_end,
        }
    }

    #[test]
    fn typing_after_a_lines_first_content_byte_keeps_the_index() {
        let rope = Rope::from_str("    let x = 1;\n    \n\tfoo\n");
        let index = IndentGuides::build(&rope, 4, || false).unwrap();
        // strictly after the 4 bytes of indent, on one line
        assert!(index.unaffected_by(&edit((0, 5), (0, 5), (0, 6))));
        assert!(index.unaffected_by(&edit((0, 9), (0, 12), (0, 10))));
        // at the first content byte or inside the indent, nesting may change
        assert!(!index.unaffected_by(&edit((0, 4), (0, 4), (0, 5))));
        assert!(!index.unaffected_by(&edit((0, 2), (0, 2), (0, 3))));
        // an edit that joins or splits lines
        assert!(!index.unaffected_by(&edit((0, 5), (0, 5), (1, 0))));
        assert!(!index.unaffected_by(&edit((0, 5), (1, 2), (0, 6))));
        assert!(!index.unaffected_by(&edit((0, 5), (0, 7), (1, 1))));
        // a line the index does not have
        assert!(!index.unaffected_by(&edit((9, 5), (9, 5), (9, 6))));
        // the tab line: indent 1 byte
        assert!(index.unaffected_by(&edit((2, 2), (2, 2), (2, 3))));
        assert!(!index.unaffected_by(&edit((2, 1), (2, 1), (2, 2))));
    }
}
