//! Commands → byte ranges. THE function: execute and preview both
//! consume `resolve`. Search runs through the compiled query engine
//! (`crate::query`) — linear, typed errors, explicit match ranges.
//!
//! A target (a motion from the cursor, or a text object) first becomes a
//! `Span` in Vim's own terms: two positions and how the far one counts.
//! Vim's range rules then apply to the span in one place (`operated`),
//! whatever produced it.

use std::sync::atomic::{AtomicBool, Ordering};
use strop_core::{Buffer, Range};

use crate::types::*;

mod blocks;
mod find;
mod motion;
mod objects;
mod pairs;
pub(crate) mod search;
mod tags;
mod walk;
mod words;

pub use find::find_character;
pub(crate) use objects::match_pair;
pub use pairs::{delimiter_pair, matching_delimiter_at, MatchCancelled};
pub use search::literal_from;
pub use words::{is_keyword, word_run};

use crate::query::{search_backward, search_forward, CompiledQuery, QueryError, SearchMatch};
use objects::surround_pair;
use walk::Walk;

/// How the far end of a span counts (Vim's `motion_type` + `inclusive`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Up to, not including, the end position.
    Exclusive,
    /// Through the character at the end position.
    Inclusive,
    /// Every line from the start's to the end's.
    Linewise,
}

/// The text a target covers, before the range rules: `start <= end`.
#[derive(Debug, Clone, Copy)]
struct Span {
    start: usize,
    end: usize,
    kind: Kind,
    /// A tag object: Vim sets its end itself, so the exclusive column-1 rule
    /// (made for motions) does not apply.
    object: bool,
}

/// Unwrap an Option helper's None into the command resolving to
/// nothing (Ok(None)) — the body keeps its `?` shape where helpers
/// return Option, while query errors propagate as Err.
macro_rules! none {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => return Ok(None),
        }
    };
}

/// The structural text object categories resolved via [`StructuralOracle`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StructuralObject {
    Function,
    Class,
    Argument,
    Comment,
}

/// Pure read-only AST query interface supplied by the caller (e.g. over
/// `strop_syntax::SyntaxTree`) so `strop-grammar` stays dependency-free while
/// preview and execute consume the single pure resolver (`Doctrine 2`, `SYN-2`).
pub trait StructuralOracle {
    /// Exclusive byte range `(start, end)` of the `count`-th enclosing object
    /// around `cursor`.
    fn object_range(
        &self,
        object: StructuralObject,
        inner: bool,
        cursor: usize,
        count: usize,
    ) -> Option<(usize, usize)>;

    /// Destination byte offset for `]m`/`[m` (`end = false`) or `]M`/`[M`
    /// (`end = true`).
    fn function_motion(
        &self,
        backward: bool,
        end: bool,
        cursor: usize,
        count: usize,
    ) -> Option<usize>;
}

/// Resolve a complete command against the buffer at `cursor`.
/// This is THE function: execute and preview both consume it.
/// Err carries a query failure (a cancelled search); Ok(None)
/// means the command finds nothing here.
pub fn resolve(buf: &Buffer, cursor: usize, cmd: &Command) -> Result<Option<Resolved>, QueryError> {
    resolve_controlled(buf, cursor, cmd, None, None)
}

/// Resolve a complete command against the buffer at `cursor`, consulting
/// `oracle` for AST text objects and structural function motions.
pub fn resolve_with_oracle(
    buf: &Buffer,
    cursor: usize,
    cmd: &Command,
    oracle: Option<&dyn StructuralOracle>,
) -> Result<Option<Resolved>, QueryError> {
    resolve_controlled(buf, cursor, cmd, None, oracle)
}

fn object_name(obj: Object) -> String {
    match obj {
        Object::Word => "word".into(),
        Object::BigWord => "WORD".into(),
        Object::Paragraph => "paragraph".into(),
        Object::Tag => "tag".into(),
        Object::Quote(q) => q.to_string(),
        Object::Bracket { open, .. } => open.to_string(),
        Object::Nearest => "nearest pair".into(),
        Object::Function => "function".into(),
        Object::Class => "class".into(),
        Object::Argument => "argument".into(),
        Object::Comment => "comment".into(),
    }
}

