//! Ring-0 operator-motion, text-object, and Visual span lowering calculus (#1143).
//!
//! Pure, total lowering over precomputed buffer boundary facts (`no_std`, no
//! closures, no overflow). Every operator-motion resolution, empty-range case
//! operator patch, object selection, and Visual selection range lowers through
//! this module.

/// How the far end of a span counts (Vim's `motion_type` + `inclusive`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// Up to, not including, the end position.
    Exclusive,
    /// Through the character cluster at the end position.
    Inclusive,
    /// Whole lines from the start's line through the end's line.
    Linewise,
}

/// Explicit motionwise forcing (`:help o_v`, `:help o_V`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForceKind {
    None,
    Charwise,
    Linewise,
}

/// Operator properties that affect span lowering.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpFlags {
    /// Whether an operator is present (`false` for bare motions).
    pub has_op: bool,
    /// Whether the operator always acts on whole lines (`>`, `<`, `!`, `gc`, `gq`, ...).
    pub on_lines: bool,
    /// Whether the operator is `d` (subject to `:help d` trailing-blank promotion).
    pub is_delete: bool,
    /// Whether the operator is a case transform (`gU`, `gu`, `g~`, `g?`).
    pub is_case_op: bool,
}

/// Raw target span before Vim's range rules apply (`start <= end`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawSpan {
    pub start: usize,
    pub end: usize,
    pub kind: SpanKind,
    /// Tag / AST text object: Vim sets its end itself, so the exclusive
    /// column-1 rule (made for motions) does not apply.
    pub is_object: bool,
}

/// Precomputed buffer boundary facts for [`operated_span`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperatedFacts {
    pub buf_len: usize,
    pub start_line_start: usize,
    pub start_line_end: usize,
    pub start_at_line_start: bool,
    pub start_line_is_zero: bool,
    pub start_next_char_end: usize,
    pub start_in_indent: bool,
    pub multiline: bool,
    pub end_at_line_start: bool,
    pub prev_line_start: usize,
    pub prev_line_end: usize,
    pub prev_line_last_char: usize,
    pub prev_line_nonempty: bool,
    pub prev_multiline: bool,
    pub prev_after_end_line: usize,
    pub prev_end_cluster_end: usize,
    pub prev_trailing_blanks_incl: bool,
    pub prev_trailing_blanks_excl: bool,
    pub end_line_end: usize,
    pub end_cluster_end: usize,
    pub after_end_line: usize,
    pub trailing_blanks_after_cluster: bool,
    pub trailing_blanks_after_end: bool,
}

/// Lowered byte span returned by [`operated_span`] and [`visual_span`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoweredSpan {
    pub start: usize,
    pub end: usize,
    pub linewise: bool,
    pub inclusive: bool,
    pub origin: usize,
    pub end_adjusted: bool,
}

/// Visual selection mode for [`visual_span`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VisualMode {
    Charwise,
    Linewise,
}

/// Precomputed buffer boundary facts for [`visual_span`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisualFacts {
    pub buf_len: usize,
    pub first_line_start: usize,
    pub after_last_line: usize,
    pub at_line_end: bool,
    pub at_buffer_end: bool,
    pub next_line_start: usize,
    pub next_char_end: usize,
}

/// Lowered Visual text-object selection returned by [`object_selection`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectSpan {
    pub anchor: usize,
    pub head: usize,
    pub linewise: bool,
}

fn min_usize(a: usize, b: usize) -> usize {
    if a <= b {
        a
    } else {
        b
    }
}

fn max_usize(a: usize, b: usize) -> usize {
    if a >= b {
        a
    } else {
        b
    }
}

