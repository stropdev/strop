use super::*;
use serde_json::json;

fn request(operation: &str, arguments: Value) -> Node {
    Node::Request {
        operation: operation.into(),
        arguments,
    }
}

fn call(operation: &str, arguments: Value, result: Value) -> Node {
    Node::Call {
        operation: operation.into(),
        arguments,
        result,
    }
}

fn refused<T: std::fmt::Debug>(result: io::Result<T>, why: &str) {
    let error = result.expect_err("a diverged replay is refused");
    assert!(error.to_string().contains(why), "{error}");
}

#[test]
fn next_returns_each_recorded_action_then_none_at_the_end() {
    let tick = Tick {
        monotonic_ms: 7,
        unix_seconds: 9,
    };
    let tape = Tape::replay(vec![
        Node::Action {
            tick,
            value: json!({"key": "x"}),
        },
        Node::End,
    ]);
    let first: Option<Value> = tape.next().unwrap();
    assert_eq!(first, Some(json!({"key": "x"})));
    // the action's tick is the replay's clock from here on
    assert_eq!(tape.sample_tick(), tick);
    let end: Option<Value> = tape.next().unwrap();
    assert_eq!(end, None);
}

#[test]
fn an_omitted_private_boundary_refuses_even_the_preceding_actions() {
    let tape = Tape::replay(vec![
        Node::Action {
            tick: Tick::default(),
            value: json!("before"),
        },
        Node::Opaque {
            scope: "terminal".into(),
        },
        Node::End,
    ]);
    refused(tape.next::<Value>(), "private content was omitted");
}

#[test]
fn consecutive_actions_can_share_a_millisecond() {
    let tick = Tick {
        monotonic_ms: 42,
        unix_seconds: 1,
    };
    let tape = Tape::replay(vec![
        Node::Action {
            tick,
            value: json!(1),
        },
        Node::Action {
            tick,
            value: json!(2),
        },
        Node::End,
    ]);
    assert_eq!(tape.next::<u8>().unwrap(), Some(1));
    assert_eq!(tape.next::<u8>().unwrap(), Some(2));
    assert_eq!(tape.sample_tick(), tick);
}

#[test]
fn a_matching_request_suppresses_the_native_launch() {
    let tape = Tape::replay(vec![request("git.status", json!({"root": "/w"}))]);
    assert!(!tape.request("git.status", &json!({"root": "/w"})).unwrap());
    // the recorded request is consumed: nothing is left to answer another
    assert!(tape.request("git.status", &json!({"root": "/w"})).is_err());
}

#[test]
fn a_request_with_another_operation_is_refused() {
    let tape = Tape::replay(vec![request("git.status", json!({"root": "/w"}))]);
    refused(
        tape.request("git.log", &json!({"root": "/w"})),
        "request identity or arguments diverged",
    );
    assert!(tape.healthy().is_err(), "the first failure stays put");
}

#[test]
fn a_request_with_other_arguments_is_refused() {
    let tape = Tape::replay(vec![request("git.status", json!({"root": "/w"}))]);
    refused(
        tape.request("git.status", &json!({"root": "/elsewhere"})),
        "request identity or arguments diverged",
    );
}

#[test]
fn a_request_met_by_another_kind_of_record_is_refused() {
    let tape = Tape::replay(vec![call("git.status", json!(1), json!(2))]);
    refused(
        tape.request("git.status", &json!(1)),
        "request identity or arguments diverged",
    );
}

#[test]
fn a_matching_call_returns_the_recorded_answer_without_the_host() {
    let tape = Tape::replay(vec![call("fs.read", json!({"path": "a"}), json!("text"))]);
    let answer: String = tape
        .call("fs.read", &json!({"path": "a"}), || {
            panic!("replay never asks the host")
        })
        .unwrap();
    assert_eq!(answer, "text");
}

#[test]
fn a_call_with_another_operation_is_refused() {
    let tape = Tape::replay(vec![call("fs.read", json!({"path": "a"}), json!("text"))]);
    refused(
        tape.call("fs.stat", &json!({"path": "a"}), String::new),
        "synchronous service call diverged",
    );
}

#[test]
fn a_call_with_other_arguments_is_refused() {
    let tape = Tape::replay(vec![call("fs.read", json!({"path": "a"}), json!("text"))]);
    refused(
        tape.call("fs.read", &json!({"path": "b"}), String::new),
        "synchronous service call diverged",
    );
}

#[test]
fn a_call_met_by_another_kind_of_record_is_refused() {
    let tape = Tape::replay(vec![request("fs.read", json!({"path": "a"}))]);
    refused(
        tape.call("fs.read", &json!({"path": "a"}), String::new),
        "synchronous service call diverged",
    );
}

