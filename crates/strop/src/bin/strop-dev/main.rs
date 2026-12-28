//! `strop-dev`: development tooling that does not ship in the `strop`
//! binary: speed scenarios and the palette used for mock comparisons.
#![deny(unreachable_pub)]
mod screen;
mod theme_roles;

use std::process::ExitCode;
use strop_server::bench;

/// The same allocator as `strop`: timings measured over another one would
/// not describe the shipped binary (RFC 2026-11-28 D1).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "usage: strop-dev bench [SCENARIO|all] | theme-roles NAME";

#[tauten::startup]
fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let result = match (
        arguments.next().as_deref(),
        arguments.next(),
        arguments.next(),
    ) {
        (Some("bench"), scenario, None) => {
            bench::run::<screen::Screen>(scenario.as_deref().unwrap_or("all"))
                .map_err(|error| error.to_string())
        }
        (Some("theme-roles"), Some(name), None) => theme_roles::print(&name),
        _ => Err(USAGE.to_string()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        // Smoke mode (`STROP_BENCH_SMOKE`, tests/bench_smoke.rs): the scenario ran and measured;
        // a budget is for the release qualification on a quiet machine, not for a shared runner.
        Err(error)
            if std::env::var_os("STROP_BENCH_SMOKE").is_some() && error.contains(" budget") =>
        {
            eprintln!("strop-dev: {error} (ignored in smoke mode)");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("strop-dev: {error}");
            ExitCode::FAILURE
        }
    }
}
