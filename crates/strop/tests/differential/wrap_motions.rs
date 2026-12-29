//! WRAP-2 differential checks (#1183): `gj`, `gk`, `g0`, `g^`, and `g$`
//! under `:set wrap linebreak` against pinned Neovim at an identical
//! 40-column text width.

use std::process::Command;

use super::{hermetic, keys_to_bytes, strop_bin};

const TEXT_WIDTH: usize = 40;
// Strop pane at 47 cols = 6-col line-number gutter + 1-col scrollbar + 40 text cols.
const STROP_COLS: usize = 47;

const CASES: &[(&str, &str, &str)] = &[
    (
        "wrap_gj_gk_curswant",
        "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november\nshort\nsecond wrapped line with plenty of words to span across two display rows cleanly\n",
        "5lgjgjgkgk",
    ),
    (
        "wrap_g0_gcaret_gdollar",
        "    indented paragraph line that wraps across multiple visual display rows smoothly when narrow\nend\n",
        "gjg0g$gjgkg^",
    ),
    (
        "wrap_dgj_operator",
        "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen\nnext\n",
        "4ldgj",
    ),
    (
        "wrap_gdollar_curswant_through_short_line",
        "first very long wrapped line that easily spans over forty display columns in the pane\nhi\nanother long wrapped line spanning more than forty display columns in the pane\n",
        "g$gjgjgjgk",
    ),
];

fn run_nvim(text: &str, keys: &str, dir: &std::path::Path) -> (String, usize, usize) {
    let file = dir.join("fixture.txt");
    std::fs::write(&file, text).unwrap();
    std::fs::write(dir.join("keys.bin"), keys_to_bytes(keys)).unwrap();
    let driver = "call feedkeys(join(readfile('keys.bin', 'b'), \"\\n\"), 'xt')";
    let dump = "call writefile(getline(1,'$') + ['POS:'.line('.').':'.col('.')], 'dump.txt')";
    let mut cmd = Command::new("timeout");
    cmd.args(["10", "nvim", "--headless", "-u", "NONE", "-i", "NONE", "-n"])
        .args([
            "+set noswapfile nonumber norelativenumber signcolumn=no",
            &format!("+set columns={TEXT_WIDTH} lines=24 wrap linebreak"),
            "+set shiftwidth=4 tabstop=4 expandtab",
        ])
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
    let pos = lines.pop().expect("POS line");
    let (l, c) = pos
        .strip_prefix("POS:")
        .and_then(|s| s.split_once(':'))
        .expect("POS:L:C");
    let mut out_text = lines.join("\n");
    out_text.push('\n');
    (out_text, l.parse().unwrap(), c.parse().unwrap())
}

fn run_strop(text: &str, keys: &str, dir: &std::path::Path) -> (String, usize, usize) {
    let file = dir.join("fixture.txt");
    std::fs::write(&file, text).unwrap();
    let script = dir.join("script.strop");
    std::fs::write(
        &script,
        format!(
            "resize {STROP_COLS} 24\nkeys :tab-size 4<cr>:indent-style spaces<cr>:set wrap linebreak<cr>{keys}\nsettle 5000\nstate\ntext\n"
        ),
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
    let line = state["line"].as_u64().unwrap() as usize;
    let col = state["col"].as_u64().unwrap() as usize;
    (observed_text, line, col)
}

#[test]
fn wrap_2_display_line_motions_match_neovim() {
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
            "WRAP-2 mismatch on {name} (keys={keys:?}): strop={strop:?} nvim={nvim:?}"
        );
    }
}
