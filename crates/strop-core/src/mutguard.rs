//! Mutation authority: who may apply a text mutation, who may save, and
//! when a confirmed save retires dirty state. `buffer/mutation.rs` and
//! `buffer/io.rs` call these decisions. The refusal order (readonly before
//! stale) is the error precedence callers observe.

/// The batch-admission decision as data; the guard sites map it onto
/// the typed `EditError` callers already see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditAdmission {
    /// Writable buffer and the caller's base is the live revision.
    Admitted,
    /// A readonly buffer refuses before any revision question.
    Readonly,
    /// The caller's base is not the live revision.
    Stale,
}

/// May this batch apply? `Buffer::admit_replacements` and
/// `Buffer::apply_replacements` consult this exact decision; the refusal
/// order (readonly before stale) is the error precedence callers
/// observe.
pub(crate) fn classify_edit(readonly: bool, base: u64, live: u64) -> EditAdmission {
    if readonly {
        EditAdmission::Readonly
    } else if base != live {
        EditAdmission::Stale
    } else {
        EditAdmission::Admitted
    }
}

/// Write authority alone, for the streaming edit leases where no base
/// revision is in play: a readonly buffer refuses before text moves.
pub(crate) fn writable(readonly: bool) -> bool {
    !readonly
}

/// May this save proceed? `:w!` is the explicit authority override; a
/// readonly buffer without it refuses before any path is resolved.
pub(crate) fn save_admitted(readonly: bool, force: bool) -> bool {
    !readonly || force
}

/// Does a confirmed save acknowledge the LIVE revision? Only then does
/// it retire dirty text; a receipt for an older snapshot leaves edits
/// made after that snapshot dirty (the retirement rule of 0056 AR04 §5
/// at the buffer clock).
pub(crate) fn save_ack_is_current(saved: u64, live: u64) -> bool {
    saved == live
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readonly_is_refused_before_staleness() {
        assert_eq!(classify_edit(true, 1, 1), EditAdmission::Readonly);
        assert_eq!(classify_edit(true, 1, 2), EditAdmission::Readonly);
        assert_eq!(classify_edit(false, 1, 2), EditAdmission::Stale);
        assert_eq!(classify_edit(false, 2, 1), EditAdmission::Stale);
        assert_eq!(classify_edit(false, 2, 2), EditAdmission::Admitted);
    }

    #[test]
    fn a_save_needs_write_authority_or_force() {
        assert!(writable(false));
        assert!(!writable(true));
        assert!(save_admitted(false, false));
        assert!(save_admitted(false, true));
        assert!(save_admitted(true, true));
        assert!(!save_admitted(true, false));
    }

    #[test]
    fn only_the_live_revision_is_acknowledged() {
        assert!(save_ack_is_current(5, 5));
        assert!(!save_ack_is_current(4, 5));
        assert!(!save_ack_is_current(5, 4));
    }
}
