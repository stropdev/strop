//! `strop-dev`: development tooling that does not ship in the `strop`
//! binary. Today that is the speed scenarios: `strop-dev bench [SCENARIO]`.
mod bench;

use std::process::ExitCode;
use strop_editor::{headless, render, terminal};
use strop_engine::{editor, session};

/// The same allocator as `strop`: timings measured over another one would
/// not describe the shipped binary (RFC 2026-11-28 D1).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "usage: strop-dev bench [SCENARIO|all]";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let result = match (
        arguments.next().as_deref(),
        arguments.next(),
        arguments.next(),
    ) {
        (Some("bench"), scenario, None) => {
            bench::run(scenario.as_deref().unwrap_or("all")).map_err(|error| error.to_string())
        }
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("strop-dev: {error}");
            ExitCode::FAILURE
        }
    }
}