#[test]
fn a_check_accepts_the_state_it_recorded_and_refuses_another() {
    let state = json!({"mode": "NORMAL", "cursor": 3});
    let tape = Tape::replay(vec![
        Node::Check {
            value: state.clone(),
        },
        Node::Check {
            value: state.clone(),
        },
    ]);
    tape.check(&state).unwrap();
    refused(
        tape.check(&json!({"mode": "INSERT", "cursor": 3})),
        "replay editor mode diverged",
    );
}

#[test]
fn a_check_met_by_another_kind_of_record_is_refused() {
    let tape = Tape::replay(vec![request("git.status", json!(1))]);
    refused(
        tape.check(&json!({"mode": "NORMAL"})),
        "editor state diverged",
    );
}

#[test]
fn values_are_compared_as_recorded_not_as_nothing() {
    // a request whose arguments serialise to something other than null matches only
    // the record holding exactly that value
    let tape = Tape::replay(vec![
        request("a", json!({"n": 1})),
        request("b", json!(null)),
    ]);
    assert!(!tape.request("a", &json!({"n": 1})).unwrap());
    assert!(!tape.request("b", &json!(null)).unwrap());
    let other = Tape::replay(vec![request("a", json!(null))]);
    assert!(other.request("a", &json!({"n": 1})).is_err());
}

/// A sink that keeps what it is handed and answers from settable state.
struct Probe {
    captures: Cell<bool>,
    nodes: RefCell<Vec<Node>>,
    stops: Cell<u32>,
    host: Tick,
}

impl Probe {
    fn new(captures: bool) -> Rc<Self> {
        Rc::new(Self {
            captures: Cell::new(captures),
            nodes: RefCell::new(Vec::new()),
            stops: Cell::new(0),
            host: Tick {
                monotonic_ms: 50,
                unix_seconds: 1_000,
            },
        })
    }
    fn count(&self, pick: impl Fn(&Node) -> bool) -> usize {
        self.nodes.borrow().iter().filter(|n| pick(n)).count()
    }
}

impl TapeSink for Probe {
    fn captures_content(&self) -> bool {
        self.captures.get()
    }
    fn record_node(&self, node: &Node) {
        self.nodes.borrow_mut().push(node.clone());
    }
    fn stop_content_capture(&self) {
        self.stops.set(self.stops.get() + 1);
        self.captures.set(false);
    }
    fn mark_incomplete(&self, _message: &'static str) {}
    fn host_tick(&self) -> Tick {
        self.host
    }
}

#[test]
fn a_live_action_replays_its_requests_calls_and_check_in_order() {
    let probe = Probe::new(true);
    let live = Tape::with_sink(probe.clone());
    live.seed(&0).unwrap();
    live.action(probe.host, &1).unwrap();
    assert!(live.request("list", &2).unwrap());
    assert_eq!(live.call("read", &3, || 4).unwrap(), 4);
    live.check(&5).unwrap();
    live.finish().unwrap();

    let replay = Tape::replay(probe.nodes.take());
    assert_eq!(replay.take_seed::<u8>().unwrap(), 0);
    assert_eq!(replay.next::<u8>().unwrap(), Some(1));
    assert_eq!(replay.now(), probe.host);
    assert!(!replay.request("list", &2).unwrap());
    assert_eq!(
        replay.call::<_, u8>("read", &3, || panic!("host")).unwrap(),
        4
    );
    replay.check(&5).unwrap();
    assert_eq!(replay.next::<u8>().unwrap(), None);
}

#[test]
fn finishing_prevents_every_later_observation_even_without_capture() {
    let finished = || {
        let tape = Tape::new();
        tape.finish().unwrap();
        tape
    };
    refused(finished().request("list", &()), "recording finished");
    refused(finished().call("read", &(), || 1), "recording finished");
    refused(finished().check(&()), "recording finished");
    refused(
        finished().action(Tick::default(), &()),
        "recording finished",
    );
}

#[test]
fn unobserved_services_do_not_serialize_arguments() {
    struct Private;
    impl Serialize for Private {
        fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
            panic!("unobserved arguments must stay private")
        }
    }
    let tape = Tape::new();
    assert!(tape.request("list", &Private).unwrap());
    assert_eq!(tape.call("read", &Private, || 3).unwrap(), 3);
    tape.check(&Private).unwrap();
}

#[test]
fn unencodable_arguments_cannot_match_a_recorded_null() {
    let tape = Tape::replay(vec![request("list", Value::Null)]);
    let invalid = std::collections::BTreeMap::from([([1, 2], 3)]);
    refused(
        tape.request("list", &invalid),
        "replay value exceeds capture bound",
    );
    assert!(tape.healthy().is_err());
}

#[test]
fn a_logical_mismatch_names_the_field_without_exposing_its_contents() {
    let state =
        |message| json!({"headless":json!({"mode":"NORMAL", "message":message}).to_string()});
    let tape = Tape::replay(vec![Node::Check {
        value: state("private"),
    }]);
    let error = tape.check(&state("changed")).unwrap_err();
    assert_eq!(error.to_string(), "replay logical message diverged");
}

