//! Scripted Rust member completions, hover and diagnostics for a test's isolated XDG config.
use std::path::Path;

pub fn install(config: &Path) {
    let dir = config.join("strop");
    std::fs::create_dir_all(&dir).unwrap();
    let server = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/completion_server.py");
    let args = serde_json::json!(["-I", server, "--mode", "members"]);
    std::fs::write(
        dir.join("languages.toml"),
        format!("[language-server.rust-analyzer]\ncommand = \"python3\"\nargs = {args}\n"),
    )
    .unwrap();
}