/// Apply Vim's motionwise forcing (`:help o_v`, `:help o_V`).
///
/// `ForceKind::Charwise` swaps `Exclusive` ↔ `Inclusive` (and turns `Linewise`
/// into `Exclusive`); `ForceKind::Linewise` always yields `Linewise`.
pub fn apply_force(kind: SpanKind, force: ForceKind) -> SpanKind {
    match force {
        ForceKind::None => kind,
        ForceKind::Linewise => SpanKind::Linewise,
        ForceKind::Charwise => match kind {
            SpanKind::Linewise => SpanKind::Exclusive,
            SpanKind::Inclusive => SpanKind::Exclusive,
            SpanKind::Exclusive => SpanKind::Inclusive,
        },
    }
}

/// Whether the exclusive-linewise rule (`:help exclusive-linewise`) fires for
/// `forced_kind`.
fn is_exclusive(kind: SpanKind) -> bool {
    match kind {
        SpanKind::Exclusive => true,
        SpanKind::Inclusive => false,
        SpanKind::Linewise => false,
    }
}

fn is_inclusive(kind: SpanKind) -> bool {
    match kind {
        SpanKind::Inclusive => true,
        SpanKind::Exclusive => false,
        SpanKind::Linewise => false,
    }
}

fn is_linewise(kind: SpanKind) -> bool {
    match kind {
        SpanKind::Linewise => true,
        SpanKind::Exclusive => false,
        SpanKind::Inclusive => false,
    }
}

fn is_force_none(force: ForceKind) -> bool {
    match force {
        ForceKind::None => true,
        ForceKind::Charwise => false,
        ForceKind::Linewise => false,
    }
}

fn exclusive_linewise_step(
    raw: RawSpan,
    forced: SpanKind,
    op: OpFlags,
    facts: OperatedFacts,
) -> (SpanKind, usize, bool, bool) {
    if op.has_op
        && !raw.is_object
        && is_exclusive(forced)
        && facts.multiline
        && facts.end_at_line_start
    {
        if facts.start_in_indent {
            (SpanKind::Linewise, facts.prev_line_start, true, true)
        } else if facts.prev_line_nonempty {
            (SpanKind::Inclusive, facts.prev_line_last_char, false, true)
        } else {
            (SpanKind::Exclusive, facts.prev_line_start, false, true)
        }
    } else {
        (forced, raw.end, false, false)
    }
}

fn past_and_blanks(
    kind: SpanKind,
    eff_end: usize,
    backed_up: bool,
    facts: OperatedFacts,
) -> (usize, bool) {
    let eff_end_line_end = if backed_up {
        facts.prev_line_end
    } else {
        facts.end_line_end
    };
    if is_inclusive(kind) && eff_end < eff_end_line_end {
        if backed_up {
            (facts.prev_end_cluster_end, facts.prev_trailing_blanks_incl)
        } else {
            (facts.end_cluster_end, facts.trailing_blanks_after_cluster)
        }
    } else if backed_up {
        (eff_end, facts.prev_trailing_blanks_excl)
    } else {
        (eff_end, facts.trailing_blanks_after_end)
    }
}

fn delete_promote(
    kind: SpanKind,
    force: ForceKind,
    op: OpFlags,
    eff_multiline: bool,
    start_in_indent: bool,
    trailing_blanks: bool,
) -> SpanKind {
    if op.has_op
        && op.is_delete
        && is_force_none(force)
        && !is_linewise(kind)
        && eff_multiline
        && start_in_indent
        && trailing_blanks
    {
        SpanKind::Linewise
    } else {
        kind
    }
}

fn materialize_span(
    kind: SpanKind,
    origin: usize,
    eff_end: usize,
    past: usize,
    start_line_start: usize,
    eff_after_end_line: usize,
    buf_len: usize,
) -> (usize, usize, bool, bool) {
    match kind {
        SpanKind::Linewise => {
            let s = min_usize(start_line_start, buf_len);
            let e = max_usize(min_usize(eff_after_end_line, buf_len), s);
            (s, e, true, false)
        }
        SpanKind::Inclusive => {
            let e = max_usize(min_usize(past, buf_len), origin);
            (origin, e, false, true)
        }
        SpanKind::Exclusive => {
            let e = max_usize(min_usize(eff_end, buf_len), origin);
            (origin, e, false, false)
        }
    }
}

