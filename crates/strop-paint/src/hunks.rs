//! The gutter's change marks as plain data: what the presentation paints
//! beside a buffer line. The engine derives them from its git hunks, so
//! this crate depends on no service crate.

/// What a gutter sign says about a buffer line (the engine decides it per
/// change run, never per hunk).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    /// Buffer line was added (its run has no deletions).
    Add,
    /// Buffer line replaces deleted lines (its run has both).
    Change,
    /// Buffer line sits right below a deletion. The line may be one past
    /// the last row (deletion at the end); the gutter clamps it onto a
    /// content row.
    DeleteAfter,
}
