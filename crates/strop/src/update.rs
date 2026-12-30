//! `strop update` — self-update for tarball installs (0056 AR11/AR12):
//! channel identity from a private installation receipt (never path
//! substrings), latest-release resolution through the generated release
//! catalog, mandatory sha256 verification, staged write + atomic rename
//! over self. Downloads and extraction are done by the system `curl` and
//! `tar` (so strop carries no TLS stack of its own); the checksum is
//! verified here with sha2, and extraction is constrained to the release
//! archive's single-binary layout, checked before anything is unpacked.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use strop_server::{unix_seconds, HostCaps, LocalFs, Programs};

use sha2::{Digest, Sha256};

const CONNECT_TIMEOUT_SECONDS: &str = "10";
const REQUEST_TIMEOUT_SECONDS: &str = "120";
const MAX_CATALOG_BYTES: u64 = 1024 * 1024;
const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

/// Private installation receipt written next to the binary by install.sh
/// and refreshed by every successful self-update. Channel identity comes
/// from this receipt alone; a missing or malformed receipt is an honest
/// unknown, never a guess (pre-receipt installs land there).
const RECEIPT_NAME: &str = ".strop-install.json";

/// The catalog is generated from build outputs by the local release entrypoint
/// and attached to every GitHub release, so this URL always serves the catalog
/// of the latest release.
const CATALOG_URL: &str = "https://github.com/stropdev/strop/releases/latest/download/catalog.json";

/// Where to install by hand when the catalog is not one this client reads.
const RELEASES_URL: &str = "https://github.com/stropdev/strop/releases";

/// The catalog identity this client understands; anything else is refused
/// rather than misread.
const CATALOG_PRODUCT: &str = "strop";
const CATALOG_SCHEMA: u64 = 1;

/// How this binary was installed — decides the upgrade path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Channel {
    /// install.sh / release tarball — self-updates.
    Tarball,
    /// Any other receipt channel (retired brew/cargo installs included):
    /// honest unknown.
    Unknown,
}

impl Channel {
    fn named(name: &str) -> Channel {
        match name {
            "tarball" => Channel::Tarball,
            _ => Channel::Unknown,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Channel::Tarball => "tarball",
            Channel::Unknown => "unknown",
        }
    }
}

/// Installation identity recorded at install/update time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Receipt {
    channel: Channel,
    method: String,
    version: String,
    install_root: PathBuf,
    /// Version this install replaced, when known — recovery/rollback
    /// facts stay truthful instead of inventing provenance.
    previous_version: Option<String>,
}

impl Receipt {
    /// Read the receipt beside `exe`; missing or malformed receipts are
    /// honest unknowns, not guessed provenance.
    fn read(files: LocalFs, exe: &Path) -> Option<Receipt> {
        Self::read_from(files, &exe.parent()?.join(RECEIPT_NAME))
    }

    fn read_from(files: LocalFs, path: &Path) -> Option<Receipt> {
        let body = files.read(path).ok()?;
        let json: serde_json::Value = serde_json::from_slice(&body).ok()?;
        Some(Receipt {
            channel: Channel::named(json.get("channel")?.as_str()?),
            method: json.get("method")?.as_str()?.to_string(),
            version: json.get("version")?.as_str()?.to_string(),
            install_root: PathBuf::from(json.get("install_root")?.as_str()?),
            previous_version: json
                .get("previous_version")
                .and_then(|value| value.as_str())
                .map(str::to_string),
        })
    }

    /// Publish the receipt atomically beside the binary: staged temp
    /// file + rename in the same directory, like the binary itself.
    fn write(&self, dir: &Path, installed_at: u64) -> Result<(), String> {
        use std::io::Write;
        let mut body = serde_json::json!({
            "schema": 1,
            "channel": self.channel.name(),
            "method": self.method,
            "version": self.version,
            "install_root": self.install_root,
            "installed_at": installed_at,
        });
        if let Some(previous) = &self.previous_version {
            body["previous_version"] = serde_json::Value::String(previous.clone());
        }
        let mut staged = tempfile::NamedTempFile::new_in(dir)
            .map_err(|error| format!("stage receipt: {error}"))?;
        staged
            .write_all(body.to_string().as_bytes())
            .map_err(|error| format!("stage receipt: {error}"))?;
        staged
            .persist(dir.join(RECEIPT_NAME))
            .map_err(|error| format!("publish receipt: {error}"))?;
        Ok(())
    }
}