#[test]
fn with_sink_installs_a_sink_that_emit_reaches() {
    let probe = Probe::new(true);
    let tape = Tape::with_sink(probe.clone());
    tape.seed(&json!({"s": 1})).unwrap();
    assert_eq!(probe.count(|n| matches!(n, Node::Seed { .. })), 1);
    // a tape without a sink records nothing and still succeeds
    let bare = Tape::new();
    bare.seed(&json!({"s": 1})).unwrap();
    bare.finish().unwrap();
}

#[test]
fn captures_follows_the_sinks_capture_setting_both_ways() {
    let probe = Probe::new(true);
    let tape = Tape::with_sink(probe.clone());
    assert!(tape.observes());
    probe.captures.set(false);
    assert!(!tape.observes());
    assert!(!Tape::new().observes(), "no sink, nothing observed");
}

#[test]
fn emit_records_content_only_while_the_sink_captures() {
    let probe = Probe::new(false);
    let tape = Tape::with_sink(probe.clone());
    tape.finish().unwrap();
    assert_eq!(probe.nodes.borrow().len(), 0, "not capturing: End dropped");

    let probe = Probe::new(true);
    let tape = Tape::with_sink(probe.clone());
    tape.finish().unwrap();
    assert_eq!(probe.count(|n| matches!(n, Node::End)), 1);
}

#[test]
fn emit_records_the_opaque_marker_even_when_capture_is_off() {
    let probe = Probe::new(false);
    let tape = Tape::with_sink(probe.clone());
    tape.omit_content("private").unwrap();
    assert_eq!(probe.count(|n| matches!(n, Node::Opaque { .. })), 1);
}

#[test]
fn omit_content_marks_once_stops_capture_and_blocks_later_content() {
    let probe = Probe::new(true);
    let tape = Tape::with_sink(probe.clone());
    assert!(!tape.content_omitted());
    tape.omit_content("private").unwrap();
    tape.omit_content("private").unwrap();
    assert!(tape.content_omitted());
    assert_eq!(probe.count(|n| matches!(n, Node::Opaque { .. })), 1);
    assert_eq!(probe.stops.get(), 1, "capture stops once");
    // content after the boundary is withheld, the End still lands
    probe.captures.set(true);
    assert!(!tape.observes());
    tape.seed(&json!(1)).unwrap();
    assert_eq!(probe.count(|n| matches!(n, Node::Seed { .. })), 0);
    tape.finish().unwrap();
    assert_eq!(probe.count(|n| matches!(n, Node::End)), 1);
}

#[test]
fn omit_content_is_refused_in_replay_and_after_a_fault() {
    let replaying = Tape::replay(vec![]);
    refused(
        replaying.omit_content("private"),
        "unrecorded private boundary",
    );
    let tape = Tape::new();
    tape.set_tick(Tick {
        monotonic_ms: 5,
        unix_seconds: 0,
    })
    .unwrap();
    assert!(tape.set_tick(Tick::default()).is_err());
    assert!(tape.omit_content("private").is_err());
    assert!(!tape.content_omitted());
}

#[cfg(feature = "test-support")]
#[test]
fn a_fixture_tape_records_its_own_nodes_and_never_stops_a_sink() {
    let tape = Tape::fixture(|_, _| Ok(json!(null)));
    tape.omit_content("private").unwrap();
    assert!(matches!(
        tape.fixture_nodes().as_slice(),
        [Node::Opaque { .. }]
    ));
    assert!(!tape.observes(), "opaque beats the fixture");
    assert!(Tape::fixture(|_, _| Ok(json!(null))).observes());
}

#[test]
fn a_tick_converts_unix_seconds_to_milliseconds() {
    let at = |unix_seconds| Tick {
        monotonic_ms: 9,
        unix_seconds,
    };
    assert_eq!(at(0).unix_ms(), 0);
    assert_eq!(at(3).unix_ms(), 3000);
    assert_eq!(at(1_700_000_000).unix_ms(), 1_700_000_000_000);
    // before 1970 is clamped, and a huge value saturates
    assert_eq!(at(-5).unix_ms(), 0);
    assert_eq!(at(i64::MAX).unix_ms(), u64::MAX);
}

#[test]
fn sample_tick_takes_the_host_clock_but_never_runs_backwards() {
    let probe = Probe::new(true);
    let tape = Tape::with_sink(probe.clone());
    let sampled = tape.sample_tick();
    assert_eq!(sampled, probe.host);
    tape.set_tick(Tick {
        monotonic_ms: 80,
        unix_seconds: 7,
    })
    .unwrap();
    let sampled = tape.sample_tick();
    assert_eq!(sampled.monotonic_ms, 80);
    assert_eq!(sampled.unix_seconds, 1_000);
    // without a sink the logical clock answers
    assert_eq!(Tape::new().sample_tick(), Tick::default());
}