/// Cursor side effect of a refused operator (no edit or register write).
/// A fresh `current_word` selection walks forward; its only failure is
/// exhausting the buffer. Vim leaves that walk at EOF, clamped to the
/// last character for Normal mode. Do not run the walk a second time.
pub fn cursor_after_refusal(buf: &Buffer, cmd: &Command) -> Option<usize> {
    if cmd.force == Some(Force::Blockwise)
        || !matches!(
            cmd.target,
            Target::Object {
                obj: Object::Word | Object::BigWord,
                ..
            }
        )
    {
        return None;
    }
    let mut walk = Walk::new(buf, buf.line_end(buf.last_content_line()));
    if walk.col() > 0 {
        walk.dec();
    }
    Some(walk.pos)
}

fn resolve_controlled(
    buf: &Buffer,
    cursor: usize,
    cmd: &Command,
    cancel: Option<&AtomicBool>,
    oracle: Option<&dyn StructuralOracle>,
) -> Result<Option<Resolved>, QueryError> {
    check_cancel(cancel)?;
    let count = cmd.count.unwrap_or(1);
    let mut motion_target = None;
    let (span, spec) = match &cmd.target {
        Target::Linewise => none!(line_span(buf, cursor, count, cmd.op)),
        Target::Object { inner, obj } => {
            none!(object_span(buf, cursor, *obj, *inner, count, oracle))
        }
        Target::Match { backward, query } => {
            let query = none!(query.as_ref());
            let hit = none!(counted_match(buf, cursor, query, *backward, count, cancel)?);
            (
                Span {
                    start: hit.start.get(),
                    end: hit.end.get(),
                    kind: Kind::Exclusive,
                    object: false,
                },
                format!("match /{}", query.source()),
            )
        }
        Target::SurroundDelete(ch) | Target::SurroundChange { from: ch, .. } => {
            return Ok(surrounding(buf, cursor, *ch, count));
        }
        Target::SurroundAdd { ch, inner } if **inner == Target::Linewise => {
            return Ok(Some(surround_line(buf, cursor, *ch)));
        }
        Target::SurroundAdd { ch, inner } => {
            // resolve the inner motion as if yanked, then wrap its range
            let sub = Command {
                op: Some(Op::Yank),
                register: None,
                count: Some(1),
                target: (**inner).clone(),
                force: None,
                keys: String::new(),
            };
            let mut resolved = none!(resolve_controlled(buf, cursor, &sub, cancel, oracle)?);
            resolved.spec = format!(
                "yank, surround with {}, {} bytes",
                *ch,
                resolved.range.len()
            );
            let (start, end) = (resolved.range.start, resolved.range.end);
            resolved.pair = Some((Range::charwise(start, start), Range::charwise(end, end)));
            return Ok(Some(resolved));
        }
        Target::Motion(m) => {
            let moved = none!(motion::moved(
                buf, cursor, m, cmd.count, cmd.op, cancel, oracle
            )?);
            motion_target = Some(moved.to);
            (
                Span {
                    start: cursor.min(moved.to),
                    end: cursor.max(moved.to),
                    kind: moved.kind,
                    object: false,
                },
                motion::name(m, cmd.op),
            )
        }
    };
    check_cancel(cancel)?;
    Ok(ranged(buf, span, spec, motion_target, cmd))
}

/// `dd` and its like: `count` whole lines from the cursor's.
fn line_span(buf: &Buffer, cursor: usize, count: usize, op: Option<Op>) -> Option<(Span, String)> {
    let last = buf.last_content_line();
    let line = buf.line_of(cursor).min(last);
    if count > 1 && line == last {
        // Vim: `2dd` on the last line cannot move down, and fails
        return None;
    }
    let end_line = line.saturating_add(count - 1).min(last);
    Some((
        Span {
            start: motion::line_landing(buf, cursor, line, op),
            end: buf.line_start(end_line),
            kind: Kind::Linewise,
            object: false,
        },
        format!("{count} line{}", if count > 1 { "s" } else { "" }),
    ))
}

fn object_span(
    buf: &Buffer,
    cursor: usize,
    obj: Object,
    inner: bool,
    count: usize,
    oracle: Option<&dyn StructuralOracle>,
) -> Option<(Span, String)> {
    let extent = objects::extent(buf, cursor, None, obj, inner, count, oracle)?;
    let object = matches!(
        obj,
        Object::Tag | Object::Function | Object::Class | Object::Argument | Object::Comment
    );
    Some((
        Span {
            start: extent.start,
            end: extent.end,
            kind: extent.kind,
            object,
        },
        format!(
            "{} {}",
            if inner { "inner" } else { "around" },
            object_name(obj)
        ),
    ))
}