/// The generated release catalog — the single source of truth for
/// current version/artifact/digest facts. Installer, updater and site
/// all resolve through it instead of scraping APIs on their own.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Catalog {
    version: String,
    tag: String,
    artifacts: Vec<Artifact>,
}

/// One platform artifact as recorded by the catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Artifact {
    target: String,
    name: String,
    sha256: String,
    url: String,
}

impl Catalog {
    fn parse(body: &[u8]) -> Result<Catalog, String> {
        let json: serde_json::Value =
            serde_json::from_slice(body).map_err(|e| format!("release catalog JSON: {e}"))?;
        let identity = [
            (
                "product",
                json["product"].as_str() == Some(CATALOG_PRODUCT),
                CATALOG_PRODUCT.to_string(),
            ),
            (
                "schema",
                json["schema"].as_u64() == Some(CATALOG_SCHEMA),
                CATALOG_SCHEMA.to_string(),
            ),
        ];
        for (key, understood, expected) in identity {
            if !understood {
                return Err(format!(
                    "release catalog {key} is {}, but this strop understands only {expected} \
                     — install manually from {RELEASES_URL}",
                    json[key]
                ));
            }
        }
        let field = |entry: &serde_json::Value, key: &str| -> Result<String, String> {
            entry
                .get(key)
                .and_then(|value| value.as_str())
                .map(str::to_string)
                .ok_or_else(|| format!("release catalog missing {key}"))
        };
        let mut artifacts = Vec::new();
        for entry in json["artifacts"]
            .as_array()
            .ok_or("release catalog missing artifacts")?
        {
            artifacts.push(Artifact {
                target: field(entry, "target")?,
                name: field(entry, "name")?,
                sha256: field(entry, "sha256")?,
                url: field(entry, "url")?,
            });
        }
        Ok(Catalog {
            version: field(&json, "version")?,
            tag: field(&json, "tag")?,
            artifacts,
        })
    }

    fn artifact(&self, target: &str) -> Option<&Artifact> {
        self.artifacts.iter().find(|entry| entry.target == target)
    }
}

fn parse_version(tag: &str) -> Option<(u64, u64, u64)> {
    let v = tag.strip_prefix('v').unwrap_or(tag);
    let mut it = v.split('.');
    Some((
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    ))
}

fn is_newer(latest: &str) -> bool {
    match (
        parse_version(latest),
        parse_version(env!("CARGO_PKG_VERSION")),
    ) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn target_triple(os: &str, arch: &str) -> Result<&'static str, String> {
    Ok(match (os, arch) {
        ("linux", "x86_64") => "x86_64-unknown-linux-musl",
        (os, arch) => return Err(format!("no prebuilt binary for {os}/{arch}")),
    })
}

