//! Query-driven language injections. Every parser reads the same frozen rope
//! using absolute included ranges; filenames and shebangs are detection data,
//! never filesystem operations. Unknown languages retain the outer treatment.
use super::{
    compiled::Compiled,
    languages::{self, LanguageId},
    spans::LayeredSpan,
    HighlightError, Highlighter, RopeText,
};
use ropey::Rope;
use streaming_iterator::StreamingIterator;
use strop_core::id::BufferRevision;
use tree_sitter::{Node, Query, QueryCursor, QueryMatch, Range, Tree};

mod documentation;

/// Nesting bound for injected layers. Past it the deeper layers keep
/// their host's treatment — what an unknown language gets — and the rest
/// of the window keeps its colour (0111 decision 2).
const MAX_DEPTH: usize = 8;

pub(crate) struct InjectedHighlighter {
    language: LanguageId,
    ranges: Vec<Range>,
    highlighter: Highlighter,
}
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LanguageSource {
    Shebang,
    Filename,
    Explicit,
}
impl InjectedHighlighter {
    pub(crate) fn apply_edits(
        &mut self,
        edits: &[strop_core::InputEdit],
        revision: BufferRevision,
    ) {
        self.highlighter.apply_edits(edits, revision);
    }
}
#[derive(Clone, Copy)]
enum IncludedChildren {
    None,
    Unnamed,
    All,
}
struct Injection {
    language: LanguageId,
    ranges: Vec<Range>,
    combined: bool,
    source: LanguageSource,
}