/// `gn` / `gN`: the `count`-th match from the cursor.
fn counted_match(
    buf: &Buffer,
    cursor: usize,
    query: &CompiledQuery,
    backward: bool,
    count: usize,
    cancel: Option<&AtomicBool>,
) -> Result<Option<SearchMatch>, QueryError> {
    let mut hit = None;
    let mut from = cursor;
    for step in 0..count {
        check_cancel(cancel)?;
        let first = step == 0;
        hit = if backward {
            match search_backward(buf, buf.ceil_boundary(from + usize::from(first)), query)? {
                Some(hit) => Some(hit),
                None => search_backward(buf, buf.len_bytes(), query)?,
            }
        } else {
            match_ahead(buf, from, query, first)?
        };
        let Some(found) = hit else {
            return Ok(None);
        };
        from = found.start.get();
    }
    Ok(hit)
}

/// The next match forward, wrapping; on the first step one under the
/// cursor is the one selected.
fn match_ahead(
    buf: &Buffer,
    from: usize,
    query: &CompiledQuery,
    first: bool,
) -> Result<Option<SearchMatch>, QueryError> {
    let next = buf.ceil_boundary(from + 1);
    let under = search_backward(buf, next, query)?.filter(|hit| first && hit.end.get() > from);
    if under.is_some() {
        return Ok(under);
    }
    match search_forward(buf, next, query)? {
        Some(hit) => Ok(Some(hit)),
        None => search_forward(buf, 0, query),
    }
}

/// `md` / `mr`: the pair around the cursor, and its two delimiters.
fn surrounding(buf: &Buffer, cursor: usize, ch: char, count: usize) -> Option<Resolved> {
    let (o, c) = surround_pair(buf, cursor, ch, count)?;
    let delimiter = |at: usize| Range::charwise(at, buf.ceil_boundary(at + 1));
    Some(Resolved {
        range: Range::charwise(o, buf.ceil_boundary(c + 1)),
        motion_target: None,
        origin: o,
        end_adjusted: false,
        spec: format!("surround {ch}"),
        pair: Some((delimiter(o), delimiter(c))),
    })
}

/// `mss`: the line's text, without its indent or its break.
fn surround_line(buf: &Buffer, cursor: usize, ch: char) -> Resolved {
    let line = buf.line_of(cursor);
    let (start, end) = (buf.line_start(line), buf.line_end(line));
    let first = (start..end)
        .find(|&at| !matches!(buf.byte(at), b' ' | b'\t'))
        .unwrap_or(end);
    Resolved {
        range: Range::charwise(first, end),
        motion_target: None,
        origin: first,
        end_adjusted: false,
        spec: format!("surround the line with {ch}"),
        pair: Some((Range::charwise(first, first), Range::charwise(end, end))),
    }
}

/// The range rules applied to a target's span, under its operator if any.
fn ranged(
    buf: &Buffer,
    span: Span,
    spec: String,
    motion_target: Option<usize>,
    cmd: &Command,
) -> Option<Resolved> {
    if cmd.op.is_some() && cmd.force == Some(Force::Blockwise) {
        // a forced block needs a column model the resolver does not have
        return None;
    }
    let force = cmd.op.and(cmd.force);
    let (range, origin, end_adjusted) = operated(buf, span, cmd.op, force);
    let inclusiveness = |inclusive: bool| {
        if inclusive {
            "inclusive"
        } else {
            "exclusive"
        }
    };
    // No operator: the span as it stands (a motion's travel, or the
    // object Visual mode selects).
    let spec = match cmd.op {
        None => format!("{spec} · {}", inclusiveness(span.kind == Kind::Inclusive)),
        Some(op) => format!(
            "{}, {}, {} bytes · {}",
            op.name(),
            spec,
            range.len(),
            inclusiveness(range.inclusive() || range.is_linewise())
        ),
    };
    Some(Resolved {
        range,
        motion_target,
        origin,
        end_adjusted,
        spec,
        pair: None,
    })
}