/// Run the system `program` with `arguments`, mapping a missing program or a
/// failure to a message that names what the updater needs.
fn run_tool(
    programs: &Programs,
    program: &str,
    arguments: &[&std::ffi::OsStr],
) -> Result<Vec<u8>, String> {
    let output = programs
        .command(program)
        .and_then(|mut command| {
            command
                .args(arguments)
                .stdin(Stdio::null())
                .stderr(Stdio::piped())
                .output()
        })
        .map_err(|error| {
            format!("strop update needs `{program}` on PATH (install.sh needs it too): {error}")
        })?;
    if !output.status.success() {
        return Err(format!(
            "{program} failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(output.stdout)
}

/// `curl` arguments for a bounded HTTPS-only fetch of `url`.
fn curl_arguments<'a>(url: &'a str, limit: &'a str) -> Vec<&'a std::ffi::OsStr> {
    [
        "--fail",
        "--silent",
        "--show-error",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        CONNECT_TIMEOUT_SECONDS,
        "--max-time",
        REQUEST_TIMEOUT_SECONDS,
        "--max-filesize",
        limit,
        url,
    ]
    .map(std::ffi::OsStr::new)
    .to_vec()
}

fn http_get(programs: &Programs, url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let limit_text = limit.to_string();
    let body = run_tool(programs, "curl", &curl_arguments(url, &limit_text))
        .map_err(|error| format!("download failed: {url}: {error}"))?;
    if body.len() as u64 > limit {
        return Err(format!("download exceeds {limit} bytes: {url}"));
    }
    Ok(body)
}

fn download_to(caps: &HostCaps, url: &str, dest: &Path, limit: u64) -> Result<(), String> {
    let limit_text = limit.to_string();
    let mut arguments = curl_arguments(url, &limit_text);
    arguments.splice(0..0, [std::ffi::OsStr::new("--output"), dest.as_os_str()]);
    run_tool(&caps.programs, "curl", &arguments)
        .map_err(|error| format!("download failed: {url}: {error}"))?;
    let size = caps
        .files
        .metadata(dest)
        .map_err(|error| format!("download {}: {error}", dest.display()))?
        .len();
    if size > limit {
        return Err(format!("download exceeds {limit} bytes: {url}"));
    }
    Ok(())
}

fn verify_sha256(files: LocalFs, path: &Path, expected: &str) -> Result<(), String> {
    let mut input = files
        .open(path)
        .map_err(|error| format!("open downloaded archive: {error}"))?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = input
            .read(&mut buffer)
            .map_err(|error| format!("read downloaded archive: {error}"))?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    if format!("{digest:x}", digest = digest.finalize()) != expected {
        return Err("checksum mismatch — aborting".into());
    }
    Ok(())
}

/// Unpack the release archive with the system `tar`, but only after its
/// listing is exactly the package directory and its `strop` regular file:
/// no other path, no link, no device.
fn extract_archive(
    programs: &Programs,
    archive_path: &Path,
    destination: &Path,
    version: &str,
    triple: &str,
) -> Result<PathBuf, String> {
    let package = format!("strop-{version}-{triple}");
    let binary_name = format!("{package}/strop");
    let archive = archive_path.as_os_str();
    let list = |verbose: bool| -> Result<String, String> {
        let flags = std::ffi::OsStr::new(if verbose { "-tvzf" } else { "-tzf" });
        let listing = run_tool(programs, "tar", &[flags, archive])
            .map_err(|error| format!("read release archive: {error}"))?;
        String::from_utf8(listing)
            .map_err(|error| format!("release archive has a non-UTF-8 path: {error}"))
    };
    let names = list(false)?;
    // The verbose listing starts every line with the entry's type letter.
    let kinds = list(true)?;
    let mut found_binary = false;
    for (name, kind) in names.lines().zip(kinds.lines()) {
        let kind = kind.chars().next();
        if name.trim_end_matches('/') == package {
            if kind != Some('d') {
                return Err("release archive package entry is not a directory".into());
            }
        } else if name == binary_name {
            if kind != Some('-') || found_binary {
                return Err("release archive has an invalid or duplicate binary entry".into());
            }
            found_binary = true;
        } else {
            return Err(format!("release archive has unexpected path: {name}"));
        }
    }
    if names.lines().count() != kinds.lines().count() {
        return Err("release archive listing is inconsistent".into());
    }
    if !found_binary {
        return Err(format!("release archive is missing {binary_name}"));
    }
    run_tool(
        programs,
        "tar",
        &[
            std::ffi::OsStr::new("-xzf"),
            archive,
            std::ffi::OsStr::new("--no-same-owner"),
            std::ffi::OsStr::new("-C"),
            destination.as_os_str(),
        ],
    )
    .map_err(|error| format!("extract release archive: {error}"))?;
    Ok(destination.join(binary_name))
}

/// One progress line per stage; the work is short and the output is plain
/// so it reads the same in a script log.
fn stage(label: &str) {
    println!("  {label}");
}

/// `strop update [--check]`.
pub(super) fn update(check_only: bool, caps: &HostCaps) -> Result<(), String> {
    let current = env!("CARGO_PKG_VERSION");
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let receipt_path = exe
        .parent()
        .map(|dir| dir.join(RECEIPT_NAME))
        .unwrap_or_else(|| PathBuf::from(RECEIPT_NAME));
    let Some(receipt) = Receipt::read(caps.files, &exe) else {
        return Err(format!(
            "no installation receipt at {} — this install predates receipts or is managed \
             by a package manager; upgrade through that manager, or reinstall with \
             install.sh to establish a receipt",
            receipt_path.display()
        ));
    };
    match receipt.channel {
        Channel::Unknown => {
            return Err(format!(
                "installation receipt at {} names an unrecognized channel — not guessing \
                 provenance; reinstall with install.sh or upgrade through your package manager",
                receipt_path.display()
            ))
        }
        Channel::Tarball => {}
    }

    let triple = target_triple(std::env::consts::OS, std::env::consts::ARCH)?;
    stage("resolving release catalog…");
    let body = http_get(&caps.programs, CATALOG_URL, MAX_CATALOG_BYTES)?;
    let catalog = Catalog::parse(&body)?;
    stage(&format!("latest is {}", catalog.tag));

    if !is_newer(&catalog.version) {
        println!("strop {current} is current");
        return Ok(());
    }
    if check_only {
        println!(
            "strop {current} → {} available (run: strop update)",
            catalog.version
        );
        return Ok(());
    }

    let artifact = catalog
        .artifact(triple)
        .ok_or_else(|| format!("release catalog has no artifact for {triple}"))?;
    let archive = artifact.name.clone();

    let staging = tempfile::Builder::new()
        .prefix("strop-update-")
        .tempdir()
        .map_err(|error| format!("private update staging: {error}"))?;
    let tmp = staging.path();

    stage(&format!("downloading {archive}…"));
    let archive_path = tmp.join(&archive);
    download_to(caps, &artifact.url, &archive_path, MAX_ARCHIVE_BYTES)?;
    stage("verifying checksum…");
    verify_sha256(caps.files, &archive_path, &artifact.sha256)?;
    stage("checksum verified");

    stage("extracting…");
    let new_bin = extract_archive(&caps.programs, &archive_path, tmp, &catalog.version, triple)?;

    stage("installing over current binary…");
    // staged write + atomic rename over self (rootle 0017)
    let parent = exe.parent().ok_or("executable has no parent directory")?;
    let mut staged =
        tempfile::NamedTempFile::new_in(parent).map_err(|error| format!("stage: {error}"))?;
    let mut source = caps
        .files
        .open(&new_bin)
        .map_err(|error| format!("extracted binary: {error}"))?;
    std::io::copy(&mut source, staged.as_file_mut()).map_err(|error| format!("stage: {error}"))?;
    use std::os::unix::fs::PermissionsExt;
    staged
        .as_file()
        .set_permissions(std::fs::Permissions::from_mode(0o755))
        .map_err(|error| format!("permissions: {error}"))?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| format!("sync staged binary: {error}"))?;
    staged
        .persist(&exe)
        .map_err(|error| format!("replace {}: {}", exe.display(), error.error))?;

    // Refresh the receipt: same channel/method, new version, remembered
    // previous — identity facts stay truthful for recovery/rollback.
    let refreshed = Receipt {
        channel: Channel::Tarball,
        method: receipt.method.clone(),
        version: catalog.version.clone(),
        install_root: parent.to_path_buf(),
        previous_version: Some(receipt.version.clone()),
    };
    if let Err(error) = refreshed.write(parent, unix_seconds(caps.wall_clock)) {
        eprintln!("warning: installed, but could not refresh the installation receipt: {error}");
    }
    stage(&format!("installed to {}", exe.display()));

    println!("strop {current} → {}", catalog.version);
    Ok(())
}

#[cfg(test)]
#[test]
fn version_ordering() {
    let (major, minor, patch) =
        parse_version(env!("CARGO_PKG_VERSION")).expect("crate version parses");
    // newer/older/same relative to whatever we currently are —
    // the test must not rot on every release
    assert!(is_newer(&format!("v{}.{}.{}", major, minor, patch + 1)));
    assert!(!is_newer(&format!("v{major}.{minor}.{patch}")));
    assert!(!is_newer(&format!(
        "v{}.{}.{}",
        major,
        minor.saturating_sub(1),
        patch
    )));
    assert!(!is_newer("garbage"));
}

#[cfg(test)]
#[test]
fn update_targets_are_linux_x86_64_only() {
    assert_eq!(
        target_triple("linux", "x86_64").unwrap(),
        "x86_64-unknown-linux-musl"
    );
    for (os, arch) in [("linux", "aarch64"), ("windows", "x86_64")] {
        assert!(target_triple(os, arch).is_err(), "{os}/{arch}");
    }
}

#[cfg(test)]
#[test]
fn receipt_roundtrip() {
    let dir = tempfile::tempdir().expect("tempdir");
    let receipt = Receipt {
        channel: Channel::Tarball,
        method: "install.sh".into(),
        version: "0.33.0".into(),
        install_root: dir.path().to_path_buf(),
        previous_version: Some("0.32.0".into()),
    };
    receipt.write(dir.path(), 0).expect("receipt writes");
    let read = Receipt::read(
        strop_server::mint_host_caps().files,
        &dir.path().join("strop"),
    )
    .expect("receipt reads back");
    assert_eq!(read, receipt);
}

#[cfg(test)]
#[test]
fn missing_receipt_is_unknown() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert!(Receipt::read(
        strop_server::mint_host_caps().files,
        &dir.path().join("strop")
    )
    .is_none());
}

#[cfg(test)]
#[test]
fn channel_identity_comes_from_the_receipt() {
    let dir = tempfile::tempdir().expect("tempdir");
    let exe = dir.path().join("strop");
    for (name, want) in [
        ("tarball", Channel::Tarball),
        ("brew", Channel::Unknown),
        ("flatpak", Channel::Unknown),
    ] {
        std::fs::write(
            dir.path().join(RECEIPT_NAME),
            format!(
                "{{\"channel\":\"{name}\",\"method\":\"test\",\"version\":\"1.0.0\",\
                 \"install_root\":\"/tmp/x\"}}"
            ),
        )
        .expect("fixture receipt");
        let receipt =
            Receipt::read(strop_server::mint_host_caps().files, &exe).expect("receipt parses");
        assert_eq!(receipt.channel, want, "channel {name}");
    }
    // A malformed receipt is an honest unknown, not guessed provenance.
    std::fs::write(dir.path().join(RECEIPT_NAME), b"not json").expect("fixture");
    assert!(Receipt::read(strop_server::mint_host_caps().files, &exe).is_none());
}

#[cfg(test)]
const CATALOG_FIXTURE: &str = r#"{
  "schema": 1,
  "product": "strop",
  "version": "9.9.9",
  "tag": "v9.9.9",
  "published_at": "2026-01-01T00:00:00Z",
  "artifacts": [
    {
      "target": "aarch64-apple-darwin",
      "name": "strop-9.9.9-aarch64-apple-darwin.tar.gz",
      "sha256": "aaaa",
      "url": "https://example.test/v9.9.9/strop-9.9.9-aarch64-apple-darwin.tar.gz"
    },
    {
      "target": "x86_64-unknown-linux-musl",
      "name": "strop-9.9.9-x86_64-unknown-linux-musl.tar.gz",
      "sha256": "bbbb",
      "url": "https://example.test/v9.9.9/strop-9.9.9-x86_64-unknown-linux-musl.tar.gz"
    }
  ]
}"#;

