//! Frontend conformance (#486): the same scenario through `strop headless`,
//! `--ui-stdio` and the terminal paints the same cells. This binary runs the
//! bridge against the headless oracle; the terminal runner lives in the
//! `terminal_editor` binary (tests/terminal_editor/conformance.rs) because it
//! needs the PTY harness. Both read `scenarios/`.
mod bridge;
mod scenario;

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        $( #[test] fn $name() { bridge::conform(stringify!($name)) } )*
        const LISTED: &[&str] = &[$(stringify!($name)),*];
    };
}

include!(concat!(env!("OUT_DIR"), "/conformance_scenarios.rs"));

#[test]
fn every_scenario_file_is_a_test() {
    assert_eq!(
        scenario::names(),
        LISTED,
        "build.rs must discover every scenarios/*.strop file"
    );
}
