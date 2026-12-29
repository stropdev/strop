//! Every `strop-dev bench` scenario still runs to the end (#650: `frame` rotted for a day
//! because nothing ran it). Correctness only: `STROP_BENCH_SMOKE` makes a budget miss a note
//! instead of an error, since budgets belong to the release qualification on a quiet machine.
//! Left out: `open_100mb`, `search_500mb` and `buffer_100mb`, which build 100 to 500 MB fixtures.
use std::process::Command;

fn smoke(scenario: &str) {
    let temp = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_strop-dev"))
        .args(["bench", scenario])
        .env("STROP_BENCH_SMOKE", "1")
        .env("STROP_BENCH_BINARY", env!("CARGO_BIN_EXE_strop"))
        .env("TMPDIR", temp.path())
        .env("HOME", temp.path())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "bench {scenario} failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {$(
        #[test]
        fn $name() {
            smoke(stringify!($name));
        }
    )*};
}

scenarios!(
    buffer_1mb,
    buffer_10mb,
    nav_100k,
    search_pathological,
    cursors_1k,
    input_frame,
    frame,
    picker_100k,
    line_1mb,
    replace_project,
    reopen_cancel,
    drop_stale,
    find,
    search,
    symbols,
    indent,
    history,
    status,
    hunks,
    completion,
    cmdline,
    bridge_link,
);
