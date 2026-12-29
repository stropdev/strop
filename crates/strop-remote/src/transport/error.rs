//! Internal job-level faults turned into [`strop_core::remote::RemoteError`]
//! once ssh's stderr and exit status are available.

pub use strop_core::remote::{RemoteError, RemoteFailureKind, RemoteStage};

/// The failure a job sees before diagnostics are attached. The
/// orchestrator turns it into a [`RemoteError`] with stderr, exit
/// status and the remote URI.
#[derive(Debug, Clone)]
pub(crate) struct Fault {
    stage: RemoteStage,
    kind: RemoteFailureKind,
    detail: String,
    /// Set when even handle cleanup failed: the physical connection is
    /// suspect and must be discarded, whatever the primary kind says.
    poison: bool,
}

impl Fault {
    pub(crate) fn new(
        stage: RemoteStage,
        kind: RemoteFailureKind,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            stage,
            kind,
            detail: detail.into(),
            poison: false,
        }
    }

    /// Session establishment failed; the orchestrator refines the kind
    /// once ssh's retained stderr is available.
    pub(crate) fn connect(detail: impl Into<String>) -> Self {
        Self::new(RemoteStage::Connect, RemoteFailureKind::Connect, detail)
    }

    pub(crate) fn cancelled(stage: RemoteStage) -> Self {
        Self::new(
            stage,
            RemoteFailureKind::Cancelled,
            "the read was cancelled",
        )
    }

    pub(crate) fn stopped(stage: RemoteStage) -> Self {
        Self::new(
            stage,
            RemoteFailureKind::Stopped,
            "the connection was closed (disconnected, or no file there is open)",
        )
    }

    pub(crate) fn deadline(stage: RemoteStage) -> Self {
        Self::new(
            stage,
            RemoteFailureKind::Deadline,
            "connection, transfer or close exceeded the total deadline",
        )
    }

    /// Mark the owning connection as unsafe to reuse.
    pub(crate) fn poisoned(mut self) -> Self {
        self.poison = true;
        self
    }

    /// Compose a primary fault with a failed cleanup exchange: keep the
    /// primary diagnosis, and mark the connection unsafe to reuse.
    pub(crate) fn with_cleanup(self, cleanup: Fault) -> Fault {
        Fault::new(
            self.stage,
            self.kind,
            format!(
                "{}; connection cleanup also failed: {}",
                self.detail, cleanup.detail
            ),
        )
        .poisoned()
    }

    /// The kind plus whether the connection must be discarded.
    pub(crate) fn disposition(&self) -> (RemoteFailureKind, bool) {
        (self.kind, self.poison)
    }

    /// Convert into a diagnosed [`RemoteError`] for `remote`.
    pub(crate) fn into_error(self, remote: &str) -> RemoteError {
        RemoteError::bare(self.stage, self.kind, self.detail).remote(remote)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refined(detail: &str, stderr: &str) -> RemoteFailureKind {
        let mut error = Fault::connect(detail)
            .into_error("ssh://host/file")
            .stderr(Some(stderr.to_owned()));
        error.refine_connect();
        error.kind()
    }

    #[test]
    fn host_key_refusal_is_trust() {
        assert_eq!(
            refined("", "Host key verification failed."),
            RemoteFailureKind::Trust
        );
    }

    #[test]
    fn batchmode_auth_failure_is_auth() {
        assert_eq!(
            refined("", "user@host: Permission denied (publickey)."),
            RemoteFailureKind::Auth
        );
    }

    #[test]
    fn missing_subsystem_is_named() {
        assert_eq!(
            refined("", "subsystem request failed on channel 0"),
            RemoteFailureKind::Subsystem
        );
    }

    #[test]
    fn network_failures_are_network() {
        assert_eq!(
            refined(
                "",
                "ssh: connect to host devbox port 22: Connection refused"
            ),
            RemoteFailureKind::Network
        );
    }

    #[test]
    fn unclassified_stays_connect() {
        assert_eq!(
            refined("hello message invalid", ""),
            RemoteFailureKind::Connect
        );
    }

    #[test]
    fn trust_outranks_auth_wording() {
        assert_eq!(
            refined("", "Host key verification failed.\nPermission denied."),
            RemoteFailureKind::Trust
        );
    }

    #[test]
    fn display_carries_context_without_invented_hint() {
        let error = Fault::new(
            RemoteStage::Transfer,
            RemoteFailureKind::ShortRead,
            "expected 10 bytes, received 4",
        )
        .into_error("ssh://devbox/var/log/app.log")
        .stderr(Some("killed".to_owned()))
        .exit(Some("signal: 9 (SIGKILL)".to_owned()));
        let text = error.to_string();
        assert!(text.contains("ssh://devbox/var/log/app.log"));
        assert!(text.contains("transfer"));
        assert!(text.contains("expected 10 bytes, received 4"));
        assert!(text.contains("ssh stderr: killed"));
        assert!(text.contains("ssh exit: signal: 9"));
        assert!(!text.contains("hint:"));
    }

    #[test]
    fn cancellation_is_identifiable() {
        let error = Fault::cancelled(RemoteStage::Transfer).into_error("ssh://h/f");
        assert!(error.is_cancellation());
    }
}
