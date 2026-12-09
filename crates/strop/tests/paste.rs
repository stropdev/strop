//! A paste whose line breaks are bare CRs (tmux, xterm-style terminals)
//! makes lines, as one with LF or CRLF breaks does. Driven through
//! `strop headless`, read back from the state line.
use std::process::Command;

/// The cursor line after `i`, a paste of `text`, and what `after` adds.
fn cursor_line(text: &str, after: &str) -> u64 {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    std::fs::write(root.join("file.txt"), "").unwrap();
    let script = format!(
        "keys i\npaste {}\n{after}state\n",
        serde_json::to_string(text).unwrap()
    );
    std::fs::write(root.join("steps"), script).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_strop"))
        .current_dir(root)
        .env("HOME", root.join("home"))
        .env("XDG_CONFIG_HOME", root.join("config"))
        .env("XDG_STATE_HOME", root.join("state"))
        .env_remove("STROP_LOG")
        .args(["headless", "steps", "file.txt"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    let state = stdout
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("─── state "))
        .unwrap();
    serde_json::from_str::<serde_json::Value>(state).unwrap()["line"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_paste_with_bare_cr_breaks_makes_lines() {
    assert_eq!(cursor_line("alpha\rbeta", ""), 2);
    assert_eq!(cursor_line("alpha\r\nbeta", ""), 2);
    assert_eq!(cursor_line("alpha\r\rbeta\r", ""), 4);
}

#[test]
fn a_long_cr_paste_is_one_undo_step() {
    let text = "line\r".repeat(100_000);
    assert_eq!(cursor_line(&text, ""), 100_001);
    assert_eq!(cursor_line(&text, "keys <esc>u\n"), 1);
}
