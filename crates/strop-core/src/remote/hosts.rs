//! Pure SSH host-candidate data and prefix matching (0036).
//! Reading `~/.ssh/config` and `known_hosts` happens in `strop-remote::hosts`.
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

use crate::workspace::RemoteEndpoint;

/// Where a candidate came from — shown so users can tell config data
/// from hosts they actually connected to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CandidateOrigin {
    Config,
    KnownHosts,
    History,
}

/// One completion candidate: the endpoint local data knows about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCandidate {
    host: String,
    user: Option<String>,
    port: Option<NonZeroU16>,
    origin: CandidateOrigin,
}

impl HostCandidate {
    pub fn new(
        host: String,
        user: Option<String>,
        port: Option<NonZeroU16>,
        origin: CandidateOrigin,
    ) -> Self {
        Self {
            host,
            user,
            port,
            origin,
        }
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    pub fn port(&self) -> Option<NonZeroU16> {
        self.port
    }

    pub fn set_user_if_unset(&mut self, user: &str) {
        if self.user.is_none() {
            self.user = Some(user.to_owned());
        }
    }

    pub fn set_port_if_unset(&mut self, port: NonZeroU16) {
        if self.port.is_none() {
            self.port = Some(port);
        }
    }

    pub fn origin(&self) -> CandidateOrigin {
        self.origin
    }

    pub fn token(&self) -> String {
        let mut out = self.host_port_token();
        if let Some(user) = &self.user {
            out.insert_str(0, &format!("{user}@"));
        }
        out
    }

    fn host_port_token(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::with_capacity(self.host.len() + 8);
        if self.host.contains(':') {
            out.push('[');
            out.push_str(&self.host);
            out.push(']');
        } else {
            out.push_str(&self.host);
        }
        if let Some(port) = self.port {
            let _ = write!(out, ":{port}");
        }
        out
    }

    pub fn validate(&self) -> Result<RemoteEndpoint, String> {
        if self.host.starts_with('.') {
            return Err("host starts with `.` (not a remote destination)".into());
        }
        RemoteEndpoint::parse(&format!("ssh://{}", self.token())).map_err(|error| error.to_string())
    }

    pub fn admissible(&self) -> bool {
        self.validate().is_ok()
    }

    pub fn matches_typed(&self, typed: &str) -> Option<String> {
        if let Some((typed_user, typed_rest)) = typed.split_once('@') {
            if !self.host.starts_with(host_prefix_of(typed_rest)) {
                return None;
            }
            let mut token = format!("{typed_user}@");
            token.push_str(&self.host_port_token());
            return Some(token);
        }
        if !self.host.starts_with(host_prefix_of(typed)) {
            return None;
        }
        if typed.contains(':') {
            let bare = self.host_port_token();
            return bare.starts_with(typed).then(|| self.token());
        }
        Some(self.token())
    }
}

fn host_prefix_of(typed: &str) -> &str {
    match typed.rsplit_once(':') {
        Some((host, digits))
            if !digits.is_empty()
                && digits.bytes().all(|b| b.is_ascii_digit())
                && !host.contains(':')
                && !host.is_empty() =>
        {
            host
        }
        _ => typed,
    }
}

/// Explicit enumeration inputs. Pure data — nothing is read here.
#[derive(Debug, Clone, Default)]
pub struct HostSources {
    config: Vec<PathBuf>,
    known_hosts: Vec<PathBuf>,
    include_base: Option<PathBuf>,
}

impl HostSources {
    pub fn push_config(&mut self, path: PathBuf) -> &mut Self {
        self.config.push(path);
        self
    }

    pub fn push_known_hosts(&mut self, path: PathBuf) -> &mut Self {
        self.known_hosts.push(path);
        self
    }

    pub fn set_include_base(&mut self, base: PathBuf) -> &mut Self {
        self.include_base = Some(base);
        self
    }

    pub fn config(&self) -> &[PathBuf] {
        &self.config
    }

    pub fn known_hosts(&self) -> &[PathBuf] {
        &self.known_hosts
    }

    pub fn include_base(&self) -> Option<&Path> {
        self.include_base.as_deref()
    }

    pub fn discover(home: Option<&Path>) -> Self {
        let mut sources = Self::default();
        if let Some(home) = home {
            let ssh = home.join(".ssh");
            sources.config.push(ssh.join("config"));
            sources.known_hosts.push(ssh.join("known_hosts"));
            sources.include_base = Some(ssh);
        }
        sources.config.push(PathBuf::from("/etc/ssh/ssh_config"));
        sources
            .known_hosts
            .push(PathBuf::from("/etc/ssh/ssh_known_hosts"));
        sources
    }
}

/// One SSH config or `known_hosts` entry not admitted as a connectable endpoint.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RejectedHost {
    pub entry: String,
    pub source: Option<String>,
    pub reason: String,
}

/// Everything host enumeration found.
#[derive(Debug, Clone, Default)]
pub struct HostEnumeration {
    candidates: Vec<HostCandidate>,
    rejected: Vec<RejectedHost>,
    rejected_count: usize,
    notes: Vec<String>,
}

impl HostEnumeration {
    pub fn from_parts(
        candidates: Vec<HostCandidate>,
        rejected: Vec<RejectedHost>,
        rejected_count: usize,
        notes: Vec<String>,
    ) -> Self {
        Self {
            candidates,
            rejected,
            rejected_count,
            notes,
        }
    }

    pub fn candidates(&self) -> &[HostCandidate] {
        &self.candidates
    }

    pub fn rejected(&self) -> &[RejectedHost] {
        &self.rejected
    }

    pub fn rejected_count(&self) -> usize {
        self.rejected_count
    }

    pub fn results(&self) -> Vec<Result<&HostCandidate, &RejectedHost>> {
        self.candidates
            .iter()
            .map(Ok)
            .chain(self.rejected.iter().map(Err))
            .collect()
    }

    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    pub fn complete(&self, typed: &str) -> Vec<String> {
        let mut tokens: Vec<String> = self
            .candidates
            .iter()
            .filter_map(|candidate| candidate.matches_typed(typed))
            .collect();
        tokens.sort();
        tokens.dedup();
        tokens
    }
}
