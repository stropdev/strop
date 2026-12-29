//! One target-aware privacy classifier for host effects (0056 AR08).
//!
//! Explicitly native-free: classification is a pure function of typed
//! inputs — no environment, filesystem, process or network access, no
//! wall clock — so live and replay classify identically, and consulting
//! the classifier can never grant authority.

use strop_core::trace::ContentPolicy;

use crate::world::document::DocumentSource;

/// The host-effect families whose records cross a capture or
/// persistence boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectFamily {
    /// System clipboard reads/writes.
    Clipboard,
    /// Process launch: shell/pipe commands, language servers.
    Process,
    /// Source mutation: checked saves and projected edits.
    Mutation,
    /// Draft/session persistence to private state storage.
    Persistence,
    /// Observation: keys/paste, frames, cell/view exports, listings.
    Observation,
}

impl EffectFamily {
    pub(crate) const ALL: [EffectFamily; 5] = [
        EffectFamily::Clipboard,
        EffectFamily::Process,
        EffectFamily::Mutation,
        EffectFamily::Persistence,
        EffectFamily::Observation,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            EffectFamily::Clipboard => "clipboard",
            EffectFamily::Process => "process",
            EffectFamily::Mutation => "mutation",
            EffectFamily::Persistence => "persistence",
            EffectFamily::Observation => "observation",
        }
    }
}

/// Where an effect lands: the local host or an SSH endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EffectTarget {
    Local,
    Ssh,
}

impl EffectTarget {
    pub(crate) fn label(self) -> &'static str {
        match self {
            EffectTarget::Local => "local",
            EffectTarget::Ssh => "ssh",
        }
    }
}

/// The explicit grants a classification consults. Defaults withhold.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EffectPolicy {
    /// `--log-content`: full diagnostic/forensic content capture.
    pub content: ContentPolicy,
    /// `:recover consent remote` (AR04): remote drafts may persist.
    pub remote_consent: bool,
}

/// One family's classification under a policy at a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EffectClass {
    /// What records may retain. `Metadata` names the effect and its
    /// sizes/outcomes without content; it never fabricates an empty
    /// equivalent view.
    pub capture: ContentPolicy,
    /// Why — a stable, specific reason, never a generic label.
    pub reason: &'static str,
}

/// The one capture decision table.
pub(crate) fn classify(
    policy: &EffectPolicy,
    family: EffectFamily,
    target: EffectTarget,
) -> EffectClass {
    let _ = target;
    match family {
        EffectFamily::Clipboard => EffectClass {
            capture: ContentPolicy::Metadata,
            reason: "clipboard payloads never enter diagnostic records — byte counts and outcomes only",
        },
        EffectFamily::Process => EffectClass {
            capture: policy.content,
            reason: "command lines and environment record under the content opt-in",
        },
        EffectFamily::Mutation => EffectClass {
            capture: policy.content,
            reason: "edit content records under the content opt-in; paths, bytes and revisions always",
        },
        EffectFamily::Persistence => EffectClass {
            capture: ContentPolicy::Metadata,
            reason: "draft content persists only to the private state store; records carry cohorts, counts and bytes",
        },
        EffectFamily::Observation => EffectClass {
            capture: policy.content,
            reason: "frames, keys/paste and view exports follow the content opt-in; terminal output additionally requires the terminal capture opt-in (0055)",
        },
    }
}

/// Persistence admission — the target-aware half (AR04 §5, AR08).
pub(crate) fn persistence_admitted(policy: &EffectPolicy, target: EffectTarget) -> bool {
    match target {
        EffectTarget::Local => true,
        EffectTarget::Ssh => policy.remote_consent,
    }
}

/// The current document's effect target, from its typed source.
pub(crate) fn target_of(source: &DocumentSource) -> EffectTarget {
    match source {
        DocumentSource::Remote(_) => EffectTarget::Ssh,
        _ => EffectTarget::Local,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAMILIES: [EffectFamily; 5] = EffectFamily::ALL;
    const TARGETS: [EffectTarget; 2] = [EffectTarget::Local, EffectTarget::Ssh];

    fn policy(content: ContentPolicy) -> EffectPolicy {
        EffectPolicy {
            content,
            remote_consent: false,
        }
    }

    #[test]
    fn decisions_pinned_per_family_and_target() {
        for family in FAMILIES {
            for target in TARGETS {
                let metadata = classify(&policy(ContentPolicy::Metadata), family, target);
                let full = classify(&policy(ContentPolicy::Full), family, target);
                assert_eq!(
                    metadata.capture,
                    ContentPolicy::Metadata,
                    "{family:?} × {target:?} must withhold content under the default policy"
                );
                let expected_full = match family {
                    EffectFamily::Clipboard | EffectFamily::Persistence => ContentPolicy::Metadata,
                    EffectFamily::Process | EffectFamily::Mutation | EffectFamily::Observation => {
                        ContentPolicy::Full
                    }
                };
                assert_eq!(
                    full.capture, expected_full,
                    "{family:?} × {target:?} under full opt-in"
                );
                assert!(
                    !metadata.reason.is_empty() && !full.reason.is_empty(),
                    "every decision carries its own reason"
                );
            }
        }
    }

    #[test]
    fn persistence_admission_is_target_aware() {
        let no_consent = policy(ContentPolicy::Metadata);
        let consent = EffectPolicy {
            remote_consent: true,
            ..no_consent
        };
        assert!(persistence_admitted(&no_consent, EffectTarget::Local));
        assert!(!persistence_admitted(&no_consent, EffectTarget::Ssh));
        assert!(persistence_admitted(&consent, EffectTarget::Ssh));
    }

    #[test]
    fn default_policy_withholds_everything() {
        let policy = EffectPolicy::default();
        assert_eq!(policy.content, ContentPolicy::Metadata);
        assert!(!policy.remote_consent);
        for family in FAMILIES {
            for target in TARGETS {
                assert_eq!(
                    classify(&policy, family, target).capture,
                    ContentPolicy::Metadata,
                    "{family:?} × {target:?} must withhold content by default"
                );
            }
        }
        assert!(persistence_admitted(&policy, EffectTarget::Local));
        assert!(!persistence_admitted(&policy, EffectTarget::Ssh));
    }
}