impl Highlighter {
    pub(crate) fn injection_spans(
        &mut self,
        rope: &Rope,
        revision: BufferRevision,
        window: (usize, usize),
        segments: &[(usize, usize)],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Vec<LayeredSpan>, HighlightError> {
        let compiled = std::sync::Arc::clone(&self.compiled);
        if self.injection_depth >= MAX_DEPTH
            || (compiled.windowed.is_none() && compiled.combined.is_none())
        {
            self.children.clear();
            return Ok(Vec::new());
        }
        let tree = self.tree.as_ref().ok_or(HighlightError::Parse)?;
        let injections = collect(
            rope,
            tree,
            &compiled,
            &self.parser.included_ranges(),
            segments,
            cancelled,
        )?;
        let mut previous = std::mem::take(&mut self.children);
        // Exact matches first, for every injection, so one shifted block
        // cannot steal another block's tree; then, in document order, a
        // same-language child whose block moved or changed size.
        let mut assigned: Vec<Option<InjectedHighlighter>> = injections
            .iter()
            .map(|injection| {
                previous
                    .iter()
                    .position(|child| {
                        child.language == injection.language && child.ranges == injection.ranges
                    })
                    .map(|index| previous.remove(index))
            })
            .collect();
        for (injection, slot) in injections.iter().zip(assigned.iter_mut()) {
            if slot.is_none() {
                *slot = previous
                    .iter()
                    .position(|child| child.language == injection.language)
                    .map(|index| previous.remove(index));
            }
        }
        let mut output = Vec::new();
        for (injection, slot) in injections.into_iter().zip(assigned) {
            if cancelled() {
                return Err(HighlightError::Cancelled);
            }
            let mut child = match slot {
                Some(child) => child,
                None => InjectedHighlighter {
                    language: injection.language,
                    ranges: Vec::new(),
                    highlighter: Highlighter::for_language(injection.language, &self.queries)
                        .ok_or(HighlightError::Parse)?,
                },
            };
            if child.ranges != injection.ranges {
                child.highlighter.rebind(&injection.ranges)?;
                child.ranges = injection.ranges;
            }
            child.highlighter.injection_depth = self.injection_depth.saturating_add(1);
            let spans = child
                .highlighter
                .spans_in(rope, revision, window, segments, cancelled)?;
            for span in spans {
                let first_range = child
                    .ranges
                    .partition_point(|range| range.end_byte <= span.start);
                for range in child
                    .ranges
                    .get(first_range..)
                    .unwrap_or_default()
                    .iter()
                    .take_while(|range| range.start_byte < span.end)
                {
                    let start = span.start.max(range.start_byte);
                    let end = span.end.min(range.end_byte);
                    if start < end {
                        output.push(LayeredSpan {
                            span: super::Span {
                                start,
                                end,
                                ..*span
                            },
                            injected: true,
                            // The child already resolved its own pattern ties.
                            pattern: 0,
                        });
                    }
                }
            }
            self.children.push(child);
        }
        Ok(output)
    }

    /// New included ranges for an injected layer (0111 decision 5).
    ///
    /// The journal edits a kept tree's included ranges along with its
    /// nodes, so when a block only moved or grew with the edit — typing
    /// inside it, or anywhere before it — the edited tree already has
    /// exactly the new ranges and the reparse is an ordinary incremental
    /// one. Any other change (a fence closed or opened, a layer rebound
    /// to a different block) parses from nothing: tree-sitter's own diff
    /// of differing included ranges disagreed with a fresh parse under
    /// the seeded property in `tests/properties.rs`.
    fn rebind(&mut self, ranges: &[Range]) -> Result<(), HighlightError> {
        self.parser
            .set_included_ranges(ranges)
            .map_err(|_rejected| HighlightError::Parse)?;
        if self
            .tree
            .as_ref()
            .is_some_and(|tree| tree.included_ranges() != ranges)
        {
            self.tree = None;
            self.children.clear();
        }
        self.source_hash = None;
        self.span_window = None;
        Ok(())
    }

    /// The first direct injected layer of `language` (test inspection).
    #[cfg(test)]
    pub(crate) fn injected_tree(&self, language: LanguageId) -> Option<&Tree> {
        self.children
            .iter()
            .find(|child| child.language == language)
            .and_then(|child| child.highlighter.tree.as_ref())
    }

    /// Whether any layer's tree holds an error or missing node (test
    /// inspection): tree-sitter's error recovery may legitimately settle
    /// differently after an incremental reparse than from scratch, so
    /// differential tests compare well-formed parses only.
    #[cfg(any(test, feature = "test-support"))]
    pub fn has_parse_error(&self) -> bool {
        self.tree
            .as_ref()
            .is_some_and(|tree| tree.root_node().has_error())
            || self
                .children
                .iter()
                .any(|child| child.highlighter.has_parse_error())
    }
}

/// The injections a window needs: windowed patterns matched inside the
/// segments, combined patterns over the whole tree.
fn collect(
    rope: &Rope,
    tree: &Tree,
    compiled: &Compiled,
    parent_ranges: &[Range],
    segments: &[(usize, usize)],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Injection>, HighlightError> {
    let mut collector = Collector::default();
    let mut cursor = QueryCursor::new();
    let mut progress = |_: &tree_sitter::QueryCursorState| cancelled();
    let mut scan = |query: &Query,
                    range: std::ops::Range<usize>,
                    collector: &mut Collector|
     -> Result<(), HighlightError> {
        cursor.set_byte_range(range);
        let mut matches = cursor.matches_with_options(
            query,
            tree.root_node(),
            RopeText { rope },
            tree_sitter::QueryCursorOptions::new().progress_callback(&mut progress),
        );
        while let Some(matched) = matches.next() {
            if cancelled() {
                return Err(HighlightError::Cancelled);
            }
            collector.absorb(query, matched, rope, parent_ranges, cancelled)?;
        }
        Ok(())
    };
    if let Some(query) = &compiled.windowed {
        for &(start, end) in segments {
            scan(query, start..end, &mut collector)?;
        }
    }
    if let Some(query) = &compiled.combined {
        scan(query, 0..usize::MAX, &mut collector)?;
    }
    if cancelled() {
        return Err(HighlightError::Cancelled);
    }
    Ok(collector.finish())
}

#[derive(Default)]
struct Collector {
    found: Vec<Injection>,
    unknown: Vec<(Vec<Range>, LanguageSource)>,
    documentation_groups: Vec<documentation::Group>,
}

impl Collector {
    fn absorb(
        &mut self,
        query: &Query,
        matched: &QueryMatch<'_, '_>,
        rope: &Rope,
        parent_ranges: &[Range],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(), HighlightError> {
        let names = query.capture_names();
        let mut language = None;
        let mut filename = None;
        let mut shebang = None;
        let mut contents = Vec::new();
        let mut children = IncludedChildren::None;
        let mut combined = false;
        let mut documentation = None;
        for property in query.property_settings(matched.pattern_index) {
            match property.key.as_ref() {
                "injection.language" => language = property.value.as_deref().map(str::to_owned),
                "injection.include-children" => children = IncludedChildren::All,
                "injection.include-unnamed-children"
                    if !matches!(children, IncludedChildren::All) =>
                {
                    children = IncludedChildren::Unnamed
                }
                "injection.combined" => combined = true,
                "injection.documentation" => {
                    documentation = documentation::Policy::from_property(property.value.as_deref());
                }
                _ => {}
            }
        }
        for capture in matched.captures {
            match names
                .get(usize::try_from(capture.index).unwrap_or(usize::MAX))
                .copied()
                .unwrap_or_default()
            {
                "injection.language" => language = Some(capture_text(rope, capture.node)),
                "injection.filename" => filename = Some(capture_text(rope, capture.node)),
                "injection.shebang" => shebang = Some(capture_text(rope, capture.node)),
                "injection.content" => contents.push(capture.node),
                _ => {}
            }
        }
        let (detected, source) = if let Some(language) = language {
            (
                languages::for_name(&language).map(|spec| spec.id),
                LanguageSource::Explicit,
            )
        } else if let Some(filename) = filename {
            (
                languages::detect_id(std::path::Path::new(&filename), None),
                LanguageSource::Filename,
            )
        } else if let Some(shebang) = shebang {
            (
                languages::for_shebang(&shebang).map(|spec| spec.id),
                LanguageSource::Shebang,
            )
        } else {
            return Ok(());
        };
        let mut ranges = Vec::new();
        for node in contents {
            if let Some(policy) = documentation {
                ranges.extend(policy.ranges(
                    rope,
                    node,
                    matched.pattern_index,
                    &mut self.documentation_groups,
                    cancelled,
                )?);
            } else {
                included_ranges(node, children, &mut ranges);
            }
        }
        canonicalize(&mut ranges);
        ranges = intersect(&ranges, parent_ranges);
        if ranges.is_empty() {
            return Ok(());
        }
        let Some(language) = detected else {
            self.unknown.push((ranges, source));
            return Ok(());
        };
        let injection = Injection {
            language,
            ranges,
            combined,
            source,
        };
        if let Some(index) = self
            .found
            .iter()
            .position(|existing| existing.ranges == injection.ranges)
        {
            if let Some(existing) = self.found.get_mut(index) {
                if existing.source <= source {
                    *existing = injection;
                }
            }
        } else {
            self.found.push(injection);
        }
        Ok(())
    }

    fn finish(mut self) -> Vec<Injection> {
        let unknown = &self.unknown;
        // An explicit unknown fence language must not resurrect a shebang fallback.
        self.found.retain(|injection| {
            !unknown
                .iter()
                .any(|(ranges, source)| injection.source < *source && injection.ranges == *ranges)
        });
        let mut result: Vec<Injection> = Vec::new();
        for injection in self.found {
            if let Some(existing) = result.iter_mut().find(|existing| {
                existing.combined && injection.combined && existing.language == injection.language
            }) {
                existing.ranges.extend(injection.ranges);
                canonicalize(&mut existing.ranges);
            } else {
                result.push(injection);
            }
        }
        result
    }
}

fn capture_text(rope: &Rope, node: Node<'_>) -> String {
    rope.byte_slice(node.start_byte()..node.end_byte())
        .chars()
        .take(256)
        .collect()
}
fn included_ranges(node: Node<'_>, policy: IncludedChildren, ranges: &mut Vec<Range>) {
    if matches!(policy, IncludedChildren::All) {
        ranges.push(node.range());
        return;
    }
    let mut start_byte = node.start_byte();
    let mut start_point = node.start_position();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(policy, IncludedChildren::Unnamed) && !child.is_named() {
            continue;
        }
        if start_byte < child.start_byte() {
            ranges.push(Range {
                start_byte,
                start_point,
                end_byte: child.start_byte(),
                end_point: child.start_position(),
            });
        }
        start_byte = child.end_byte();
        start_point = child.end_position();
    }
    if start_byte < node.end_byte() {
        ranges.push(Range {
            start_byte,
            start_point,
            end_byte: node.end_byte(),
            end_point: node.end_position(),
        });
    }
}
fn canonicalize(ranges: &mut Vec<Range>) {
    ranges.retain(|range| range.start_byte < range.end_byte);
    ranges.sort_by_key(|range| (range.start_byte, range.end_byte));
    let mut kept: Vec<Range> = Vec::with_capacity(ranges.len());
    for &range in ranges.iter() {
        match kept.last_mut() {
            Some(last) if last.end_byte >= range.start_byte => {
                if range.end_byte > last.end_byte {
                    last.end_byte = range.end_byte;
                    last.end_point = range.end_point;
                }
            }
            _ => kept.push(range),
        }
    }
    *ranges = kept;
}

/// A child's syntax nodes can span gaps in the parent's included ranges.
/// Intersect before parsing, not just when publishing spans: prefixes must not
/// become tokens in a nested language.
fn intersect(ranges: &[Range], parent: &[Range]) -> Vec<Range> {
    let mut result = Vec::new();
    let mut first_parent = 0;
    for range in ranges {
        while parent
            .get(first_parent)
            .is_some_and(|outer| outer.end_byte <= range.start_byte)
        {
            first_parent = first_parent.saturating_add(1);
        }
        for outer in parent.get(first_parent..).unwrap_or_default() {
            if outer.start_byte >= range.end_byte {
                break;
            }
            let start = if range.start_byte >= outer.start_byte {
                range
            } else {
                outer
            };
            let end = if range.end_byte <= outer.end_byte {
                range
            } else {
                outer
            };
            if start.start_byte < end.end_byte {
                result.push(Range {
                    start_byte: start.start_byte,
                    start_point: start.start_point,
                    end_byte: end.end_byte,
                    end_point: end.end_point,
                });
            }
        }
    }
    result
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use tree_sitter::Point;

    fn range(start: usize, end: usize) -> Range {
        Range {
            start_byte: start,
            end_byte: end,
            start_point: Point {
                row: 0,
                column: start,
            },
            end_point: Point {
                row: 0,
                column: end,
            },
        }
    }

    fn bytes(ranges: &[Range]) -> Vec<(usize, usize)> {
        ranges.iter().map(|r| (r.start_byte, r.end_byte)).collect()
    }

    #[test]
    fn canonicalize_sorts_merges_touching_ranges_and_drops_empty_ones() {
        let mut ranges = vec![
            range(6, 8),
            range(3, 3),
            range(0, 2),
            range(2, 4),
            range(10, 12),
        ];
        canonicalize(&mut ranges);
        assert_eq!(bytes(&ranges), [(0, 4), (6, 8), (10, 12)]);
        assert_eq!(ranges[0].end_point.column, 4);
        // empty ranges are dropped even where nothing absorbs them
        let mut ranges = vec![range(0, 2), range(5, 5)];
        canonicalize(&mut ranges);
        assert_eq!(bytes(&ranges), [(0, 2)]);
        // a gap of one byte is kept
        let mut ranges = vec![range(0, 2), range(3, 5)];
        canonicalize(&mut ranges);
        assert_eq!(bytes(&ranges), [(0, 2), (3, 5)]);
        // a contained range leaves the outer one, points included
        let mut inner = range(1, 4);
        inner.end_point = Point { row: 7, column: 7 };
        let mut ranges = vec![range(0, 4), inner];
        canonicalize(&mut ranges);
        assert_eq!(bytes(&ranges), [(0, 4)]);
        assert_eq!(ranges[0].end_point, Point { row: 0, column: 4 });
        // an overlapping one extends it to the later end
        let mut ranges = vec![range(0, 4), range(2, 9)];
        canonicalize(&mut ranges);
        assert_eq!(bytes(&ranges), [(0, 9)]);
        assert_eq!(ranges[0].end_point.column, 9);
    }

    #[test]
    fn intersect_keeps_only_the_bytes_inside_the_parent_ranges() {
        let cut = |ranges: &[Range], parent: &[Range]| bytes(&intersect(ranges, parent));
        assert_eq!(
            cut(&[range(0, 10)], &[range(2, 4), range(6, 8)]),
            [(2, 4), (6, 8)]
        );
        assert_eq!(cut(&[range(3, 5)], &[range(0, 10)]), [(3, 5)]);
        assert_eq!(cut(&[range(0, 5)], &[range(3, 10)]), [(3, 5)]);
        assert_eq!(cut(&[range(4, 5)], &[range(0, 2), range(4, 6)]), [(4, 5)]);
        assert_eq!(
            cut(&[range(1, 2), range(4, 5)], &[range(0, 2), range(4, 6)]),
            [(1, 2), (4, 5)]
        );
        // a parent wholly before, or wholly after, shares nothing
        assert!(cut(&[range(8, 9)], &[range(0, 2)]).is_empty());
        assert!(cut(&[range(0, 2)], &[range(2, 5)]).is_empty());
        assert!(cut(&[range(2, 5)], &[range(0, 2)]).is_empty());
        // an empty range yields nothing
        assert!(cut(&[range(3, 3)], &[range(0, 10)]).is_empty());
        // points follow the bytes they were cut at
        let cut = intersect(&[range(0, 5)], &[range(3, 10)]);
        assert_eq!(cut[0].start_point.column, 3);
        assert_eq!(cut[0].end_point.column, 5);
    }

    fn parse(source: &str) -> Tree {
        let mut parser = tree_sitter::Parser::new();
        parser
            .set_language(&tree_sitter_rust::LANGUAGE.into())
            .expect("language");
        parser.parse(source, None).expect("parse")
    }

    #[test]
    fn included_ranges_are_the_gaps_between_the_children_the_policy_skips() {
        let tree = parse("fn f() {}\n");
        let function = tree.root_node().named_child(0).expect("function");
        let ranges = |node: Node<'_>, policy| {
            let mut out = Vec::new();
            included_ranges(node, policy, &mut out);
            bytes(&out)
        };
        assert_eq!(ranges(function, IncludedChildren::None), [(2, 3), (6, 7)]);
        assert_eq!(
            ranges(function, IncludedChildren::Unnamed),
            [(0, 3), (6, 7)]
        );
        assert_eq!(ranges(function, IncludedChildren::All), [(0, 9)]);
        // the part of a node after its last child counts too
        assert_eq!(ranges(tree.root_node(), IncludedChildren::None), [(9, 10)]);
    }

    fn injection(
        language: LanguageId,
        ranges: &[(usize, usize)],
        combined: bool,
        source: LanguageSource,
    ) -> Injection {
        Injection {
            language,
            ranges: ranges.iter().map(|&(a, b)| range(a, b)).collect(),
            combined,
            source,
        }
    }

    fn finish(found: Vec<Injection>, unknown: Vec<(Vec<Range>, LanguageSource)>) -> Vec<Injection> {
        Collector {
            found,
            unknown,
            documentation_groups: Vec::new(),
        }
        .finish()
    }

    #[test]
    fn only_combined_injections_of_one_language_merge() {
        let merged = finish(
            vec![
                injection(LanguageId::Rust, &[(0, 2)], true, LanguageSource::Explicit),
                injection(LanguageId::Rust, &[(4, 6)], true, LanguageSource::Explicit),
            ],
            Vec::new(),
        );
        assert_eq!(merged.len(), 1);
        assert_eq!(bytes(&merged[0].ranges), [(0, 2), (4, 6)]);
        for pair in [
            (LanguageId::Rust, true, LanguageId::Python, true),
            (LanguageId::Rust, false, LanguageId::Rust, false),
            (LanguageId::Rust, true, LanguageId::Rust, false),
            (LanguageId::Rust, false, LanguageId::Rust, true),
        ] {
            let kept = finish(
                vec![
                    injection(pair.0, &[(0, 2)], pair.1, LanguageSource::Explicit),
                    injection(pair.2, &[(4, 6)], pair.3, LanguageSource::Explicit),
                ],
                Vec::new(),
            );
            assert_eq!(kept.len(), 2, "{pair:?}");
        }
    }

    #[test]
    fn an_unknown_explicit_language_drops_a_weaker_guess_for_the_same_bytes() {
        let found = || {
            vec![
                injection(LanguageId::Bash, &[(0, 4)], false, LanguageSource::Shebang),
                injection(
                    LanguageId::Python,
                    &[(0, 4)],
                    false,
                    LanguageSource::Explicit,
                ),
                injection(LanguageId::Rust, &[(0, 5)], false, LanguageSource::Shebang),
            ]
        };
        let unknown = vec![(vec![range(0, 4)], LanguageSource::Explicit)];
        let kept = finish(found(), unknown);
        let languages: Vec<_> = kept.iter().map(|i| i.language).collect();
        assert_eq!(languages, [LanguageId::Python, LanguageId::Rust]);
        // an unknown of the same strength drops nothing
        let kept = finish(found(), vec![(vec![range(0, 4)], LanguageSource::Shebang)]);
        assert_eq!(kept.len(), 3);
    }
}
