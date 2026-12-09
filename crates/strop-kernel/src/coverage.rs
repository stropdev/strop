//! Candidate scheduling and completion of a policy-aware project query.
//! The host owns the authoritative walk, binds observations to non-reused
//! tokens, and keeps one ledger entry per required child and per eligible
//! path. These decisions inspect those observations, not a retained hit list.

/// Only current walk/policy or exact verification evidence can exclude a path.
/// An old negative is `Unknown`, not `Excluded`.
#[derive(Clone, Copy)]
pub enum Evidence {
    Unknown,
    Eligible,
    Excluded,
}

/// Declarations and cache hits are scheduling evidence, not walk policy.
#[derive(Clone, Copy)]
pub enum Hint {
    None,
    LikelyHit,
    Declared { project: u64, language: Option<u64> },
}

#[derive(Clone, Copy)]
pub enum Schedule {
    Skip,
    Examine,
    ExamineFirst,
}

pub fn schedule(evidence: Evidence, hint: Hint) -> Schedule {
    match evidence {
        Evidence::Excluded => Schedule::Skip,
        Evidence::Unknown | Evidence::Eligible => match hint {
            Hint::None => Schedule::Examine,
            Hint::LikelyHit | Hint::Declared { .. } => Schedule::ExamineFirst,
        },
    }
}

/// Scope names the root incarnation and folder. Policy names the complete
/// selection and provider policy (text does not require a semantic server).
#[derive(Clone, Copy)]
pub struct Query {
    pub scope: u64,
    pub policy: u64,
    pub generation: u64,
}

#[derive(Clone, Copy)]
pub enum Terminal {
    Running,
    Success,
    Truncated,
    Failed,
    Unsupported,
}

/// One obligation created by the walk, not one result row. Verification can
/// settle a path with zero rows; queuing it or starting its verifier cannot.
#[derive(Clone, Copy)]
pub enum PathWork {
    Queued,
    Verifying,
    Verified,
}

/// Minted only after the walk and per-path verifier have both finished.
pub struct Certificate {
    query: Query,
    project: Option<u64>,
}

/// `Partial(Unsupported)` is unavailable semantic coverage, not zero rows.
pub enum Settlement {
    Partial(Terminal),
    Complete(Certificate),
}

/// A required child exists independently of whether its worker has replied.
pub struct Child {
    pub project: u64,
    pub scan: Settlement,
}

fn all_verified(paths: &[PathWork]) -> bool {
    let mut k = 0;
    while k < paths.len() {
        if !matches!(paths[k], PathWork::Verified) {
            return false;
        }
        k += 1;
    }
    true
}

pub fn settle(
    query: Query,
    project: Option<u64>,
    exhausted: bool,
    terminal: Terminal,
    paths: &[PathWork],
) -> Settlement {
    if matches!(terminal, Terminal::Success) && exhausted && all_verified(paths) {
        Settlement::Complete(Certificate { query, project })
    } else {
        Settlement::Partial(terminal)
    }
}

