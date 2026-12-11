//! FS-1 (`docs/specs/fs.md`): no code outside the file port and the closed
//! list of exceptions opens a user's file for reading. A new site fails
//! here until it goes through `strop_fs_io::read` or is argued onto the list.
use std::path::{Path, PathBuf};

/// The readers that do not use the port, each with its row in the spec's
/// "Exceptions" table. A site is a file: a second read in an allowed file
/// is covered by its row. An entry whose file no longer reads fails too,
/// so the list only shrinks.
const EXCEPTIONS: &[(&str, &str)] = &[
    // Git: worktree and object reads
    ("strop-git-io/src/status.rs", "git"),
    // Search: grep and the symbol scan
    ("strop-picker/src/source/symbols.rs", "search"),
    // Language server: context lines and its language settings
    ("strop-lsp-io/src/client/wire.rs", "lsp context lines"),
    ("strop-lsp/src/languages.rs", "private state"),
    // Private state: configuration, session, trust, recent files
    ("strop-engine/src/config.rs", "private state"),
    ("strop-engine/src/session/persistence.rs", "private state"),
    (
        "strop-remote/src/exec/mod.rs",
        "private state: the helper's own log",
    ),
    // The binary's own inputs: a tape, a script, an update archive, the tty
    ("strop/src/lib.rs", "binary input"),
    ("strop-server/src/replay.rs", "binary input"),
    ("strop/src/update.rs", "binary input"),
    ("strop/src/terminal/reader.rs", "binary input"),
    // Developer tooling and golden files
    ("strop/src/bin/strop-dev/bench.rs", "developer tool"),
    ("strop/src/bin/strop-dev/bench/felt.rs", "developer tool"),
    ("strop/src/bin/strop-dev/bench/status.rs", "developer tool"),
    (
        "strop/src/bin/strop-dev/bench/open_file.rs",
        "developer tool",
    ),
    ("strop-view/src/golden.rs", "test oracle"),
];

const READS: &[&str] = &[
    "fs::read(",
    "fs::read_to_string(",
    "File::open(",
    "rustix::fs::open(",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

fn is_test_file(relative: &str) -> bool {
    relative.contains("/tests/")
        || relative.ends_with("tests.rs")
        || relative.ends_with("_tests.rs")
        || relative.ends_with("test_support.rs")
        || relative.ends_with("contract_probes.rs")
}

/// The files of the workspace's crates that read a file in production code.
fn readers() -> Vec<String> {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    let Ok(members) = std::fs::read_dir(&crates) else {
        return found;
    };
    for member in members.flatten() {
        let name = member.file_name().to_string_lossy().into_owned();
        // the port itself, and the separate window workspace
        if name == "strop-fs" || name == "strop-fs-io" || name == "strop-gui" {
            continue;
        }
        let mut files = Vec::new();
        sources(&member.path().join("src"), &mut files);
        for file in files {
            let relative = file
                .strip_prefix(&crates)
                .unwrap_or(&file)
                .to_string_lossy()
                .into_owned();
            if is_test_file(&relative) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            // production code ends where the test module begins
            let production = text.split("#[cfg(test)]").next().unwrap_or("");
            let reads = production
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .map(|line| line.replace("strop_fs_io::read(", ""))
                .any(|line| READS.iter().any(|read| line.contains(read)));
            if reads {
                found.push(relative);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn only_the_port_and_its_listed_exceptions_open_a_file_for_reading() {
    let found = readers();
    let allowed: Vec<&str> = EXCEPTIONS.iter().map(|(file, _)| *file).collect();
    let added: Vec<&String> = found
        .iter()
        .filter(|file| !allowed.contains(&file.as_str()))
        .collect();
    assert!(
        added.is_empty(),
        "these read a file without `strop_fs_io::read`; use the port or add a row to EXCEPTIONS \
         with the reason: {added:?}"
    );
    let gone: Vec<&&str> = allowed
        .iter()
        .filter(|file| !found.iter().any(|found| found == **file))
        .collect();
    assert!(
        gone.is_empty(),
        "these no longer read a file; remove them from EXCEPTIONS: {gone:?}"
    );
}
