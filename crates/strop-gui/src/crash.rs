//! A panic hook that leaves a crash record on disk (#445). The window has no
//! console (`windows_subsystem = "windows"`), so without it a panic is only a
//! window that vanishes. Records stay on this machine: nothing is sent anywhere.
//!
//! The file format and rotation are pure functions of a directory and a clock,
//! so they are tested without a window.
use std::{
    backtrace::Backtrace,
    fs, io,
    panic::{self, PanicHookInfo},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const LOG: &str = "crash.log";
/// Present from a crash until the next start has told the user about it.
const PENDING: &str = "crash.pending";
/// Every record starts with this line, which is how the log is split.
const HEADER: &str = "=== strop-gui crash ===";
/// How many crashes the log keeps.
const KEEP: usize = 5;
/// Set to any value to panic on purpose right after startup (acceptance test).
pub const TEST_PANIC_VAR: &str = "STROP_GUI_TEST_PANIC";

/// What a crash record says.
pub struct Record<'a> {
    pub unix_secs: u64,
    pub message: &'a str,
    pub location: &'a str,
    pub thread: &'a str,
    pub backtrace: &'a str,
    pub client_version: &'a str,
    pub protocol: u32,
    pub gpui_rev: &'a str,
}

/// `%LOCALAPPDATA%\strop`, or `None` when the variable is missing.
pub fn dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("strop"))
}

/// The GPUI revision this binary was built against, read from the manifest so
/// it cannot drift from the dependency. Parsed as TOML: the mutation lane
/// re-serialises the manifest (`[dependencies.gpui]` instead of an inline table).
pub fn gpui_rev() -> String {
    rev_in(include_str!("../Cargo.toml"))
}

fn rev_in(manifest: &str) -> String {
    manifest
        .parse::<toml::Table>()
        .ok()
        .and_then(|t| {
            t.get("dependencies")?
                .get("gpui")?
                .get("rev")?
                .as_str()
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "unknown".into())
}

/// The text of one record, ending in a newline.
pub fn format_record(r: &Record) -> String {
    format!(
        "{HEADER}\ntime: {} (unix {})\nclient: strop-gui {}\nprotocol: {}\ngpui: {}\nthread: {}\nlocation: {}\nmessage: {}\nbacktrace:\n{}\n",
        iso(r.unix_secs),
        r.unix_secs,
        r.client_version,
        r.protocol,
        r.gpui_rev,
        r.thread,
        r.location,
        r.message,
        r.backtrace.trim_end(),
    )
}

/// `existing` with `record` appended, keeping only the last `keep` records.
/// Text before the first header (a hand-edited or damaged file) is dropped.
pub fn rotate(existing: &str, record: &str, keep: usize) -> String {
    let mut records = Vec::new();
    records.extend(split_records(existing));
    records.push(record);
    let from = records.len().saturating_sub(keep.max(1));
    records[from..].concat()
}

fn split_records(text: &str) -> Vec<&str> {
    let starts: Vec<usize> = text
        .match_indices(HEADER)
        .map(|(i, _)| i)
        .filter(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n')
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &s)| &text[s..starts.get(n + 1).copied().unwrap_or(text.len())])
        .collect()
}

/// Append `record` to the log in `dir` (created if missing), rotate, and mark a
/// crash as pending. Returns the log's path.
pub fn write(dir: &Path, record: &Record) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let log = dir.join(LOG);
    let existing = fs::read_to_string(&log).unwrap_or_default();
    fs::write(&log, rotate(&existing, &format_record(record), KEEP))?;
    fs::write(dir.join(PENDING), b"")?;
    Ok(log)
}

/// The log's path if a crash was recorded since the last start that reported
/// it. Clears the mark, so a crash is mentioned once.
pub fn take_pending(dir: &Path) -> Option<PathBuf> {
    fs::remove_file(dir.join(PENDING))
        .ok()
        .map(|()| dir.join(LOG))
}

/// The line the error strip shows for a recorded crash.
pub fn notice(log: &Path) -> String {
    format!(
        "strop-gui crashed last time; details are in {}",
        log.display()
    )
}

/// Install the hook. It writes the record, then runs the previous hook.
/// Installs the hook and returns the notice for a crash recorded since the
/// last start, if any. With [`TEST_PANIC_VAR`] set it then panics on purpose,
/// so a release build can prove the hook end to end (#445).
pub fn startup() -> Option<String> {
    let crashed = dir().and_then(|dir| {
        let previous = take_pending(&dir);
        install(dir);
        previous
    });
    if std::env::var_os(TEST_PANIC_VAR).is_some() {
        // The one intentional panic in the client: it exists only to exercise
        // the hook above, so it is not a failure path that could return an error.
        std::panic::panic_any(format!("deliberate panic requested by {TEST_PANIC_VAR}"));
    }
    crashed.map(|log| notice(&log))
}
pub fn install(dir: PathBuf) {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        if let Err(e) = record_panic(&dir, info, at) {
            eprintln!("could not write the crash log in {}: {e}", dir.display());
        }
        previous(info);
    }));
}

