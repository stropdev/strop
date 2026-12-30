//! The recorder's clocks, over the process-global capture. These run in their
//! own process: they compare whole recordings, and any other test that records
//! while the capture is open would write a row into it.
use std::time::Instant;
use strop_core::trace::EventKind;
use strop_host::trace::{
    advance_logical_clock, elapsed_micros, global_sink, record, start, Clock, TraceOptions,
    TRACE_TURN,
};

/// Record three events and one render duration under `clock`, return the file text and the
/// host ticks the sink reported.
fn recorded_under(clock: Clock) -> (String, Vec<strop_core::trace::replay::Tick>) {
    let _turn = TRACE_TURN.lock();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("clock.jsonl");
    let session = start(
        &path,
        TraceOptions {
            clock,
            ..TraceOptions::default()
        },
        strop_host::cap::mint_host_caps().clock,
    )
    .unwrap();
    let sink = global_sink(&strop_host::cap::mint_host_caps());
    let mut ticks = vec![sink.host_tick()];
    advance_logical_clock(40);
    ticks.push(sink.host_tick());
    ticks.push(sink.host_tick());
    for n in 0..3 {
        std::thread::sleep(std::time::Duration::from_millis(2));
        record(EventKind::Input, &serde_json::json!({ "n": n }));
    }
    let duration = elapsed_micros(Instant::now() - std::time::Duration::from_millis(5));
    record(
        EventKind::Render,
        &serde_json::json!({ "duration_us": duration }),
    );
    drop(session);
    (std::fs::read_to_string(path).unwrap(), ticks)
}

#[test]
fn a_logical_clock_records_the_same_file_twice() {
    let (first, first_ticks) = recorded_under(Clock::Logical);
    let (second, second_ticks) = recorded_under(Clock::Logical);
    assert_eq!(first, second, "no wall time in a logical recording");
    assert_eq!(first_ticks, second_ticks);
    let stamps: Vec<u64> = first
        .lines()
        .map(|line| {
            let row: serde_json::Value = serde_json::from_str(line).unwrap();
            row["elapsed_us"].as_u64().unwrap()
        })
        .collect();
    assert_eq!(
        stamps,
        [0, 1, 2, 3, 3],
        "one stamp per record, the end marker last"
    );
    assert!(first.contains("\"duration_us\":0"));
}

#[test]
fn the_logical_host_clock_counts_samples_and_a_wait_moves_it() {
    let (_, ticks) = recorded_under(Clock::Logical);
    let ms: Vec<u64> = ticks.iter().map(|tick| tick.monotonic_ms).collect();
    // one per sample; the 40 ms wait between the first and second sample shows
    assert_eq!(ms, [1, 42, 43]);
    assert!(ticks
        .iter()
        .all(|tick| tick.unix_seconds == strop_core::trace::LOGICAL_UNIX_SECONDS));
}

#[test]
fn the_wall_clock_stays_the_wall_clock() {
    let (text, ticks) = recorded_under(Clock::Wall);
    // a wait moves nothing here, and the real clocks answer
    assert!(ticks
        .iter()
        .all(|tick| tick.unix_seconds != strop_core::trace::LOGICAL_UNIX_SECONDS));
    let last: u64 = text
        .lines()
        .nth(3)
        .map(|line| {
            serde_json::from_str::<serde_json::Value>(line).unwrap()["elapsed_us"]
                .as_u64()
                .unwrap()
        })
        .unwrap();
    assert!(last >= 4_000, "three 2 ms sleeps passed: {last}");
    assert!(!text.contains("\"duration_us\":0"));
}