/// Vim's range rules (`do_pending_operator`), in its order: forcing
/// (`:help o_v`), exclusive-linewise (`:help exclusive-linewise`), the
/// `d` exception (`:help d`), the empty-range case-operator rule, then the
/// bytes — lowered through `strop_kernel::grammar::operated_span` (#1143).
fn operated(
    buf: &Buffer,
    span: Span,
    op: Option<Op>,
    force: Option<Force>,
) -> (Range, usize, bool) {
    use strop_kernel::grammar::{self as kg, ForceKind, OpFlags, OperatedFacts, RawSpan, SpanKind};

    let to_kind = |k: Kind| match k {
        Kind::Exclusive => SpanKind::Exclusive,
        Kind::Inclusive => SpanKind::Inclusive,
        Kind::Linewise => SpanKind::Linewise,
    };
    let force_kind = match force {
        Some(Force::Charwise) => ForceKind::Charwise,
        Some(Force::Linewise) => ForceKind::Linewise,
        Some(Force::Blockwise) | None => ForceKind::None,
    };
    let op_flags = OpFlags {
        has_op: op.is_some(),
        on_lines: op.is_some_and(Op::on_lines),
        is_delete: op == Some(Op::Delete),
        is_case_op: matches!(op, Some(Op::Upper | Op::Lower | Op::ToggleCase | Op::Rot13)),
    };

    let (start_line, end_line) = (buf.line_of(span.start), buf.line_of(span.end));
    let start_line_start = buf.line_start(start_line);
    let start_line_end = buf.line_end(start_line);
    let start_walk = Walk::new(buf, span.start);
    let start_in_indent = start_walk.in_indent(0);
    let end_line_start = buf.line_start(end_line);
    let end_line_end = buf.line_end(end_line);
    let end_cluster_end = if span.end < end_line_end {
        buf.cluster_end(span.end)
    } else {
        span.end
    };
    let after_end_line = if end_line + 1 >= buf.len_lines() {
        buf.len_bytes()
    } else {
        buf.line_start(end_line + 1)
    };
    let all_blanks =
        |from: usize, to: usize| (from..to).all(|at| matches!(buf.byte(at), b' ' | b'\t'));

    let (
        prev_line_start,
        prev_line_end,
        prev_line_last_char,
        prev_line_nonempty,
        prev_multiline,
        prev_after_end_line,
        prev_end_cluster_end,
        prev_trailing_blanks_incl,
        prev_trailing_blanks_excl,
    ) = if end_line > 0 {
        let previous = end_line - 1;
        let pls = buf.line_start(previous);
        let ple = buf.line_end(previous);
        let nonempty = ple > pls;
        let last_ch = if nonempty {
            buf.clamp_boundary(ple - 1).max(pls)
        } else {
            pls
        };
        let pce = if last_ch < ple {
            buf.cluster_end(last_ch)
        } else {
            last_ch
        };
        let prev_after = if previous + 1 >= buf.len_lines() {
            buf.len_bytes()
        } else {
            buf.line_start(previous + 1)
        };
        (
            pls,
            ple,
            last_ch,
            nonempty,
            previous > start_line,
            prev_after,
            pce,
            all_blanks(pce, ple),
            all_blanks(pls, ple),
        )
    } else {
        (0, 0, 0, false, false, 0, 0, true, true)
    };

    let start_next_char_end = buf
        .ceil_boundary(span.start.saturating_add(1).min(buf.len_bytes()))
        .min(start_line_end);

    let facts = OperatedFacts {
        buf_len: buf.len_bytes(),
        start_line_start,
        start_line_end,
        start_at_line_start: span.start == start_line_start,
        start_line_is_zero: start_line == 0,
        start_next_char_end,
        start_in_indent,
        multiline: end_line > start_line,
        end_at_line_start: span.end == end_line_start,
        prev_line_start,
        prev_line_end,
        prev_line_last_char,
        prev_line_nonempty,
        prev_multiline,
        prev_after_end_line,
        prev_end_cluster_end,
        prev_trailing_blanks_incl,
        prev_trailing_blanks_excl,
        end_line_end,
        end_cluster_end,
        after_end_line,
        trailing_blanks_after_cluster: all_blanks(end_cluster_end, end_line_end),
        trailing_blanks_after_end: all_blanks(span.end, end_line_end),
    };

    let lowered = kg::operated_span(
        RawSpan {
            start: span.start,
            end: span.end,
            kind: to_kind(span.kind),
            is_object: span.object,
        },
        force_kind,
        op_flags,
        facts,
    );
    let range = if lowered.linewise {
        Range::linewise(lowered.start, lowered.end)
    } else if lowered.inclusive {
        Range::charwise(lowered.start, lowered.end).with_inclusive(true)
    } else {
        Range::charwise(lowered.start, lowered.end)
    };
    (range, lowered.origin, lowered.end_adjusted)
}

