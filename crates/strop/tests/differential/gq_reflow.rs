//! REFLOW-1 differential checks (#1184): `gq{motion}`, `gqq`, and Visual `gq`
//! over prose and comment blocks against pinned Neovim under `textwidth=40`.

use std::process::Command;

use super::{hermetic, keys_to_bytes, strop_bin};

const CASES: &[(&str, &str, &str, &str)] = &[
    (
        "gq_prose_paragraph",
        "text",
        "This is a fairly long paragraph of plain prose\nthat has been broken at uneven places\nand should reflow cleanly.\n\nKeep second paragraph.\n",
        "gqip",
    ),
    (
        "gqq_single_long_line",
        "text",
        "one two three four five six seven eight nine ten eleven twelve thirteen\nnext line\n",
        "gqq",
    ),
    (
        "visual_gq_selection",
        "text",
        "alpha bravo charlie delta echo foxtrot golf hotel india\njuliet kilo lima\nmike\n",
        "Vjgq",
    ),
    (
        "gq_rust_line_comments",
        "rs",
        "// First line of a Rust comment that is quite long\n// and continues onto a second line here.\n",
        "gqip",
    ),
    (
        "gq_hash_comments",
        "sh",
        "# Shell script comment explaining a step\n# that wraps over forty columns cleanly.\n",
        "gqip",
    ),
];

fn run_nvim(text: &str, ext: &str, keys: &str, dir: &std::path::Path) -> (String, usize) {
    let name = format!("fixture.{ext}");
    let file = dir.join(&name);
    std::fs::write(&file, text).unwrap();
    std::fs::write(dir.join("keys.bin"), keys_to_bytes(keys)).unwrap();
    let driver = "call feedkeys(join(readfile('keys.bin', 'b'), \"\\n\"), 'xt')";
    let dump = "call writefile(getline(1,'$') + ['LINE:'.line('.')], 'dump.txt')";
    let comments = match ext {
        "rs" => "comments=:///,://!,://",
        "sh" => "comments=:#",
        _ => "comments=",
    };
    let mut cmd = Command::new("timeout");
    cmd.args(["10", "nvim", "--headless", "-u", "NONE", "-i", "NONE", "-n"])
        .args([
            "+set noswapfile",
            "+set textwidth=40 formatoptions=tcqj",
            &format!("+set {comments}"),
        ])
        .arg(format!("+{driver}"))
        .arg(format!("+{dump}"))
        .arg("+qa!")
        .arg(&name);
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
    let mut out_text = lines.join("\n");
    out_text.push('\n');
    (out_text, line_num)
}

fn run_strop(text: &str, ext: &str, keys: &str, dir: &std::path::Path) -> (String, usize) {
    let name = format!("fixture.{ext}");
    let file = dir.join(&name);
    std::fs::write(&file, text).unwrap();
    let script = dir.join("script.strop");
    std::fs::write(
        &script,
        format!("resize 80 24\nkeys :set textwidth=40<cr>{keys}\nsettle 5000\nstate\ntext\n"),
    )
    .unwrap();
    let mut cmd = Command::new(strop_bin());
    cmd.arg("headless").arg(&script).arg(&name);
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
    (observed_text, line_num)
}

#[test]
fn reflow_1_gq_matches_neovim_over_prose_and_comments() {
    if Command::new("nvim").arg("--version").output().is_err() {
        if std::env::var_os("STROP_REQUIRE_NVIM").is_some() {
            panic!("STROP_REQUIRE_NVIM set but nvim not found");
        }
        return;
    }
    for (name, ext, text, keys) in CASES {
        let dir_nvim = tempfile::tempdir().unwrap();
        let dir_strop = tempfile::tempdir().unwrap();
        let nvim = run_nvim(text, ext, keys, dir_nvim.path());
        let strop = run_strop(text, ext, keys, dir_strop.path());
        assert_eq!(
            strop, nvim,
            "REFLOW-1 mismatch on {name} (keys={keys:?}):\nstrop={strop:?}\nnvim ={nvim:?}"
        );
    }
}
