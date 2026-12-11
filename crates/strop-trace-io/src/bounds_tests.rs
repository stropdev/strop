//! Boundaries of the capture's own limits: the documented sizes, the
//! admission budgets, the excerpt cut and the reader's line limit.
use std::sync::mpsc::channel;

use super::*;
use crate::export;

#[test]
fn the_hard_bounds_are_the_documented_sizes() {
    assert_eq!(MAX_CAPTURE_BYTES, 512 * 1024 * 1024);
    assert_eq!(MAX_CAPTURE_BYTES, 536_870_912);
    assert_eq!(MAX_CAPTURE_EVENTS, 100_000);
    assert_eq!(MAX_RECORD_BYTES, 262_144);
    assert_eq!(TERMINAL_RESERVE, 1024);
    assert_eq!(MAX_EXCERPT_BYTES, 32_768);
    assert!(Limits::default().valid());
}

#[test]
fn limits_are_valid_exactly_inside_every_bound() {
    let base = Limits::default();
    let with = |change: fn(&mut Limits)| {
        let mut limits = base;
        change(&mut limits);
        limits.valid()
    };
    assert!(with(|l| l.bytes = TERMINAL_RESERVE * 2));
    assert!(!with(|l| l.bytes = TERMINAL_RESERVE * 2 - 1));
    assert!(!with(|l| l.bytes = MAX_CAPTURE_BYTES + 1));
    assert!(with(|l| l.events = 1));
    assert!(!with(|l| l.events = 0));
    assert!(!with(|l| l.events = MAX_CAPTURE_EVENTS + 1));
    assert!(with(|l| l.record_bytes = 1));
    assert!(!with(|l| l.record_bytes = 0));
    assert!(!with(|l| l.record_bytes = MAX_RECORD_BYTES + 1));
}

#[test]
fn a_preview_keeps_a_hundred_and_twenty_chars_and_marks_the_cut() {
    assert_eq!(preview(""), "");
    assert_eq!(preview("short"), "short");
    let exact = "é".repeat(120);
    assert_eq!(preview(&exact), exact);
    let over = "界".repeat(121);
    assert_eq!(preview(&over), format!("{}…", "界".repeat(120)));
}

#[test]
fn an_excerpt_is_cut_on_a_char_boundary_and_says_so() {
    assert_eq!(excerpt(""), ("", false));
    assert_eq!(excerpt("small"), ("small", false));
    let exact = "x".repeat(MAX_EXCERPT_BYTES);
    assert_eq!(excerpt(&exact), (exact.as_str(), false));
    let over = "x".repeat(MAX_EXCERPT_BYTES + 1);
    let (cut, was_cut) = excerpt(&over);
    assert!(was_cut);
    assert_eq!(cut.len(), MAX_EXCERPT_BYTES);
    // a two-byte char straddling the cap leaves the cut one byte short
    let straddle = format!("{}é{}", "x".repeat(MAX_EXCERPT_BYTES - 1), "tail");
    let (cut, was_cut) = excerpt(&straddle);
    assert!(was_cut);
    assert_eq!(cut.len(), MAX_EXCERPT_BYTES - 1);
    // a char ending exactly at the cap stays whole
    let whole = format!("{}éz", "x".repeat(MAX_EXCERPT_BYTES - 2));
    let (cut, was_cut) = excerpt(&whole);
    assert!(was_cut);
    assert_eq!(cut.len(), MAX_EXCERPT_BYTES);
    assert!(cut.ends_with('é'));
}

fn record(bytes: usize) -> Record {
    Record {
        kind: EventKind::Input,
        elapsed_us: 0,
        fields: vec![b'x'; bytes],
    }
}

#[test]
fn admission_stops_at_the_event_budget_and_at_the_byte_budget() {
    let failure = Failure::default();
    let limits = |bytes, events| Limits {
        bytes,
        events,
        record_bytes: MAX_RECORD_BYTES,
    };
    // one event: the first is admitted, the next is the overflow witness
    let (sender, receiver) = channel();
    let mut admission = Admission::new(sender, limits(1 << 20, 1));
    assert!(admission.send(record(1), &failure));
    assert!(!admission.send(record(1), &failure));
    assert!(admission.sender.is_none());
    assert_eq!(receiver.try_iter().count(), 2);
    // bytes: the budget minus the terminal reserve, spent exactly
    let (sender, receiver) = channel();
    let mut admission = Admission::new(sender, limits(TERMINAL_RESERVE + 10, 100));
    assert!(admission.send(record(4), &failure));
    assert!(admission.send(record(6), &failure));
    assert!(admission.send(record(0), &failure));
    // events remain, but this record does not fit: it is the witness
    assert!(!admission.send(record(1), &failure));
    assert_eq!(receiver.try_iter().count(), 4);
    // a record over the byte budget alone caps while events remain
    let (sender, _receiver) = channel();
    let mut admission = Admission::new(sender, limits(TERMINAL_RESERVE + 10, 100));
    assert!(!admission.send(record(11), &failure));
    // a vanished writer is fatal
    let (sender, receiver) = channel();
    drop(receiver);
    let mut admission = Admission::new(sender, limits(1 << 20, 10));
    assert!(!admission.send(record(1), &failure));
    assert!(matches!(
        failure.message.lock().as_ref(),
        Some((Severity::Fatal, _))
    ));
}