/// A text object in Visual mode: the selection it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectSelection {
    pub anchor: usize,
    pub head: usize,
    /// The object is whole lines (`ip`): Visual becomes linewise.
    pub linewise: bool,
}

/// Select `cmd`'s text object in Visual mode. A selection of one
/// character selects the object under it; a longer one is extended by
/// the object (`viwiw`, `vipip`, `vi(i(`), in the selection's direction.
pub fn select_object(
    buf: &Buffer,
    anchor: usize,
    head: usize,
    cmd: &Command,
) -> Option<ObjectSelection> {
    select_object_with_oracle(buf, anchor, head, cmd, None)
}

/// Select `cmd`'s text object in Visual mode, consulting `oracle` for AST
/// text objects.
pub fn select_object_with_oracle(
    buf: &Buffer,
    anchor: usize,
    head: usize,
    cmd: &Command,
    oracle: Option<&dyn StructuralOracle>,
) -> Option<ObjectSelection> {
    let Target::Object { inner, obj } = &cmd.target else {
        return None;
    };
    let count = cmd.count.unwrap_or(1);
    let extent = objects::extent(buf, head, Some((anchor, head)), *obj, *inner, count, oracle)?;
    let (start, end) = (extent.start, extent.end);
    let kind = match extent.kind {
        Kind::Linewise => strop_kernel::grammar::SpanKind::Linewise,
        Kind::Inclusive => strop_kernel::grammar::SpanKind::Inclusive,
        Kind::Exclusive => strop_kernel::grammar::SpanKind::Exclusive,
    };
    let prev_char = if end > start {
        buf.clamp_boundary(end - 1)
    } else {
        start
    };
    strop_kernel::grammar::object_selection(start, end, kind, prev_char, buf.len_bytes()).map(
        |sel| ObjectSelection {
            anchor: sel.anchor,
            head: sel.head,
            linewise: sel.linewise,
        },
    )
}

/// Where the cursor lands after a resolved motion command.
pub fn cursor_after(_buf: &Buffer, _cursor: usize, _cmd: &Command, r: &Resolved) -> usize {
    r.motion_target.unwrap_or(r.range.start.get())
}

/// A command resolved against a cursor SET (0014 wave 3): preview
/// renders exactly these ranges, execute applies exactly these ranges.
/// The preview cannot lie because both consume this object.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ActionPlan {
    /// Sorted by start, deduped, non-overlapping (overlaps keep the
    /// lower range — the first cursor to claim a region owns it).
    pub targets: Vec<PlannedTarget>,
}

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct PlannedTarget {
    /// The cursor this range was resolved from.
    pub cursor: usize,
    pub range: Range,
    /// `Resolved::origin`: the operated text's first position.
    pub origin: usize,
    /// `Resolved::end_adjusted`.
    pub end_adjusted: bool,
    /// `Resolved::motion_target`.
    pub motion_target: Option<usize>,
}

/// Resolve one command over every cursor; Ok(None) when nothing
/// resolves; Err carries a query failure from any cursor's attempt.
pub fn plan(
    buf: &Buffer,
    cursors: &[usize],
    cmd: &Command,
) -> Result<Option<ActionPlan>, QueryError> {
    plan_with_oracle(buf, cursors, cmd, None)
}

/// Resolve one command over every cursor with an optional [`StructuralOracle`].
pub fn plan_with_oracle(
    buf: &Buffer,
    cursors: &[usize],
    cmd: &Command,
    oracle: Option<&dyn StructuralOracle>,
) -> Result<Option<ActionPlan>, QueryError> {
    let resolved = resolve_many_with_oracle(buf, cursors, cmd, oracle)?;
    Ok(ActionPlan::from_resolved(cursors, &resolved))
}

