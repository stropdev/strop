//! Editor privacy policy wrapper over [`crate::world::privacy`].

use super::Editor;
pub(crate) use crate::world::privacy::{
    classify, persistence_admitted, target_of, EffectFamily, EffectPolicy, EffectTarget,
};

impl Editor {
    /// The live policy snapshot a classification consults: the trace
    /// content opt-in actually in force, the terminal capture flag and
    /// the session's remote-persistence consent.
    pub(crate) fn effect_policy(&self) -> EffectPolicy {
        self.world.effect_policy(
            &*self.scheduler.trace_sink,
            self.files.recovery.consent_remote,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use strop_core::trace::ContentPolicy;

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
                    // Hard rules, independent of any opt-in or target.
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

    /// 0057 VF15: defaults withhold — no grant can be manufactured by a
    /// missing field, a default value or a replay. The classifier's own
    /// defaults must class every family × target as metadata-only, and
    /// persistence admits local drafts only.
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
