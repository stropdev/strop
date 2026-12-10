//! The in-buffer search budgets (plan 2026-11-28 D4, amended for #320):
//! a lower-case `/` search, which smartcase folds, and the regex
//! `[A-Z]\w\+Error`, each with its only match on the last line of a
//! 500 MB buffer; and `search_pathological`, `\(a*\)*b` over a 1 MB line
//! of `a`, which a backtracking engine cannot finish. Past a budget is an
//! error, like `nav_100k /needle`.
//!
//! Each pattern arrives as one paste, so its figure is the preview and
//! the jump: typed key by key, this inline editor would also run a
//! whole-buffer preview per prefix, which the live editor runs off the
//! input path and supersedes. Like the live editor, this one resolves a
//! paste and Enter once and reuses the answer at Enter, so the regex's
//! budget holds on paste and Enter as well as on `n` from the top.

use std::io;
use std::time::Duration;

use strop_core::frontend_input::Key;
use strop_core::Buffer;

use super::find::within;
use super::{gen_source, Op};
use crate::editor::events::Request;
use crate::editor::Editor;
use strop_server::Delivery;

const LAST_LINE: Duration = Duration::from_secs(1);
const PATHOLOGICAL: Duration = Duration::from_millis(50);
/// About 500 MB of source-shaped lines (no capitals: the regex's only
/// match is the last line).
const LINES: usize = 7_800_000;

/// `/` + `pattern` from the top; the cursor must land on line `want`.
fn search(e: &mut Editor, op: &mut Op, pattern: &str, want: usize) -> io::Result<()> {
    e.feed_text("gg/");
    op.time(|| {
        Delivery::ReducerOnly
            .apply(
                e,
                Request::Input(strop_core::frontend_input::Input::Paste(pattern.into())).into(),
            )
            .map(drop)
            .unwrap_or_default();
        e.feed(Key::Enter);
    });
    if e.buf().line_of(e.head()) != want {
        return Err(io::Error::other(format!(
            "/{pattern} did not reach line {want}: {}",
            e.message()
        )));
    }
    Ok(())
}

pub(super) fn run() -> io::Result<()> {
    let mut text = gen_source(LINES);
    text.push_str("needle_zzz BadValueError\n");
    let megabytes = text.len() as f64 / 1e6;
    let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&text));
    drop(text);
    let mut literal = Op::new("/needle");
    let mut regex = Op::new("/[A-Z]\\w\\+Error");
    let mut next = Op::new("n [A-Z]\\w\\+Err");
    for _ in 0..3 {
        search(&mut e, &mut literal, "needle_zzz", LINES)?;
        search(&mut e, &mut regex, "[A-Z]\\w\\+Error", LINES)?;
        e.feed_text("gg");
        next.time(|| e.feed_text("n"));
        if e.buf().line_of(e.head()) != LINES {
            return Err(io::Error::other(format!(
                "n did not reach the last line: {}",
                e.message()
            )));
        }
    }
    println!("search_500mb ({} lines, {megabytes:.1} MB)", LINES + 1);
    literal.report();
    regex.report();
    next.report();
    within(&literal, LAST_LINE)?;
    within(&regex, LAST_LINE)?;
    within(&next, LAST_LINE)
}

pub(super) fn pathological() -> io::Result<()> {
    let mut e = strop_editor::editor_in_process_cwd(Buffer::from_text(&"a".repeat(1 << 20)));
    let mut op = Op::new("/\\(a*\\)*b");
    for _ in 0..5 {
        e.feed_text("gg/");
        op.time(|| {
            Delivery::ReducerOnly
                .apply(
                    &mut e,
                    Request::Input(strop_core::frontend_input::Input::Paste(
                        "\\(a*\\)*b".into(),
                    ))
                    .into(),
                )
                .map(drop)
                .unwrap_or_default();
            e.feed(Key::Enter);
        });
        // no match is the whole answer: anything else is a refusal
        if e.message() != "pattern not found" {
            return Err(io::Error::other(format!(
                "search_pathological: {:?}",
                e.message()
            )));
        }
    }
    println!("search_pathological (one 1 MB line of `a`)");
    op.report();
    within(&op, PATHOLOGICAL)
}
