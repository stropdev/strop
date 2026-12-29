//! Ring-0 grammar span-lowering boundary oracle (#1143):
//! pins exclusive-linewise, `Force::Charwise`/`Linewise`, `Op::Delete`
//! trailing-blank promotion, empty-range case operators, inclusive combining
//! clusters, Visual charwise/linewise ranges, and CRLF / no-final-newline
//! boundaries against `nvim --clean`.

use std::process::Command;

use super::{hermetic, keys_to_bytes, strop_bin};

const CASES: &[(&str, &str, &str)] = &[
    // Exclusive-linewise promotion from indent vs mid-line column 0 landing.
    (
        "excl_linewise_from_indent",
        "  alpha\n  beta\ngamma\n",
        "dj",
    ),
    (
        "excl_linewise_search_col0",
        "  alpha\nbeta\ngamma\n",
        "d/beta<cr>",
    ),
    (
        "excl_linewise_midline_col0",
        "alpha beta\ngamma\n",
        "wd/gamma<cr>",
    ),
    // Motionwise forcing `v` / `V` involution and override.
    ("force_charwise_on_linewise", "alpha\nbeta\ngamma\n", "dvj"),
    ("force_charwise_on_exclusive", "alpha beta\n", "dvw"),
    ("force_linewise_on_charwise", "alpha beta\ngamma\n", "dVe"),
    // Empty-range case operator at column 0 (line 0 vs later line).
    ("case_empty_line0", "alpha\nbeta\n", "gUh"),
    ("case_empty_line1", "alpha\nbeta\n", "jgUh"),
    // Multibyte & combining cluster inclusive bump.
    ("combining_cluster_dl", "e\u{0301}x\n", "dl"),
    ("multibyte_visual_charwise", "café naïve\n", "v3ld"),
    ("multibyte_visual_eol_no_nl", "αβγ\nδεζ", "v$d"),
    // CRLF line endings + Visual selection over line break.
    ("crlf_visual_eol", "one\r\ntwo\r\nthree\r\n", "v$d"),
    ("crlf_visual_linewise", "one\r\ntwo\r\nthree\r\n", "Vjd"),
    // No trailing newline on last line.
    ("no_final_nl_visual_line", "first\nlast", "jVd"),
    ("no_final_nl_delete_to_end", "first\nlast", "j$x"),
    // Text object selection in Visual mode.
    ("visual_object_iw", "hello world\n", "viwd"),
    ("visual_object_ip", "one\ntwo\n\nthree\n", "vipd"),
];

fn run_nvim(text: &str, keys: &str, dir: &std::path::Path) -> (String, usize) {
    let file = dir.join("fixture.txt");
    std::fs::write(&file, text).unwrap();
    std::fs::write(dir.join("keys.bin"), keys_to_bytes(keys)).unwrap();
    let driver = "call feedkeys(join(readfile('keys.bin', 'b'), \"\\n\"), 'xt')";
    let dump = "call writefile(getline(1,'$') + ['LINE:'.line('.')], 'dump.txt')";
    let mut cmd = Command::new("timeout");
    cmd.args(["10", "nvim", "--headless", "-u", "NONE", "-i", "NONE", "-n"])
        .args(["+set noswapfile"])
        .arg(format!("+{driver}"))
        .arg(format!("+{dump}"))
        .arg("+qa!")
        .arg("fixture.txt");
    hermetic(&mut cmd, dir);
    let out = cmd.output().expect("nvim runs");
    let dumped = std::fs::read_to_string(dir.join("dump.txt")).unwrap_or_else(|e| {
        panic!(
            "nvim dump missing ({e}; status {}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let mut lines: Vec<&str> = dumped.lines().collect();
    let line_num: usize = lines
        .pop()
        .and_then(|s| s.strip_prefix("LINE:"))
        .and_then(|s| s.parse().ok())
        .expect("LINE:N");
    let joined = lines.join("\n");
    (joined, line_num)
}

fn run_strop(text: &str, keys: &str, dir: &std::path::Path) -> (String, usize) {
    let file = dir.join("fixture.txt");
    std::fs::write(&file, text).unwrap();
    let script = dir.join("script.strop");
    std::fs::write(
        &script,
        format!("resize 80 24\nkeys {keys}\nsettle 5000\nstate\ntext\n"),
    )
    .unwrap();
    let mut cmd = Command::new(strop_bin());
    cmd.arg("headless").arg(&script).arg("fixture.txt");
    hermetic(&mut cmd, dir);
    let out = cmd.output().expect("strop runs");
    assert!(
        out.status.success(),
        "strop failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    let state_line = stdout
        .lines()
        .find_map(|line| line.strip_prefix("─── state "))
        .expect("state line");
    let state: serde_json::Value = serde_json::from_str(state_line).expect("valid json");
    let observed_text: String = serde_json::from_str(
        stdout
            .lines()
            .find_map(|line| line.strip_prefix("─── text "))
            .expect("text line"),
    )
    .expect("valid text json");
    let line_num = state["line"].as_u64().unwrap() as usize;
    let normalized = observed_text
        .replace("\r\n", "\n")
        .strip_suffix('\n')
        .unwrap_or(&observed_text)
        .to_string();
    (normalized, line_num)
}

#[test]
fn span_lowering_boundaries_match_neovim() {
    if Command::new("nvim").arg("--version").output().is_err() {
        if std::env::var_os("STROP_REQUIRE_NVIM").is_some() {
            panic!("STROP_REQUIRE_NVIM set but nvim not found");
        }
        return;
    }
    for (name, text, keys) in CASES {
        let dir_nvim = tempfile::tempdir().unwrap();
        let dir_strop = tempfile::tempdir().unwrap();
        let nvim = run_nvim(text, keys, dir_nvim.path());
        let strop = run_strop(text, keys, dir_strop.path());
        assert_eq!(
            strop, nvim,
            "span-lowering mismatch on {name} (keys={keys:?}):\nstrop={strop:?}\nnvim ={nvim:?}"
        );
    }
}