#[cfg(test)]
#[test]
fn catalog_resolves_artifacts_by_target() {
    let catalog = Catalog::parse(CATALOG_FIXTURE.as_bytes()).expect("catalog parses");
    assert_eq!(catalog.version, "9.9.9");
    assert_eq!(catalog.tag, "v9.9.9");
    let artifact = catalog
        .artifact("x86_64-unknown-linux-musl")
        .expect("linux artifact recorded");
    assert_eq!(
        artifact.name,
        "strop-9.9.9-x86_64-unknown-linux-musl.tar.gz"
    );
    assert_eq!(artifact.sha256, "bbbb");
    assert!(artifact.url.ends_with(&artifact.name));
    assert!(catalog.artifact("wasm32-unknown-unknown").is_none());
}

#[cfg(test)]
#[test]
fn malformed_catalog_is_rejected() {
    assert!(Catalog::parse(b"{}").is_err());
    assert!(Catalog::parse(b"not json").is_err());
}

#[cfg(test)]
#[test]
fn foreign_product_or_schema_catalog_is_refused() {
    for (from, to, field) in [
        (r#""product": "strop""#, r#""product": "other""#, "product"),
        (r#""schema": 1"#, r#""schema": 2"#, "schema"),
        (r#""schema": 1,"#, "", "schema"),
        (r#""product": "strop","#, "", "product"),
    ] {
        let body = CATALOG_FIXTURE.replacen(from, to, 1);
        assert_ne!(body, CATALOG_FIXTURE, "fixture edit {from:?} applied");
        let error = Catalog::parse(body.as_bytes()).expect_err("foreign catalog refused");
        assert!(error.contains(field), "{field} named: {error}");
        assert!(
            error.contains(RELEASES_URL),
            "manual install pointer: {error}"
        );
    }
}

#[cfg(test)]
#[test]
fn digest_mismatch_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let archive = dir.path().join("release.tar.gz");
    std::fs::write(&archive, b"release bytes").expect("fixture archive");
    let expected = format!("{:x}", Sha256::digest(b"different bytes"));
    assert_eq!(
        verify_sha256(strop_server::mint_host_caps().files, &archive, &expected)
            .unwrap_err()
            .as_str(),
        "checksum mismatch — aborting"
    );
    let expected = format!("{:x}", Sha256::digest(b"release bytes"));
    verify_sha256(strop_server::mint_host_caps().files, &archive, &expected)
        .expect("matching digest");
}

#[cfg(test)]
enum Entry {
    File(&'static [u8]),
    Symlink,
}

/// A `.tar.gz` with one package directory holding one `strop` entry, written
/// by the system `tar` (the same tool the updater runs).
#[cfg(test)]
fn write_test_archive(path: &Path, package: &str, entry: Entry) {
    let staging = tempfile::tempdir().expect("archive staging");
    let directory = staging.path().join(package);
    std::fs::create_dir(&directory).expect("package directory");
    match entry {
        Entry::File(contents) => {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(directory.join("strop"), contents).expect("binary entry");
            std::fs::set_permissions(
                directory.join("strop"),
                std::fs::Permissions::from_mode(0o755),
            )
            .expect("binary mode");
        }
        Entry::Symlink => std::os::unix::fs::symlink("/etc/passwd", directory.join("strop"))
            .expect("symlink entry"),
    }
    let status = std::process::Command::new("tar")
        .arg("-czf")
        .arg(path)
        .arg("-C")
        .arg(staging.path())
        .arg(package)
        .status()
        .expect("tar runs");
    assert!(status.success());
}

#[cfg(test)]
#[test]
fn archive_layout_and_entry_types_are_enforced() {
    let dir = tempfile::tempdir().expect("tempdir");
    let archive = dir.path().join("release.tar.gz");
    write_test_archive(&archive, "strop-9.9.9-other-target", Entry::File(b"binary"));
    let error = extract_archive(
        &strop_server::mint_host_caps().programs,
        &archive,
        dir.path(),
        "9.9.9",
        "test-target",
    )
    .expect_err("wrong package layout");
    assert!(error.contains("unexpected path"), "{error}");

    write_test_archive(&archive, "strop-9.9.9-test-target", Entry::Symlink);
    let error = extract_archive(
        &strop_server::mint_host_caps().programs,
        &archive,
        dir.path(),
        "9.9.9",
        "test-target",
    )
    .expect_err("symlink binary");
    assert!(error.contains("invalid or duplicate binary"), "{error}");
}

#[cfg(test)]
#[test]
fn archive_extracts_binary_and_executable_permissions() {
    let dir = tempfile::tempdir().expect("tempdir");
    let archive = dir.path().join("release.tar.gz");
    let destination = dir.path().join("extracted");
    std::fs::create_dir(&destination).expect("destination");
    write_test_archive(
        &archive,
        "strop-9.9.9-test-target",
        Entry::File(b"new strop binary"),
    );
    let binary = extract_archive(
        &strop_server::mint_host_caps().programs,
        &archive,
        &destination,
        "9.9.9",
        "test-target",
    )
    .expect("release extracts");
    assert_eq!(binary, destination.join("strop-9.9.9-test-target/strop"));
    assert_eq!(
        std::fs::read(&binary).expect("extracted binary"),
        b"new strop binary"
    );
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&binary)
            .expect("binary metadata")
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
}

#[cfg(test)]
#[test]
fn downloads_are_https_only_bounded_and_fail_on_http_errors() {
    let arguments = curl_arguments("https://example.test/x", "1024");
    let text: Vec<_> = arguments.iter().map(|a| a.to_string_lossy()).collect();
    for required in [
        "--fail",
        "--proto",
        "--proto-redir",
        "=https",
        "--max-filesize",
    ] {
        assert!(text.iter().any(|a| a == required), "{required}");
    }
    assert_eq!(text.last().map(|a| &**a), Some("https://example.test/x"));
}