fn same_project(required: Option<u64>, observed: Option<u64>) -> bool {
    match (required, observed) {
        (None, None) => true,
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn current(query: &Query, project: Option<u64>, report: &Settlement) -> bool {
    let Settlement::Complete(scan) = report else {
        return false;
    };
    query.scope == scan.query.scope
        && query.policy == scan.query.policy
        && query.generation == scan.query.generation
        && same_project(project, scan.project)
}

/// `children` comes from the required scope, *not* from the list of workers
/// which happened to deliver. The loose-path scan also witnesses exhaustion
/// of the authoritative workspace walk (including discovery of children).
pub fn workspace_complete(query: &Query, loose: &Settlement, children: &[Child]) -> bool {
    if !current(query, None, loose) {
        return false;
    }
    let mut k = 0;
    while k < children.len() {
        let child = &children[k];
        if !current(query, Some(child.project), &child.scan) {
            return false;
        }
        k += 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    const QUERY: Query = Query {
        scope: 1,
        policy: 2,
        generation: 3,
    };

    fn complete(project: Option<u64>) -> Settlement {
        settle(
            QUERY,
            project,
            true,
            Terminal::Success,
            &[PathWork::Verified],
        )
    }

    #[test]
    fn schedule_skips_excluded_and_puts_hinted_paths_first() {
        let declared = Hint::Declared {
            project: 1,
            language: None,
        };
        for hint in [Hint::None, Hint::LikelyHit, declared] {
            assert!(matches!(schedule(Evidence::Excluded, hint), Schedule::Skip));
        }
        for evidence in [Evidence::Unknown, Evidence::Eligible] {
            assert!(matches!(schedule(evidence, Hint::None), Schedule::Examine));
            for hint in [Hint::LikelyHit, declared] {
                assert!(matches!(schedule(evidence, hint), Schedule::ExamineFirst));
            }
        }
    }

    #[test]
    fn settle_completes_only_on_success_exhaustion_and_every_path_verified() {
        assert!(matches!(complete(None), Settlement::Complete(_)));
        let none = settle(QUERY, None, true, Terminal::Success, &[]);
        assert!(matches!(none, Settlement::Complete(_)));
        let all = [PathWork::Verified, PathWork::Verified];
        assert!(matches!(
            settle(QUERY, None, true, Terminal::Success, &all),
            Settlement::Complete(_)
        ));
        for unfinished in [PathWork::Queued, PathWork::Verifying] {
            for paths in [
                [unfinished, PathWork::Verified],
                [PathWork::Verified, unfinished],
            ] {
                assert!(matches!(
                    settle(QUERY, None, true, Terminal::Success, &paths),
                    Settlement::Partial(Terminal::Success)
                ));
            }
        }
        assert!(matches!(
            settle(QUERY, None, false, Terminal::Success, &all),
            Settlement::Partial(Terminal::Success)
        ));
        let report = |terminal| settle(QUERY, None, true, terminal, &all);
        assert!(matches!(
            report(Terminal::Running),
            Settlement::Partial(Terminal::Running)
        ));
        assert!(matches!(
            report(Terminal::Truncated),
            Settlement::Partial(Terminal::Truncated)
        ));
        assert!(matches!(
            report(Terminal::Failed),
            Settlement::Partial(Terminal::Failed)
        ));
        assert!(matches!(
            report(Terminal::Unsupported),
            Settlement::Partial(Terminal::Unsupported)
        ));
    }

    #[test]
    fn a_settlement_remembers_its_query_and_project() {
        let Settlement::Complete(c) = complete(Some(9)) else {
            panic!("expected a complete settlement");
        };
        assert_eq!(c.project, Some(9));
        assert_eq!(c.query.scope, QUERY.scope);
        assert_eq!(c.query.policy, QUERY.policy);
        assert_eq!(c.query.generation, QUERY.generation);
    }

    #[test]
    fn same_project_requires_both_absent_or_both_equal() {
        assert!(same_project(None, None));
        assert!(same_project(Some(0), Some(0)));
        assert!(same_project(Some(5), Some(5)));
        assert!(!same_project(Some(5), Some(6)));
        assert!(!same_project(Some(5), None));
        assert!(!same_project(None, Some(5)));
        assert!(!same_project(None, Some(0)));
    }

    #[test]
    fn current_needs_a_complete_report_matching_every_query_field_and_project() {
        assert!(current(&QUERY, None, &complete(None)));
        assert!(current(&QUERY, Some(4), &complete(Some(4))));
        assert!(!current(&QUERY, Some(4), &complete(Some(5))));
        assert!(!current(&QUERY, Some(4), &complete(None)));
        assert!(!current(&QUERY, None, &complete(Some(4))));
        let partial = Settlement::Partial(Terminal::Success);
        assert!(!current(&QUERY, None, &partial));
        let others = [
            Query { scope: 9, ..QUERY },
            Query { policy: 9, ..QUERY },
            Query {
                generation: 9,
                ..QUERY
            },
        ];
        for query in &others {
            assert!(!current(query, None, &complete(None)));
        }
    }

    fn child(project: u64, scan: Settlement) -> Child {
        Child { project, scan }
    }

    #[test]
    fn workspace_is_complete_only_when_the_loose_scan_and_every_child_are_current() {
        assert!(workspace_complete(&QUERY, &complete(None), &[]));
        let both = [child(1, complete(Some(1))), child(2, complete(Some(2)))];
        assert!(workspace_complete(&QUERY, &complete(None), &both));
        // The loose scan is for no project, and must itself be complete and current.
        assert!(!workspace_complete(&QUERY, &complete(Some(1)), &[]));
        let partial = Settlement::Partial(Terminal::Truncated);
        assert!(!workspace_complete(&QUERY, &partial, &[]));
        // A missing, partial or stale child (first or last) denies completeness.
        let partial_first = [child(1, partial), child(2, complete(Some(2)))];
        assert!(!workspace_complete(&QUERY, &complete(None), &partial_first));
        let stale_last = [
            child(1, complete(Some(1))),
            child(
                2,
                settle(
                    Query {
                        generation: 0,
                        ..QUERY
                    },
                    Some(2),
                    true,
                    Terminal::Success,
                    &[],
                ),
            ),
        ];
        assert!(!workspace_complete(&QUERY, &complete(None), &stale_last));
        let wrong_project = vec![child(3, complete(Some(4)))];
        assert!(!workspace_complete(&QUERY, &complete(None), &wrong_project));
    }
}
