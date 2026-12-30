//! Local SSH host-candidate enumeration (0036 "Completion and homes").
//!
//! Completion is a read of candidate data and nothing else: explicit
//! ssh_config files (with bounded `Include` expansion), explicit
//! known_hosts files, and caller-supplied history endpoints. Nothing
//! here runs `ssh` — `ssh -G` stays a resolver for an already chosen
//! host (0033), `Match exec` commands never run merely because
//! completion asked, and no connection or authentication is attempted.
//! All inputs are explicit paths: this module never reads ambient
//! state, so enumeration is pure, bounded and testable against fixture
//! directories. A candidate endpoint's admissibility is delegated to
//! the one address grammar (`RemoteEndpoint::parse`); no second notion of
//! a valid host exists here. `HostName` values are deliberately not
//! candidates: users type aliases, and resolving an alias is OpenSSH's
//! job at open time — never enumeration's.

use std::collections::HashSet;
use std::io::Read;
use std::num::NonZeroU16;
use std::path::{Path, PathBuf};

pub use strop_core::remote::{
    CandidateOrigin, HostCandidate, HostEnumeration, HostSources, RejectedHost,
};
use strop_core::workspace::RemoteEndpoint;
use strop_host::cap::LocalFs;

#[cfg(test)]
mod tests;

/// Bounds that keep one Tab cheap against pathological configs.
/// Every bound hit is a note, never a silent truncation.
const MAX_INCLUDE_DEPTH: usize = 16;
const MAX_CONFIG_FILES: usize = 128;
const MAX_FILE_BYTES: u64 = 1 << 20;
const MAX_TOTAL_CONFIG_BYTES: usize = 4 << 20;
const MAX_GLOB_MATCHES: usize = 256;
const MAX_CANDIDATES: usize = 1000;
const MAX_REJECTED: usize = 32;
const MAX_NOTES: usize = 16;

/// Shared state of one enumeration walk.
struct Walk<'a> {
    files: LocalFs,
    candidates: Vec<HostCandidate>,
    rejected: Vec<RejectedHost>,
    rejected_count: usize,
    notes: Vec<String>,
    sources: &'a HostSources,
    seen_files: HashSet<PathBuf>,
    seen_tokens: HashSet<String>,
    files_read: usize,
    bytes_read: usize,
    capped: bool,
    depth_noted: bool,
    budget_noted: bool,
}

impl Walk<'_> {
    fn note(&mut self, message: String) {
        if self.notes.len() < MAX_NOTES {
            self.notes.push(message);
        }
    }

    fn reject(&mut self, entry: &str, source: Option<&Path>, reason: String) {
        self.rejected_count = self.rejected_count.saturating_add(1);
        if self.rejected.len() < MAX_REJECTED {
            self.rejected.push(RejectedHost {
                entry: entry.to_owned(),
                source: source.map(|path| path.display().to_string()),
                reason,
            });
        }
    }
}

/// Enumerate host candidates from explicit local data. Pure and
/// bounded: reads only the given files, spawns nothing, authenticates
/// nothing. History candidates are admitted first (the endpoints the
/// user actually opens), then config files in order, then known_hosts.
pub fn enumerate_hosts(
    files: LocalFs,
    sources: &HostSources,
    history: &[HostCandidate],
) -> HostEnumeration {
    let mut walk = Walk {
        files,
        candidates: Vec::new(),
        rejected: Vec::new(),
        rejected_count: 0,
        notes: Vec::new(),
        sources,
        seen_files: HashSet::new(),
        seen_tokens: HashSet::new(),
        files_read: 0,
        bytes_read: 0,
        capped: false,
        depth_noted: false,
        budget_noted: false,
    };
    for candidate in history {
        admit(&mut walk, candidate.clone(), None);
    }
    for path in sources.config() {
        parse_config(&mut walk, path, 0);
    }
    for path in sources.known_hosts() {
        parse_known_hosts(&mut walk, path);
    }
    if walk.rejected_count > 0 {
        walk.note(format!(
            "{} host names are not valid endpoints and were skipped",
            walk.rejected_count
        ));
    }
    HostEnumeration::from_parts(
        walk.candidates,
        walk.rejected,
        walk.rejected_count,
        walk.notes,
    )
}