fn record_panic(dir: &Path, info: &PanicHookInfo, unix_secs: u64) -> io::Result<PathBuf> {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("(non-text panic payload)");
    let location = info
        .location()
        .map_or_else(|| "unknown".to_owned(), |l| l.to_string());
    let thread = std::thread::current();
    write(
        dir,
        &Record {
            unix_secs,
            message,
            location: &location,
            thread: thread.name().unwrap_or("unnamed"),
            backtrace: &Backtrace::force_capture().to_string(),
            client_version: env!("CARGO_PKG_VERSION"),
            protocol: strop_bridge::PROTOCOL,
            gpui_rev: &gpui_rev(),
        },
    )
}

/// UTC `YYYY-MM-DDTHH:MM:SSZ` for a Unix time.
fn iso(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rem = unix_secs % 86_400;
    // Civil date from a day count (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(secs: u64, message: &str) -> Record<'_> {
        Record {
            unix_secs: secs,
            message,
            location: "src/main.rs:1:2",
            thread: "main",
            backtrace: "   0: frame\n",
            client_version: "0.82.0",
            protocol: 2,
            gpui_rev: "abc123",
        }
    }
    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("strop-crash-{name}-{}", std::process::id()));
        fs::remove_dir_all(&d).ok();
        d
    }

    #[test]
    fn iso_dates() {
        assert_eq!(iso(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(iso(1_766_188_800 + 3_661), "2025-12-20T01:01:01Z");
    }

    #[test]
    fn record_has_every_field() {
        let text = format_record(&rec(0, "boom"));
        for want in [
            HEADER,
            "time: 1970-01-01T00:00:00Z",
            "client: strop-gui 0.82.0",
            "protocol: 2",
            "gpui: abc123",
            "thread: main",
            "location: src/main.rs:1:2",
            "message: boom",
            "backtrace:\n   0: frame\n",
        ] {
            assert!(text.contains(want), "{want:?} missing from {text}");
        }
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn rotate_keeps_only_the_last_records() {
        let mut log = String::new();
        for n in 0..7 {
            log = rotate(&log, &format_record(&rec(n, &format!("crash {n}"))), 3);
        }
        assert_eq!(log.matches(HEADER).count(), 3);
        assert!(!log.contains("crash 3"));
        for n in 4..7 {
            assert!(log.contains(&format!("message: crash {n}\n")));
        }
        assert!(log.find("crash 4") < log.find("crash 6"));
    }

    #[test]
    fn rotate_ignores_damage_and_embedded_header_text() {
        let old = format!(
            "junk\n{}",
            format_record(&rec(1, "x === strop-gui crash ==="))
        );
        let log = rotate(&old, &format_record(&rec(2, "new")), 5);
        assert!(!log.contains("junk"));
        assert_eq!(log.matches(HEADER).count(), 3);
        assert_eq!(rotate("", "r\n", 0), "r\n");
    }

    #[test]
    fn write_then_take_pending_reports_once() {
        let d = temp("once");
        assert_eq!(take_pending(&d), None);
        let log = write(&d, &rec(5, "first")).unwrap();
        assert_eq!(take_pending(&d), Some(log.clone()));
        assert_eq!(take_pending(&d), None);
        write(&d, &rec(6, "second")).unwrap();
        let text = fs::read_to_string(&log).unwrap();
        assert!(text.contains("message: first") && text.contains("message: second"));
        assert_eq!(take_pending(&d), Some(log));
        fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn gpui_revision_comes_from_the_manifest() {
        assert_eq!(
            rev_in(
                "[dependencies]\ngpui = { git = \"u\", rev = \"deadbeef\", default-features = false }\n"
            ),
            "deadbeef"
        );
        assert_eq!(
            rev_in("[dependencies.gpui]\ngit = \"u\"\nrev = \"cafe\"\n"),
            "cafe",
            "the form cargo-mutants rewrites the manifest to"
        );
        assert_eq!(rev_in("nothing"), "unknown");
        assert_eq!(gpui_rev().len(), 40);
    }

    #[test]
    fn notice_names_the_path() {
        assert!(notice(Path::new("C:/x/crash.log")).contains("C:/x/crash.log"));
    }
}