impl ActionPlan {
    /// Preserve the same sorted, non-overlapping plan without running the
    /// resolver twice when a worker also needs each cursor's motion result.
    pub fn from_resolved(cursors: &[usize], resolved: &[Option<Resolved>]) -> Option<Self> {
        debug_assert_eq!(cursors.len(), resolved.len());
        let mut targets: Vec<_> = cursors
            .iter()
            .zip(resolved)
            .filter_map(|(&cursor, resolved)| {
                resolved.as_ref().map(|resolved| PlannedTarget {
                    cursor,
                    range: resolved.range,
                    origin: resolved.origin,
                    end_adjusted: resolved.end_adjusted,
                    motion_target: resolved.motion_target,
                })
            })
            .collect();
        if targets.is_empty() {
            return None;
        }
        targets.sort_by_key(|target| target.range.start);
        targets.dedup_by_key(|target| (target.range.start, target.range.end));
        // The proved filter (strop_kernel::editmap::keep_disjoint): a target
        // survives when it starts at or after the end of every target kept
        // before it, so the kept non-empty ranges are a batch the buffer's
        // admission accepts.
        let ranges: Vec<(usize, usize)> = targets
            .iter()
            .map(|target| (target.range.start.get(), target.range.end.get()))
            .collect();
        let mut keep = vec![false; ranges.len()];
        strop_kernel::editmap::keep_disjoint(&ranges, &mut keep);
        let mut verdicts = keep.into_iter();
        targets.retain(|_| verdicts.next() == Some(true));
        Some(Self { targets })
    }
}

/// The same command resolved at every cursor, independently — no
/// overlap dedup (that is plan()'s shape for edits). Cursor movement
/// and incsearch consume this: every cursor seeks from its own
/// position with the exact command semantics.
pub fn resolve_many(
    buf: &Buffer,
    cursors: &[usize],
    cmd: &Command,
) -> Result<Vec<Option<Resolved>>, QueryError> {
    resolve_many_with_oracle(buf, cursors, cmd, None)
}

/// Like [`resolve_many`], consulting `oracle` for structural targets.
pub fn resolve_many_with_oracle(
    buf: &Buffer,
    cursors: &[usize],
    cmd: &Command,
    oracle: Option<&dyn StructuralOracle>,
) -> Result<Vec<Option<Resolved>>, QueryError> {
    cursors
        .iter()
        .map(|&c| resolve_with_oracle(buf, c, cmd, oracle))
        .collect()
}

/// The same pure resolver under a native work owner's stop flag.
pub fn resolve_many_cancellable(
    buf: &Buffer,
    cursors: &[usize],
    cmd: &Command,
    cancel: &AtomicBool,
) -> Result<Vec<Option<Resolved>>, QueryError> {
    cursors
        .iter()
        .map(|&cursor| resolve_controlled(buf, cursor, cmd, Some(cancel), None))
        .collect()
}

pub(crate) fn check_cancel(cancel: Option<&AtomicBool>) -> Result<(), QueryError> {
    if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
        Err(QueryError::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod motions_golden;

#[cfg(test)]
mod block_pins;

#[cfg(test)]
mod survivors;

#[cfg(test)]
mod span_lowering_tests {
    use super::*;
    use crate::{parse, Parse};

    #[test]
    fn span_lowering_preview_matches_execute_for_every_operator_case() {
        let cases: &[(&str, usize, &str)] = &[
            ("  alpha\n  beta\ngamma\n", 2, "dj"),
            ("  alpha\nbeta\ngamma\n", 2, "d/beta\r"),
            ("alpha beta\ngamma\n", 6, "d/gamma\r"),
            ("alpha\nbeta\ngamma\n", 0, "dvj"),
            ("alpha beta\n", 0, "dvw"),
            ("alpha beta\ngamma\n", 0, "dVe"),
            ("alpha\nbeta\n", 0, "gUh"),
            ("alpha\nbeta\n", 6, "gUh"),
            ("e\u{0301}x\n", 0, "dl"),
            ("one\r\ntwo\r\nthree\r\n", 0, "dj"),
            ("first\nlast", 6, "dl"),
        ];
        for &(text, cursor, keys) in cases {
            let buf = Buffer::from_text(text);
            let Parse::Complete(cmd) = parse(keys) else {
                panic!("expected complete command for {keys:?}");
            };
            let preview = resolve(&buf, cursor, &cmd).expect("preview resolves");
            let execute = resolve(&buf, cursor, &cmd).expect("execute resolves");
            assert_eq!(
                preview
                    .as_ref()
                    .map(|r| (r.range, r.origin, r.end_adjusted)),
                execute
                    .as_ref()
                    .map(|r| (r.range, r.origin, r.end_adjusted)),
                "preview != execute for {keys:?} at {cursor}"
            );
            if let Some(resolved) = preview {
                assert!(resolved.range.start.get() <= resolved.range.end.get());
                assert!(resolved.range.end.get() <= buf.len_bytes());
            }
        }
    }
}