/// Admit one candidate: deduplicated by token, validated by the
/// address grammar, capped in total.
fn admit(walk: &mut Walk, candidate: HostCandidate, source: Option<&Path>) -> Option<usize> {
    if let Err(reason) = candidate.validate() {
        walk.reject(&candidate.token(), source, reason);
        return None;
    }
    let token = candidate.token();
    if !walk.seen_tokens.insert(token) {
        return None;
    }
    if walk.candidates.len() >= MAX_CANDIDATES {
        if !walk.capped {
            walk.capped = true;
            walk.note(format!("candidate list capped at {MAX_CANDIDATES}"));
        }
        return None;
    }
    walk.candidates.push(candidate);
    Some(walk.candidates.len() - 1)
}
/// Read one file, bounded; a missing file is silence, anything else is
/// a note. Returns None when the file contributes nothing.
fn read_bounded(walk: &mut Walk, path: &Path) -> Option<String> {
    let file = match walk.files.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
        Err(error) => {
            walk.note(format!("{}: {error}", path.display()));
            return None;
        }
    };
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes) {
        walk.note(format!("{}: {error}", path.display()));
        return None;
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        walk.note(format!(
            "{} larger than {} bytes; truncated",
            path.display(),
            MAX_FILE_BYTES
        ));
        bytes.truncate(MAX_FILE_BYTES as usize);
    }
    match String::from_utf8(bytes) {
        Ok(text) => {
            walk.bytes_read = walk.bytes_read.saturating_add(text.len());
            Some(text)
        }
        Err(_) => {
            walk.note(format!("{}: not UTF-8; skipped", path.display()));
            None
        }
    }
}

/// Parse one ssh_config file, following `Include` directives inline
/// (depth-first like OpenSSH) with cycle and budget guards.
fn parse_config(walk: &mut Walk, path: &Path, depth: usize) {
    if depth >= MAX_INCLUDE_DEPTH {
        if !walk.depth_noted {
            walk.depth_noted = true;
            walk.note(format!("Include deeper than {MAX_INCLUDE_DEPTH} skipped"));
        }
        return;
    }
    if walk.files_read >= MAX_CONFIG_FILES {
        walk.note("config file limit reached; further includes skipped".into());
        return;
    }
    if walk.bytes_read >= MAX_TOTAL_CONFIG_BYTES {
        if !walk.budget_noted {
            walk.budget_noted = true;
            walk.note(format!(
                "config budget of {MAX_TOTAL_CONFIG_BYTES} bytes reached; further files skipped"
            ));
        }
        return;
    }
    let identity = walk
        .files
        .canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf());
    if !walk.seen_files.insert(identity) {
        if depth > 0 {
            walk.note(format!("Include cycle skipped: {}", path.display()));
        }
        return;
    }
    let Some(text) = read_bounded(walk, path) else {
        return;
    };
    walk.files_read += 1;
    parse_config_text(walk, &text, path, depth);
}

/// Line-oriented ssh_config reading. Only `Host` contributes names;
/// `User`/`Port` qualify the open `Host` block (or the file's global
/// defaults before the first `Host`/`Match`); `Match` opens a
/// conditional block whose commands are never evaluated; `Include` is
/// expanded inline. An `Include` resets the includer's block context —
/// an approximation of OpenSSH's fully-ordered merge, documented here:
/// resolving the final configuration remains `ssh -G`'s job at open
/// time, never enumeration's.
fn parse_config_text(walk: &mut Walk, text: &str, source: &Path, depth: usize) {
    let mut file = ConfigFile::default();
    for line in text.lines() {
        let tokens = tokenize(line);
        let Some(keyword) = tokens.first().map(|token| token.to_ascii_lowercase()) else {
            continue;
        };
        match (keyword.as_str(), tokens.get(1)) {
            ("host", _) => file.host(walk, &tokens[1..], source),
            ("match", _) => {
                file.in_block = true;
                file.open_block.clear();
            }
            ("user", Some(value)) => file.user(walk, value, source),
            ("port", Some(value)) => file.port(walk, value),
            ("include", _) => {
                for argument in &tokens[1..] {
                    for path in expand_include(walk, argument) {
                        parse_config(walk, &path, depth + 1);
                    }
                }
                file.open_block.clear();
            }
            _ => {}
        }
    }
    file.apply_defaults(walk);
}

