//! Resolve overlapping captures into disjoint byte intervals. Injected languages
//! own their foreground while outer Markdown emphasis remains compositional.
use super::{Class, Span};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Emphasis {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}
impl Emphasis {
    pub(crate) fn from_capture(name: &str) -> Self {
        Self {
            bold: name.starts_with("markup.heading") || name == "markup.bold",
            italic: name.starts_with("comment") || name == "markup.italic",
            underline: name.starts_with("markup.link.url"),
            strikethrough: name == "markup.strikethrough",
        }
    }
    fn merge(&mut self, other: Self) {
        self.bold |= other.bold;
        self.italic |= other.italic;
        self.underline |= other.underline;
        self.strikethrough |= other.strikethrough;
    }
}
#[derive(Clone, Copy)]
pub(crate) struct CaptureStyle {
    pub class: Class,
    pub emphasis: Emphasis,
}
pub(crate) struct LayeredSpan {
    pub span: Span,
    pub injected: bool,
    /// Source order in the query, not the order QueryCursor yielded matches.
    pub pattern: u32,
}

pub(crate) fn flatten(captures: Vec<LayeredSpan>, first: usize, last: usize) -> Vec<Span> {
    let mut events = Vec::with_capacity(captures.len().saturating_mul(2));
    for (index, capture) in captures.iter().enumerate() {
        let start = capture.span.start.max(first);
        let end = capture.span.end.min(last);
        if start < end {
            events.push((start, true, index));
            events.push((end, false, index));
        }
    }
    events.sort_unstable();
    let mut active = Vec::new();
    let mut result: Vec<Span> = Vec::new();
    let mut at = 0_usize;
    while let Some(&(start, _, _)) = events.get(at) {
        while let Some(&(_, entering, index)) = events.get(at).filter(|event| event.0 == start) {
            if entering {
                active.push(index);
            } else {
                active.retain(|&value| value != index);
            }
            at = at.saturating_add(1);
        }
        let Some(&(end, _, _)) = events.get(at) else {
            break;
        };
        let Some((_, winner)) = active
            .iter()
            .filter_map(|&index| {
                let capture = captures.get(index)?;
                let length = capture.span.end.saturating_sub(capture.span.start);
                Some((
                    (
                        capture.injected,
                        usize::MAX.saturating_sub(length),
                        capture.pattern,
                        index,
                    ),
                    index,
                ))
            })
            .max_by_key(|(key, _)| *key)
        else {
            continue;
        };
        let mut emphasis = Emphasis::default();
        for &index in &active {
            if let Some(capture) = captures.get(index) {
                emphasis.merge(capture.span.emphasis);
            }
        }
        let Some(class) = captures.get(winner).map(|capture| capture.span.class) else {
            continue;
        };
        if let Some(previous) = result
            .last_mut()
            .filter(|span| span.end == start && span.class == class && span.emphasis == emphasis)
        {
            previous.end = end;
        } else {
            result.push(Span {
                start,
                end,
                class,
                emphasis,
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_emphasis_survives_an_injected_foreground() {
        let captures = vec![
            LayeredSpan {
                span: Span {
                    start: 0,
                    end: 10,
                    class: Class::Variable,
                    emphasis: Emphasis {
                        bold: true,
                        ..Emphasis::default()
                    },
                },
                injected: false,
                pattern: 0,
            },
            LayeredSpan {
                span: Span {
                    start: 2,
                    end: 8,
                    class: Class::Variable,
                    emphasis: Emphasis {
                        italic: true,
                        ..Emphasis::default()
                    },
                },
                injected: false,
                pattern: 0,
            },
            LayeredSpan {
                span: Span {
                    start: 3,
                    end: 5,
                    class: Class::Keyword,
                    emphasis: Emphasis::default(),
                },
                injected: true,
                pattern: 0,
            },
        ];
        let result = flatten(captures, 0, 10);
        let keyword = result.iter().find(|span| span.start == 3).unwrap();
        assert_eq!(keyword.class, Class::Keyword);
        assert!(keyword.emphasis.bold && keyword.emphasis.italic);
        assert_eq!(result.last().unwrap().end, 10);
        assert!(result
            .windows(2)
            .all(|spans| spans[0].end <= spans[1].start));
    }

    fn layered(
        start: usize,
        end: usize,
        class: Class,
        emphasis: Emphasis,
        injected: bool,
    ) -> LayeredSpan {
        LayeredSpan {
            span: Span {
                start,
                end,
                class,
                emphasis,
            },
            injected,
            pattern: 0,
        }
    }

    fn emphasis(flags: &str) -> Emphasis {
        Emphasis {
            bold: flags.contains('b'),
            italic: flags.contains('i'),
            underline: flags.contains('u'),
            strikethrough: flags.contains('s'),
        }
    }

    fn plain(spans: &[Span]) -> Vec<(usize, usize, Class, Emphasis)> {
        spans
            .iter()
            .map(|s| (s.start, s.end, s.class, s.emphasis))
            .collect()
    }

    #[test]
    fn captures_name_their_emphasis() {
        for (name, want) in [
            ("markup.heading", "b"),
            ("markup.heading.1", "b"),
            ("markup.bold", "b"),
            ("comment", "i"),
            ("comment.documentation", "i"),
            ("markup.italic", "i"),
            ("markup.link.url", "u"),
            ("markup.strikethrough", "s"),
            ("markup.bold.extra", ""),
            ("markup.italic.extra", ""),
            ("markup.strikethrough.extra", ""),
            ("keyword", ""),
            ("markup.link", ""),
            ("", ""),
        ] {
            assert_eq!(Emphasis::from_capture(name), emphasis(want), "{name:?}");
        }
    }

    #[test]
    fn overlapping_emphasis_of_every_kind_is_merged() {
        for flag in ["b", "i", "u", "s"] {
            let captures = vec![
                layered(0, 10, Class::Variable, emphasis(flag), false),
                layered(2, 6, Class::Variable, emphasis(""), false),
            ];
            let spans = flatten(captures, 0, 10);
            assert_eq!(plain(&spans), [(0, 10, Class::Variable, emphasis(flag))]);
        }
        // all four at once from four layers
        let captures = vec![
            layered(0, 8, Class::Variable, emphasis("b"), false),
            layered(0, 8, Class::Variable, emphasis("i"), false),
            layered(0, 8, Class::Variable, emphasis("u"), false),
            layered(0, 8, Class::Variable, emphasis("s"), false),
        ];
        assert_eq!(
            plain(&flatten(captures, 0, 8)),
            [(0, 8, Class::Variable, emphasis("bius"))]
        );
    }

    #[test]
    fn query_priority_is_independent_of_match_order() {
        let none = Emphasis::default();
        let generic = || LayeredSpan {
            pattern: 2,
            ..layered(0, 4, Class::Variable, none, false)
        };
        let named = || LayeredSpan {
            pattern: 7,
            ..layered(0, 4, Class::Function, none, false)
        };
        for captures in [vec![generic(), named()], vec![named(), generic()]] {
            assert_eq!(
                plain(&flatten(captures, 0, 4)),
                [(0, 4, Class::Function, none)]
            );
        }
        let short = layered(1, 3, Class::Keyword, none, false);
        let injected = layered(0, 4, Class::String, none, true);
        assert_eq!(flatten(vec![short, named()], 0, 4)[1].class, Class::Keyword);
        assert_eq!(
            plain(&flatten(vec![injected, named()], 0, 4)),
            [(0, 4, Class::String, none)]
        );
    }

    #[test]
    fn the_shorter_capture_wins_and_a_later_one_breaks_a_tie() {
        let none = Emphasis::default();
        let captures = vec![
            layered(0, 10, Class::Variable, none, false),
            layered(2, 5, Class::Keyword, none, false),
        ];
        assert_eq!(
            plain(&flatten(captures, 0, 10)),
            [
                (0, 2, Class::Variable, none),
                (2, 5, Class::Keyword, none),
                (5, 10, Class::Variable, none),
            ]
        );
        // the shorter wins even when it sits later in the text
        let captures = vec![
            layered(0, 10, Class::Variable, none, false),
            layered(8, 10, Class::Keyword, none, false),
        ];
        assert_eq!(
            plain(&flatten(captures, 0, 10)),
            [(0, 8, Class::Variable, none), (8, 10, Class::Keyword, none)]
        );
        // same length: the later capture wins
        let captures = vec![
            layered(0, 6, Class::Variable, none, false),
            layered(0, 6, Class::Keyword, none, false),
        ];
        assert_eq!(
            plain(&flatten(captures, 0, 6)),
            [(0, 6, Class::Keyword, none)]
        );
        // an injected capture beats a shorter outer one
        let captures = vec![
            layered(0, 10, Class::Variable, none, true),
            layered(2, 5, Class::Keyword, none, false),
        ];
        assert_eq!(
            plain(&flatten(captures, 0, 10)),
            [(0, 10, Class::Variable, none)]
        );
    }

    #[test]
    fn adjacent_runs_join_only_when_class_and_emphasis_agree() {
        let none = Emphasis::default();
        let join = |a: (Class, Emphasis), b: (Class, Emphasis), gap: usize| {
            plain(&flatten(
                vec![
                    layered(0, 3, a.0, a.1, false),
                    layered(3 + gap, 6 + gap, b.0, b.1, false),
                ],
                0,
                6 + gap,
            ))
        };
        assert_eq!(
            join((Class::Keyword, none), (Class::Keyword, none), 0),
            [(0, 6, Class::Keyword, none)]
        );
        assert_eq!(
            join((Class::Keyword, none), (Class::Variable, none), 0).len(),
            2
        );
        assert_eq!(
            join((Class::Keyword, none), (Class::Keyword, emphasis("b")), 0).len(),
            2
        );
        // a gap is never joined across
        assert_eq!(
            join((Class::Keyword, none), (Class::Keyword, none), 2).len(),
            2
        );
    }
}
