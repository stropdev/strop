//! Complete Git conflict blocks in working text. Lines are zero-based;
//! the side ranges exclude the marker lines, even for empty sides.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Operation {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

/// The operation Git is still performing, even after the last resolution
/// was staged. The labels follow Git's sides, not the user's checkout.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InProgress {
    pub operation: Operation,
    /// Destination: during rebase, the base being rebased onto.
    pub ours: String,
    /// Source: during rebase, the topic being replayed.
    pub theirs: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Conflict {
    pub start: usize,
    pub ours: Range<usize>,
    pub base: Option<Range<usize>>,
    pub theirs: Range<usize>,
    pub end: usize,
    pub ours_label: String,
    pub theirs_label: String,
}

/// The block at a zero-based row, including both marker lines. `scan`
/// returns disjoint blocks in order, so the first possible end is unique.
pub fn at_line(blocks: &[Conflict], line: usize) -> Option<(usize, &Conflict)> {
    let index = blocks.partition_point(|block| block.end < line);
    let block = blocks.get(index)?;
    (block.start <= line).then_some((index, block))
}

/// Never let a label add a row or change how the other side reads.
pub fn side_label(name: &str) -> &str {
    if name.is_empty()
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        "(unknown)"
    } else {
        name
    }
}

struct Open<'a> {
    start: usize,
    label: &'a str,
    base: Option<usize>,
    separator: Option<usize>,
}

/// Two-way or diff3. Only whole marker words at column zero count. A
/// misplaced marker abandons the block; a new opener starts afresh so a
/// half-edited block cannot hide the next conflict.
pub fn scan(text: &str) -> Vec<Conflict> {
    let mut conflicts = Vec::new();
    let mut open: Option<Open<'_>> = None;
    for (line, text) in text.lines().enumerate() {
        if !matches!(text.as_bytes().first(), Some(b'<' | b'|' | b'=' | b'>')) {
            continue;
        }
        let (word, label) = text.split_once(' ').unwrap_or((text, ""));
        match word {
            "<<<<<<<" => {
                open = Some(Open {
                    start: line,
                    label,
                    base: None,
                    separator: None,
                })
            }
            "|||||||" => {
                open = open.filter(|block| block.base.is_none() && block.separator.is_none());
                if let Some(block) = &mut open {
                    block.base = Some(line);
                }
            }
            "=======" => {
                open = open.filter(|block| block.separator.is_none());
                if let Some(block) = &mut open {
                    block.separator = Some(line);
                }
            }
            ">>>>>>>" => {
                let Some(block) = open.take() else { continue };
                let Some(separator) = block.separator else {
                    continue;
                };
                conflicts.push(Conflict {
                    start: block.start,
                    ours: block.start.saturating_add(1)..block.base.unwrap_or(separator),
                    base: block.base.map(|base| base.saturating_add(1)..separator),
                    theirs: separator.saturating_add(1)..line,
                    end: line,
                    ours_label: block.label.to_owned(),
                    theirs_label: label.to_owned(),
                });
            }
            _ => {}
        }
    }
    conflicts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_way_and_diff3_in_order_with_labels_and_empty_sides() {
        let text = "before\r\n<<<<<<< HEAD\r\na\r\n=======\r\nb\r\nc\r\n>>>>>>> topic one\r\n\
                    <<<<<<<\n||||||| base\nold\n=======\n>>>>>>>";
        assert_eq!(
            scan(text),
            [
                Conflict {
                    start: 1,
                    ours: 2..3,
                    base: None,
                    theirs: 4..6,
                    end: 6,
                    ours_label: "HEAD".into(),
                    theirs_label: "topic one".into()
                },
                Conflict {
                    start: 7,
                    ours: 8..8,
                    base: Some(9..10),
                    theirs: 11..11,
                    end: 11,
                    ours_label: String::new(),
                    theirs_label: String::new()
                },
            ]
        );
    }

    #[test]
    fn block_lookup_covers_both_markers_but_neither_neighbour() {
        let blocks = scan("before\n<<<<<<<\n=======\n>>>>>>>\ngap\n<<<<<<<\n=======\n>>>>>>>\n");
        let index = |line| at_line(&blocks, line).map(|(n, _)| n);
        assert_eq!(
            (0..9).map(index).collect::<Vec<_>>(),
            [
                None,
                Some(0),
                Some(0),
                Some(0),
                None,
                Some(1),
                Some(1),
                Some(1),
                None,
            ]
        );
    }

    #[test]
    fn side_names_preserve_git_text_but_never_break_the_row() {
        assert_eq!(side_label("123abcd (fix ü)"), "123abcd (fix ü)");
        for label in [
            "", "a\nb", "\x1b[2J", "\u{2028}", "\u{202e}", "\u{2066}", "\u{2069}",
        ] {
            assert_eq!(side_label(label), "(unknown)");
        }
    }

    #[test]
    fn no_partial_or_out_of_order_blocks() {
        for text in [
            "Heading\n=======",
            "<<<<<<< HEAD\n=======",
            "<<<<<<<\n>>>>>>>",
            "<<<<<<<\n=======\n|||||||\n>>>>>>>",
            "<<<<<<<\n=======\n=======\n>>>>>>>",
            "<<<<<<<\n|||||||\n|||||||\n=======\n>>>>>>>",
            " <<<<<<<\n=======\n>>>>>>>",
            "<<<<<<<<\n=======\n>>>>>>>",
            "<<<<<<<\tHEAD\n=======\n>>>>>>>",
            "<<<<<<<\n=======x\n>>>>>>>",
            "<<<<<<<\n=======\n>>>>>>x",
            "<<<<<<<\n=======\n>>>>>>>> topic",
        ] {
            assert!(scan(text).is_empty(), "{text:?}");
        }
    }

    #[test]
    fn a_broken_block_does_not_swallow_a_later_one() {
        let blocks =
            scan("<<<<<<<\n=======\n<<<<<<< ours\na\n|||||||\n=======\nb\n>>>>>>> theirs\n");
        assert_eq!(
            blocks,
            [Conflict {
                start: 2,
                ours: 3..4,
                base: Some(5..5),
                theirs: 6..7,
                end: 7,
                ours_label: "ours".into(),
                theirs_label: "theirs".into()
            }]
        );
    }
}