/// One file's block context. Candidates are indices into the walk's list.
#[derive(Default)]
struct ConfigFile {
    /// The defaults before the first `Host`/`Match`.
    user: Option<String>,
    port: Option<NonZeroU16>,
    in_block: bool,
    open_block: Vec<usize>,
    candidates: Vec<usize>,
}

impl ConfigFile {
    fn host(&mut self, walk: &mut Walk, patterns: &[String], source: &Path) {
        self.in_block = true;
        self.open_block.clear();
        for pattern in patterns {
            // Patterns and negations are match rules, not names
            // a user can type; literal aliases only.
            if pattern.contains(['*', '?', '!']) {
                continue;
            }
            let candidate =
                HostCandidate::new(pattern.clone(), None, None, CandidateOrigin::Config);
            if let Some(index) = admit(walk, candidate, Some(source)) {
                self.open_block.push(index);
                self.candidates.push(index);
            }
        }
    }

    fn user(&mut self, walk: &mut Walk, value: &str, source: &Path) {
        if let Err(error) = RemoteEndpoint::parse(&format!("ssh://{value}@example")) {
            walk.reject(value, Some(source), error.to_string());
            return;
        }
        if !self.in_block {
            self.user.get_or_insert_with(|| value.to_owned());
        }
        for &index in &self.open_block {
            walk.candidates[index].set_user_if_unset(value);
        }
    }

    fn port(&mut self, walk: &mut Walk, value: &str) {
        let Some(port) = parse_port(value) else {
            walk.note(format!("port {value}: not a port; ignored"));
            return;
        };
        if !self.in_block {
            self.port.get_or_insert(port);
        }
        for &index in &self.open_block {
            walk.candidates[index].set_port_if_unset(port);
        }
    }

    /// File-level defaults qualify this file's candidates that lack a
    /// block-level value.
    fn apply_defaults(self, walk: &mut Walk) {
        for index in self.candidates {
            let candidate = &mut walk.candidates[index];
            if let Some(user) = &self.user {
                candidate.set_user_if_unset(user);
            }
            if let Some(port) = self.port {
                candidate.set_port_if_unset(port);
            }
        }
    }
}

fn parse_port(value: &str) -> Option<NonZeroU16> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse::<u16>().ok().and_then(NonZeroU16::new)
}

/// Resolve one `Include` argument to concrete files: absolute paths
/// pass through; relative paths resolve against the include base
/// (ssh_config(5) uses `~/.ssh`); glob wildcards (`*` and `?`, one
/// directory — OpenSSH's cross-component globs are not completion
/// data) expand sorted and bounded. Without a base, relative includes
/// are skipped with a note.
fn expand_include(walk: &mut Walk, argument: &str) -> Vec<PathBuf> {
    let literal = Path::new(argument);
    let resolved = if literal.is_absolute() {
        literal.to_path_buf()
    } else {
        match walk.sources.include_base() {
            Some(base) => base.join(literal),
            None => {
                walk.note(format!(
                    "Include {argument}: relative without an include base; skipped"
                ));
                return Vec::new();
            }
        }
    };
    if !argument.contains(['*', '?']) {
        return vec![resolved];
    }
    glob_expand(walk, &resolved)
}