/// Lower a raw operator-motion (or bare motion) span using Vim's
/// `do_pending_operator` rules in order:
/// 1. Forcing (`:help o_v` / `:help o_V`).
/// 2. Exclusive-linewise (`:help exclusive-linewise`).
/// 3. Line-only operators (`Op::on_lines`).
/// 4. Inclusive cluster end and the `d` trailing-blank promotion (`:help d`).
/// 5. Empty-range case-operator patch (`gU`/`gu`/`g~`/`g?` on exclusive column 0).
///
/// Total over all `usize` inputs; always satisfies `start <= end <= buf_len`.
pub fn operated_span(
    raw: RawSpan,
    force: ForceKind,
    op: OpFlags,
    facts: OperatedFacts,
) -> LoweredSpan {
    let raw_kind = raw.kind;
    let forced = apply_force(raw_kind, force);
    let (kind_after_excl, eff_end, end_adjusted, backed_up) =
        exclusive_linewise_step(raw, forced, op, facts);

    let kind_after_on_lines = if op.has_op && op.on_lines {
        SpanKind::Linewise
    } else {
        kind_after_excl
    };

    let eff_after_end_line = if backed_up {
        facts.prev_after_end_line
    } else {
        facts.after_end_line
    };
    let eff_multiline = if backed_up {
        facts.prev_multiline
    } else {
        facts.multiline
    };

    let (past, trailing_blanks) = past_and_blanks(kind_after_on_lines, eff_end, backed_up, facts);
    let final_kind = delete_promote(
        kind_after_on_lines,
        force,
        op,
        eff_multiline,
        facts.start_in_indent,
        trailing_blanks,
    );

    let origin = min_usize(raw.start, facts.buf_len);
    let (base_start, base_end, base_linewise, base_inclusive) = materialize_span(
        final_kind,
        origin,
        eff_end,
        past,
        facts.start_line_start,
        eff_after_end_line,
        facts.buf_len,
    );

    if op.has_op
        && op.is_case_op
        && is_exclusive(raw_kind)
        && base_start == base_end
        && facts.start_at_line_start
    {
        let patch_end = if facts.start_line_is_zero {
            min_usize(facts.start_next_char_end, facts.start_line_end)
        } else {
            facts.start_line_end
        };
        let e = max_usize(min_usize(patch_end, facts.buf_len), origin);
        LoweredSpan {
            start: origin,
            end: e,
            linewise: false,
            inclusive: false,
            origin,
            end_adjusted,
        }
    } else {
        LoweredSpan {
            start: base_start,
            end: base_end,
            linewise: base_linewise,
            inclusive: base_inclusive,
            origin,
            end_adjusted,
        }
    }
}

/// Lower a Visual selection (`anchor`, `head`) in `Charwise` or `Linewise` mode
/// into a clamped `[start, end)` byte span (`start <= end <= buf_len`).
pub fn visual_span(
    anchor: usize,
    head: usize,
    mode: VisualMode,
    facts: VisualFacts,
) -> LoweredSpan {
    match mode {
        VisualMode::Linewise => {
            let s = min_usize(facts.first_line_start, facts.buf_len);
            let e = max_usize(min_usize(facts.after_last_line, facts.buf_len), s);
            LoweredSpan {
                start: s,
                end: e,
                linewise: true,
                inclusive: false,
                origin: s,
                end_adjusted: false,
            }
        }
        VisualMode::Charwise => {
            let s = min_usize(min_usize(anchor, head), facts.buf_len);
            let last = min_usize(max_usize(anchor, head), facts.buf_len);
            let raw_e = if facts.at_buffer_end {
                last
            } else if facts.at_line_end {
                facts.next_line_start
            } else {
                facts.next_char_end
            };
            let e = max_usize(min_usize(raw_e, facts.buf_len), s);
            LoweredSpan {
                start: s,
                end: e,
                linewise: false,
                inclusive: true,
                origin: s,
                end_adjusted: false,
            }
        }
    }
}

