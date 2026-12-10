//! Search publication decisions (0063 §6.6): a generation-tagged job
//! publishes only for the live generation, a row extracted against one
//! source revision is accepted only while the source is still at that
//! revision, and warm attaches stay strictly below their bound.

/// Publish a generation-tagged delivery? Callers pair the generation
/// the job was armed with against the generation the surface currently
/// owns; anything else is a retired query's late reply.
pub fn generation_is_live(job_gen: u64, live_gen: u64) -> bool {
    job_gen == live_gen
}

/// Accept a row extracted at `extracted_rev` while the source is
/// observed at `observed_rev`? A moved source is never consumed
/// knowingly.
pub fn revision_is_current(extracted_rev: u64, observed_rev: u64) -> bool {
    extracted_rev == observed_rev
}

/// May one more warm attach start? A slot is free strictly below the
/// limit, so taking it keeps the flight within the bound.
pub fn warm_slot_free(in_flight: usize, limit: usize) -> bool {
    in_flight < limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_live_generation_publishes() {
        assert!(generation_is_live(3, 3));
        assert!(!generation_is_live(2, 3));
        assert!(!generation_is_live(4, 3));
    }

    #[test]
    fn a_row_is_current_only_at_its_own_revision() {
        assert!(revision_is_current(5, 5));
        assert!(!revision_is_current(4, 5));
        assert!(!revision_is_current(6, 5));
    }

    #[test]
    fn a_warm_slot_is_free_strictly_below_the_limit() {
        assert!(warm_slot_free(0, 1));
        assert!(warm_slot_free(2, 3));
        assert!(!warm_slot_free(3, 3));
        assert!(!warm_slot_free(4, 3));
        assert!(!warm_slot_free(0, 0));
    }
}