/// Expand a glob with `*` and `?` over one directory, sorted, bounded.
fn glob_expand(walk: &mut Walk, pattern: &Path) -> Vec<PathBuf> {
    let text = pattern.to_string_lossy().into_owned();
    let Some(wildcard) = text.find(['*', '?']) else {
        return vec![pattern.to_path_buf()];
    };
    let split = text[..wildcard].rfind('/').map_or(0, |at| at + 1);
    let directory = match walk.files.canonicalize(Path::new(&text[..split])) {
        Ok(absolute) => absolute,
        Err(_) => return Vec::new(),
    };
    let pattern = directory
        .join(&text[split..])
        .to_string_lossy()
        .into_owned();
    let entries = match walk.files.read_dir(&directory) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let mut matches = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if glob_match(&pattern, &path.to_string_lossy()) {
            matches.push(path);
            if matches.len() > MAX_GLOB_MATCHES {
                walk.note(format!(
                    "Include glob matched more than {MAX_GLOB_MATCHES} files; truncated"
                ));
                break;
            }
        }
    }
    matches.sort();
    matches
}

/// Anchored glob match with `*` and `?` (ssh wildcards minus character
/// classes, which no completion source relies on).
fn glob_match(pattern: &str, text: &str) -> bool {
    fn inner(pattern: &[u8], text: &[u8]) -> bool {
        match (pattern.first(), text.first()) {
            (None, None) => true,
            (Some(b'*'), _) => {
                inner(&pattern[1..], text) || (!text.is_empty() && inner(pattern, &text[1..]))
            }
            (Some(b'?'), Some(_)) => inner(&pattern[1..], &text[1..]),
            (Some(expected), Some(actual)) if expected == actual => {
                inner(&pattern[1..], &text[1..])
            }
            _ => false,
        }
    }
    inner(pattern.as_bytes(), text.as_bytes())
}

/// ssh_config tokenization: whitespace-separated, single- or
/// double-quoted tokens, `#` starts a comment only before the first
/// token of a line.
fn tokenize(line: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for character in line.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => current.push(character),
            None => match character {
                '#' if current.is_empty() && tokens.is_empty() => break,
                '"' | '\'' if current.is_empty() => quote = Some(character),
                character if character.is_whitespace() => {
                    if !current.is_empty() {
                        tokens.push(std::mem::take(&mut current));
                    }
                }
                character => current.push(character),
            },
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Parse one known_hosts file. Literal hosts become candidates
/// (`[host]:port` carries its port); hashed entries cannot be reversed
/// and are counted in a note; markers, negations and wildcard patterns
/// are not connect targets.
fn parse_known_hosts(walk: &mut Walk, path: &Path) {
    let Some(text) = read_bounded(walk, path) else {
        return;
    };
    let mut hashed = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with('@') {
            continue;
        }
        let Some(patterns) = line.split_whitespace().next() else {
            continue;
        };
        for pattern in patterns.split(',') {
            if pattern.is_empty() {
                continue;
            }
            if pattern.starts_with('|') {
                hashed += 1;
                continue;
            }
            if pattern.starts_with('!') || pattern.contains(['*', '?']) {
                continue;
            }
            let Some((host, port)) = split_known_host(pattern) else {
                continue;
            };
            let candidate = HostCandidate::new(host, None, port, CandidateOrigin::KnownHosts);
            admit(walk, candidate, Some(path));
        }
    }
    if hashed > 0 {
        walk.note(format!(
            "{hashed} hashed known_hosts entries cannot be completed"
        ));
    }
}

/// Split one known_hosts pattern: `[host]:port`, `[host]` or `host`.
fn split_known_host(pattern: &str) -> Option<(String, Option<NonZeroU16>)> {
    if let Some(bracketed) = pattern.strip_prefix('[') {
        let (host, tail) = bracketed.split_once(']')?;
        let port = match tail.strip_prefix(':') {
            Some(digits) => Some(parse_port(digits)?),
            None if tail.is_empty() => None,
            None => return None,
        };
        return Some((host.to_owned(), port));
    }
    Some((pattern.to_owned(), None))
}