/// Lower a text-object extent into a Visual selection (`select_object`).
pub fn object_selection(
    start: usize,
    end: usize,
    kind: SpanKind,
    prev_char_before_end: usize,
    buf_len: usize,
) -> Option<ObjectSpan> {
    let s = min_usize(start, buf_len);
    match kind {
        SpanKind::Linewise => Some(ObjectSpan {
            anchor: s,
            head: min_usize(end, buf_len),
            linewise: true,
        }),
        SpanKind::Inclusive => Some(ObjectSpan {
            anchor: s,
            head: min_usize(end, buf_len),
            linewise: false,
        }),
        SpanKind::Exclusive => {
            if end > start {
                Some(ObjectSpan {
                    anchor: s,
                    head: min_usize(prev_char_before_end, buf_len),
                    linewise: false,
                })
            } else {
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_facts() -> OperatedFacts {
        OperatedFacts {
            buf_len: 20,
            start_line_start: 0,
            start_line_end: 8,
            start_at_line_start: true,
            start_line_is_zero: true,
            start_next_char_end: 1,
            start_in_indent: true,
            multiline: true,
            end_at_line_start: true,
            prev_line_start: 0,
            prev_line_end: 8,
            prev_line_last_char: 7,
            prev_line_nonempty: true,
            prev_multiline: false,
            prev_after_end_line: 9,
            prev_end_cluster_end: 8,
            prev_trailing_blanks_incl: true,
            prev_trailing_blanks_excl: true,
            end_line_end: 15,
            end_cluster_end: 10,
            after_end_line: 16,
            trailing_blanks_after_cluster: false,
            trailing_blanks_after_end: false,
        }
    }

    #[test]
    fn forcing_involution_and_rules() {
        assert_eq!(
            apply_force(
                apply_force(SpanKind::Exclusive, ForceKind::Charwise),
                ForceKind::Charwise
            ),
            SpanKind::Exclusive
        );
        assert_eq!(
            apply_force(
                apply_force(SpanKind::Inclusive, ForceKind::Charwise),
                ForceKind::Charwise
            ),
            SpanKind::Inclusive
        );
        assert_eq!(
            apply_force(SpanKind::Linewise, ForceKind::Charwise),
            SpanKind::Exclusive
        );
        assert_eq!(
            apply_force(SpanKind::Exclusive, ForceKind::Linewise),
            SpanKind::Linewise
        );

        let facts = sample_facts();
        let raw = RawSpan {
            start: 0,
            end: 9,
            kind: SpanKind::Exclusive,
            is_object: false,
        };
        let op = OpFlags {
            has_op: true,
            on_lines: false,
            is_delete: true,
            is_case_op: false,
        };
        let res = operated_span(raw, ForceKind::None, op, facts);
        assert_eq!(
            (res.start, res.end, res.linewise, res.end_adjusted),
            (0, 9, true, true)
        );

        let v = visual_span(
            5,
            2,
            VisualMode::Charwise,
            VisualFacts {
                buf_len: 10,
                first_line_start: 0,
                after_last_line: 10,
                at_line_end: false,
                at_buffer_end: false,
                next_line_start: 10,
                next_char_end: 6,
            },
        );
        assert_eq!(
            (v.start, v.end, v.linewise, v.inclusive),
            (2, 6, false, true)
        );

        assert_eq!(object_selection(4, 4, SpanKind::Exclusive, 3, 10), None);
        assert_eq!(
            object_selection(4, 8, SpanKind::Exclusive, 7, 10),
            Some(ObjectSpan {
                anchor: 4,
                head: 7,
                linewise: false,
            })
        );
    }
}
