//! Neovim as the oracle, as a table: each row is a start text, keys and what
//! `nvim --headless` left (text, cursor, mode, unnamed register).
//!
//! A row is a test, not a function. The tables are generated once, locally, by
//! `gen.py` from the differential's corpus (crates/strop/tests/differential),
//! which keeps checking the same keys against nvim in CI; this suite needs no
//! nvim and runs through the public `Session`, so it keeps its meaning while
//! the inside of `Editor` changes.
use crate::support::Drive;

/// (name, start text, keys, text, (line, column) 1-based as Neovim counts,
/// mode, unnamed register)
pub type Row = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    (usize, usize),
    &'static str,
    &'static str,
);

mod cmdline;
mod critique;
mod documented;
mod ex;
mod keys;
mod motions_operators;
mod registers_marks;

/// Run every row in parallel; all mismatches are reported together, each with its name.
fn run(rows: &[Row]) {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };
    let next = AtomicUsize::new(0);
    let failures: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());
    let workers = std::thread::available_parallelism()
        .map_or(4, usize::from)
        .min(16)
        .min(rows.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(&(name, start, keys, text, (line, col), mode, register)) = rows.get(index)
                else {
                    return;
                };
                let dir = tempfile::tempdir().unwrap();
                let file = dir.path().join("fixture.txt");
                std::fs::write(&file, start).unwrap();
                let mut d = Drive::of(strop_engine::editor::Editor::new(
                    crate::support::open_buffer(&file).unwrap(),
                ));
                d.resize(80, 23);
                d.keys(":tab-size 4<cr>:indent-style spaces<cr>");
                d.keys(&keys.replace("<mark>", "gm"));
                let seen = d.observe();
                // Neovim reads a CRLF file as dos format: its lines carry no `\r`.
                let crlf = start.contains("\r\n");
                let seen_text = if crlf {
                    seen.text.replace("\r\n", "\n")
                } else {
                    seen.text.clone()
                };
                let seen_text = seen_text.strip_suffix('\n').unwrap_or(&seen_text);
                if (
                    seen_text,
                    seen.line,
                    seen.col,
                    seen.mode.as_str(),
                    seen.register.as_str(),
                ) != (text, line, col, mode, register)
                {
                    failures.lock().unwrap().push((
                        index,
                        format!(
                            "{name}: keys {keys:?}\n  want text={text:?} at {line}:{col} {mode} register={register:?}\n  got  text={seen_text:?} at {}:{} {} register={:?}",
                            seen.line, seen.col, seen.mode, seen.register
                        ),
                    ));
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by_key(|(index, _)| *index);
    let report: Vec<&str> = failures.iter().map(|(_, msg)| msg.as_str()).collect();
    assert!(
        report.is_empty(),
        "{} of {} rows differ:\n{}",
        report.len(),
        rows.len(),
        report.join("\n")
    );
}

#[test]
fn motions_and_operators_agree_with_neovim() {
    run(motions_operators::MOTIONS_AND_OPERATORS);
}

#[test]
fn registers_and_marks_agree_with_neovim() {
    run(registers_marks::REGISTERS_AND_MARKS);
}

#[test]
fn everyday_sequences_agree_with_neovim() {
    run(critique::CRITIQUE);
}

#[test]
fn keys_agree_with_neovim() {
    run(keys::KEYS);
}

#[test]
fn documented_behaviours_agree_with_neovim() {
    run(documented::DOCUMENTED);
}

#[test]
fn ex_commands_agree_with_neovim() {
    run(ex::EX);
}

#[test]
fn the_command_line_agrees_with_neovim() {
    run(cmdline::CMDLINE);
}