#[test]
fn the_active_path_is_the_captures_own_file_while_it_runs() {
    let _session = super::SESSION.lock();
    assert_eq!(active_path(), None);
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("own.jsonl");
    let session = start(&path, TraceOptions::default()).unwrap();
    assert_eq!(active_path(), Some(path.canonicalize().unwrap()));
    session.finish().unwrap();
    assert_eq!(active_path(), None);
}

#[test]
fn marking_a_capture_incomplete_ends_it_visibly() {
    let _session = super::SESSION.lock();
    // with no capture running there is nothing to mark
    mark_incomplete("nothing to mark");
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("incomplete.jsonl");
    let session = start(
        &path,
        TraceOptions {
            content: ContentPolicy::Full,
            ..TraceOptions::default()
        },
    )
    .unwrap();
    record_with(EventKind::Input, || serde_json::json!({"before": true}));
    assert!(capture_content());
    mark_incomplete("the writer lost the value");
    assert!(!capture_content());
    record_with(EventKind::Input, || serde_json::json!({"after": true}));
    session.finish().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("before") && !text.contains("after"), "{text}");
    let last: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(last["event"], "trace_end");
    assert_eq!(last["fields"]["complete"], false);
    assert_eq!(last["fields"]["reason"], "capture_failure");
}

#[test]
fn the_reader_takes_a_line_of_exactly_the_limit_and_refuses_a_longer_one() {
    let line = |pad: usize| {
        format!(
            "{{\"schema_version\":3,\"seq\":1,\"elapsed_us\":0,\"event\":\"input\",\"fields\":{{\"p\":\"{}\"}}}}\n",
            "x".repeat(pad)
        )
    };
    let base = line(0).len();
    let limit = MAX_RECORD_BYTES + 1024;
    let scan = |text: &str| export::scan(text.as_bytes(), |_| Ok(()));
    // no terminal marker: the scan reads the line and reports an incomplete file
    assert!(!scan(&line(limit - base)).unwrap());
    assert!(scan(&line(limit - base + 1)).is_err());
    // a final line with no newline is truncated, whatever its size
    let mut open = line(5);
    open.pop();
    assert!(scan(&open).is_err());
}

mod tape {
    use super::*;
    use crate::replay::{Node, Tape, Tick};

    fn tick(monotonic_ms: u64) -> Tick {
        Tick {
            monotonic_ms,
            unix_seconds: 7,
        }
    }

    #[test]
    fn the_clock_only_moves_forward() {
        let tape = Tape::with_sink(crate::global_sink());
        assert_eq!(tape.now(), Tick::default());
        tape.set_tick(tick(5)).unwrap();
        assert_eq!(tape.now(), tick(5));
        tape.set_tick(tick(5)).unwrap();
        tape.set_tick(tick(9)).unwrap();
        assert_eq!(tape.now(), tick(9));
        assert!(tape.set_tick(tick(8)).is_err());
        // the first failure stays, and the clock stays where it was
        assert_eq!(tape.now(), tick(9));
        assert!(tape
            .healthy()
            .unwrap_err()
            .to_string()
            .contains("clock moved backwards"));
    }

    #[test]
    fn a_live_tape_samples_the_host_clock_and_a_replay_tape_never_does() {
        let live = Tape::with_sink(crate::global_sink());
        live.set_tick(tick(1_000_000_000)).unwrap();
        let sampled = live.sample_tick();
        assert!(sampled.monotonic_ms >= 1_000_000_000);
        assert!(sampled.unix_seconds > 1_600_000_000);
        let replay = Tape::replay(vec![]);
        replay.set_tick(tick(3)).unwrap();
        assert_eq!(replay.sample_tick(), tick(3));
    }

    #[test]
    fn a_tape_observes_only_when_replaying_or_capturing_content() {
        let _session = super::super::SESSION.lock();
        assert!(!Tape::with_sink(crate::global_sink()).observes());
        assert!(!Tape::with_sink(crate::global_sink()).is_replay());
        assert!(Tape::replay(vec![]).observes());
        assert!(Tape::replay(vec![]).is_replay());
        let directory = tempfile::tempdir().unwrap();
        let session = start(
            &directory.path().join("observed.jsonl"),
            TraceOptions {
                content: ContentPolicy::Full,
                ..TraceOptions::default()
            },
        )
        .unwrap();
        let tape = Tape::with_sink(crate::global_sink());
        assert!(tape.observes());
        assert!(!tape.content_omitted());
        // a private boundary ends content observation
        tape.omit_content("secret").unwrap();
        assert!(tape.content_omitted());
        assert!(!tape.observes());
        // and is classified once: a second call is a no-op
        tape.omit_content("secret").unwrap();
        session.finish().unwrap();
        let text = std::fs::read_to_string(directory.path().join("observed.jsonl")).unwrap();
        assert_eq!(text.matches("\"opaque\"").count(), 1, "{text}");
    }

    #[test]
    fn a_replay_over_private_content_never_runs() {
        let opaque = Tape::replay(vec![Node::Opaque {
            scope: "terminal".into(),
        }]);
        let error = opaque.healthy().unwrap_err().to_string();
        assert!(error.contains("private content was omitted"), "{error}");
        assert!(Tape::replay(vec![Node::End]).healthy().is_ok());
        // entering a private boundary while replaying is a replay fault
        let replay = Tape::replay(vec![Node::End]);
        assert!(replay.omit_content("secret").is_err());
        assert!(!replay.content_omitted());
    }
}
