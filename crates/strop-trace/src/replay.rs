//! The forensic tape: one ordered record stream that makes a full-content
//! trace replayable. The tape is owned by the UI thread and never cloned
//! into workers; the diagnostic logger stays the only disk writer.
//!
//! Record kinds:
//! - `Seed` — the pure startup state a replay is reconstructed from.
//! - `Action` — one external input, service delivery, frame or shutdown
//!   step, stamped with a logical clock, emitted immediately before the
//!   reducer/render work runs.
//! - `Request` — admission of an asynchronous native launch. The owner
//!   (ticket, stamps, loading state) is installed BEFORE the tape sees
//!   the request; the tape only decides whether the native launch runs.
//! - `Call` — a synchronous outside observation, including failures.
//! - `Check` — a state observation both modes must reproduce exactly.
//! - `End` — the deliberate end of the recording.
//!
//! Replay consumes `Request`/`Call`/`Check` synchronously inside the same
//! production code that produced them, so divergence is detected at the
//! exact producer, never patched over. Any failure is sticky: the tape
//! refuses all further work until `healthy()` clears it (it never does).
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Node {
    Seed {
        value: Value,
    },
    Action {
        tick: Tick,
        value: Value,
    },
    Request {
        operation: String,
        arguments: Value,
    },
    Call {
        operation: String,
        arguments: Value,
        result: Value,
    },
    Check {
        value: Value,
    },
    /// Deliberately omitted private data makes this capture non-replayable.
    Opaque {
        scope: String,
    },
    End,
}

/// The logical clock actions carry. Monotonic milliseconds order events;
/// unix seconds feed age computations so replay needs no wall clock.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tick {
    pub monotonic_ms: u64,
    pub unix_seconds: i64,
}

impl Tick {
    /// Wall-clock milliseconds, at second resolution; before 1970 is 0.
    pub fn unix_ms(&self) -> u64 {
        u64::try_from(self.unix_seconds)
            .unwrap_or(0)
            .saturating_mul(1000)
    }
}

enum Mode {
    Live,
    Replay(VecDeque<Node>),
}

/// Where a live tape writes and reads the host: the recorder's capture state, its
/// records and the host clock. The tape owns none of them; `strop-trace-io` supplies a
/// sink backed by the process capture, and a tape without a sink records nothing.
pub trait TapeSink {
    /// Whether full-content capture is on.
    fn captures_content(&self) -> bool;
    /// Record one node (chunked by the recorder when it exceeds a record).
    fn record_node(&self, node: &Node);
    /// A declared private boundary ends content collection, not diagnostics.
    fn stop_content_capture(&self);
    /// End the capture visibly: a value beyond the assembled bound, a writer failure.
    fn mark_incomplete(&self, message: &'static str);
    /// The host clock: milliseconds since the capture began, and wall-clock seconds.
    fn host_tick(&self) -> Tick;
}

pub struct Tape {
    mode: RefCell<Mode>,
    fault: Cell<Option<&'static str>>,
    tick: Cell<Tick>,
    finished: Cell<bool>,
    opaque: Cell<bool>,
    sink: Option<Rc<dyn TapeSink>>,
    #[cfg(feature = "test-support")]
    fixture: Option<Fixture>,
}

#[cfg(feature = "test-support")]
type FixtureResponder = dyn Fn(&str, &Value) -> io::Result<Value>;

#[cfg(feature = "test-support")]
struct Fixture {
    nodes: RefCell<Vec<Node>>,
    respond: Box<FixtureResponder>,
}

impl Default for Tape {
    fn default() -> Self {
        Self::live()
    }
}

impl Tape {
    /// A live tape: native launches run, and every record is emitted to the
    /// diagnostic sink while full-content capture is on.
    pub(crate) fn live() -> Self {
        Self {
            mode: RefCell::new(Mode::Live),
            fault: Cell::new(None),
            tick: Cell::new(Tick::default()),
            finished: Cell::new(false),
            opaque: Cell::new(false),
            sink: None,
            #[cfg(feature = "test-support")]
            fixture: None,
        }
    }

    /// A live tape whose records and clock go through `sink`.
    pub fn with_sink(sink: Rc<dyn TapeSink>) -> Self {
        Self {
            sink: Some(sink),
            ..Self::live()
        }
    }

    /// Alias of [`Tape::live`] matching the plain-constructor call sites
    /// Main wires into `Editor::new_in`.
    pub fn new() -> Self {
        Self::live()
    }

    /// A replay tape over recorded nodes. It never consults the host.
    pub fn replay(nodes: Vec<Node>) -> Self {
        let opaque = nodes.iter().any(|node| matches!(node, Node::Opaque { .. }));
        Self {
            mode: RefCell::new(Mode::Replay(nodes.into())),
            fault: Cell::new(opaque.then_some("replay unavailable: private content was omitted")),
            ..Self::live()
        }
    }

    /// A hermetic fixture recorder (tests only): `request` suppresses native
    /// launches and `call` is answered by `respond`, so recorded tapes are
    /// built without any process, filesystem or network access.
    #[cfg(feature = "test-support")]
    pub fn fixture(respond: impl Fn(&str, &Value) -> io::Result<Value> + 'static) -> Self {
        Self {
            fixture: Some(Fixture {
                nodes: RefCell::new(Vec::new()),
                respond: Box::new(respond),
            }),
            ..Self::live()
        }
    }

    /// The nodes a fixture recorded, for `Tape::replay` round-trips.
    #[cfg(feature = "test-support")]
    pub fn fixture_nodes(&self) -> Vec<Node> {
        self.fixture
            .as_ref()
            .expect("fixture recorder")
            .nodes
            .borrow()
            .clone()
    }

    #[cfg(feature = "test-support")]
    fn has_fixture(&self) -> bool {
        self.fixture.is_some()
    }

    #[cfg(not(feature = "test-support"))]
    fn has_fixture(&self) -> bool {
        false
    }

    pub fn is_replay(&self) -> bool {
        matches!(&*self.mode.borrow(), Mode::Replay(_))
    }

    /// Expensive state construction is lazy when neither recording nor replaying.
    pub fn observes(&self) -> bool {
        self.is_replay() || self.captures()
    }

    pub fn content_omitted(&self) -> bool {
        self.opaque.get()
    }

    /// Classify a private boundary before action/value serialization. Live
    /// execution continues, but missing history can never pass forensic replay.
    pub fn omit_content(&self, scope: &'static str) -> io::Result<()> {
        self.healthy()?;
        if self.is_replay() {
            return self.fail("replay entered an unrecorded private boundary");
        }
        if !self.opaque.replace(true) {
            self.emit(&Node::Opaque {
                scope: scope.into(),
            });
            if !self.has_fixture() {
                if let Some(sink) = &self.sink {
                    sink.stop_content_capture();
                }
            }
        }
        Ok(())
    }

    /// Only the live adapter samples the host clock. Fixtures and replay use
    /// their explicit tick; reducers consume now() and never consult wall time.
    pub fn sample_tick(&self) -> Tick {
        if self.is_replay() || self.has_fixture() {
            return self.now();
        }
        let Some(sink) = &self.sink else {
            return self.now();
        };
        let host = sink.host_tick();
        Tick {
            monotonic_ms: host.monotonic_ms.max(self.now().monotonic_ms),
            unix_seconds: host.unix_seconds,
        }
    }

    pub fn now(&self) -> Tick {
        self.tick.get()
    }

    pub fn set_tick(&self, tick: Tick) -> io::Result<()> {
        if tick.monotonic_ms < self.tick.get().monotonic_ms {
            return self.fail("clock moved backwards");
        }
        self.tick.set(tick);
        Ok(())
    }

    fn fail<T>(&self, message: &'static str) -> io::Result<T> {
        if self.fault.get().is_none() {
            self.fault.set(Some(message));
        }
        Err(io::Error::other(message))
    }

    /// The first failure stays put until the tape is dropped.
    pub fn healthy(&self) -> io::Result<()> {
        match self.fault.get() {
            Some(message) => Err(io::Error::other(message)),
            None => Ok(()),
        }
    }

    fn pop(&self) -> io::Result<Node> {
        self.healthy()?;
        let node = match &mut *self.mode.borrow_mut() {
            Mode::Replay(nodes) => nodes.pop_front(),
            Mode::Live => None,
        };
        node.ok_or_else(|| {
            if self.fault.get().is_none() {
                self.fault.set(Some("unexpected end of replay"));
            }
            io::Error::other("unexpected end of replay")
        })
    }

    fn captures(&self) -> bool {
        if self.opaque.get() {
            return false;
        }
        if self.has_fixture() {
            return true;
        }
        self.sink
            .as_ref()
            .is_some_and(|sink| sink.captures_content())
    }

    fn emit(&self, node: &Node) {
        if self.opaque.get() && !matches!(node, Node::Opaque { .. } | Node::End) {
            return;
        }
        #[cfg(feature = "test-support")]
        if let Some(fixture) = &self.fixture {
            fixture.nodes.borrow_mut().push(node.clone());
            return;
        }
        if let Some(sink) = &self.sink {
            if sink.captures_content() || matches!(node, Node::Opaque { .. }) {
                sink.record_node(node);
            }
        }
    }

    /// Serialize through a bounded encoder sized to the assembled-value
    /// bound: admission chunks whatever exceeds one record, and only a
    /// value beyond a whole capture still degrades the session.
    fn value<T: Serialize>(&self, value: &T) -> io::Result<Value> {
        let mut bytes = crate::bounded::Bytes::new(crate::chunk::MAX_VALUE_BYTES);
        if serde_json::to_writer(&mut bytes, value).is_err() {
            if self.is_replay() || self.has_fixture() {
                return self.fail("replay value exceeds capture bound");
            }
            // Live capture degrades honestly: the forensic stream is marked
            // incomplete and the session continues as a plain diagnostic log.
            if let Some(sink) = &self.sink {
                sink.mark_incomplete("forensic value exceeds cap or cannot serialize");
            }
            return Ok(Value::Null);
        }
        match serde_json::from_slice(&bytes.into_vec()) {
            Ok(value) => Ok(value),
            Err(_) => self.fail("encoded replay value cannot decode"),
        }
    }

    fn decode<T: DeserializeOwned>(&self, value: Value) -> io::Result<T> {
        serde_json::from_value(value).map_err(|_source| {
            if self.fault.get().is_none() {
                self.fault.set(Some("replay payload does not decode"));
            }
            io::Error::other("replay payload does not decode")
        })
    }

    /// Record the pure startup state. Live only, exactly once, before any
    /// `Action`.
    pub fn seed<S: Serialize>(&self, seed: &S) -> io::Result<()> {
        if self.is_replay() {
            return self.fail("live seed entered replay");
        }
        if self.finished.get() {
            return self.fail("recording finished");
        }
        if self.captures() {
            self.emit(&Node::Seed {
                value: self.value(seed)?,
            });
        }
        Ok(())
    }

    /// Replay-side seed consumption; must be the first record.
    pub fn take_seed<S: DeserializeOwned>(&self) -> io::Result<S> {
        match self.pop()? {
            Node::Seed { value } => self.decode(value),
            Node::Action { .. }
            | Node::Request { .. }
            | Node::Call { .. }
            | Node::Check { .. }
            | Node::Opaque { .. }
            | Node::End => self.fail("replay must start with seed"),
        }
    }

    /// Live drivers call this immediately BEFORE reducer or render work.
    pub fn action<A: Serialize>(&self, tick: Tick, action: &A) -> io::Result<()> {
        if self.is_replay() {
            return self.fail("live action entered replay");
        }
        if self.finished.get() {
            return self.fail("recording finished");
        }
        self.set_tick(tick)?;
        if self.captures() {
            self.emit(&Node::Action {
                tick,
                value: self.value(action)?,
            });
        }
        Ok(())
    }

    /// Replay driver: the next external action, or `None` at a clean `End`.
    /// Any unconsumed observation left in place is a hard failure.
    pub fn next<A: DeserializeOwned>(&self) -> io::Result<Option<A>> {
        match self.pop()? {
            Node::Action { tick, value } => {
                self.set_tick(tick)?;
                self.decode(value).map(Some)
            }
            Node::End => {
                let empty = matches!(&*self.mode.borrow(), Mode::Replay(nodes) if nodes.is_empty());
                if !empty {
                    return self.fail("records after replay end");
                }
                Ok(None)
            }
            Node::Seed { .. }
            | Node::Request { .. }
            | Node::Call { .. }
            | Node::Check { .. }
            | Node::Opaque { .. } => self.fail("unconsumed replay observation"),
        }
    }

    /// Asynchronous native launch admission. The identical request owner
    /// must ALREADY be installed; `true` grants the launch (live modes),
    /// `false` means a recorded request matched and the native side is
    /// suppressed. Replay never falls back to the host on mismatch.
    pub fn request<A: Serialize>(&self, operation: &str, arguments: &A) -> io::Result<bool> {
        self.healthy()?;
        if self.finished.get() && !self.is_replay() {
            return self.fail("recording finished");
        }
        if !self.is_replay() && !self.captures() && !self.has_fixture() {
            return Ok(true);
        }
        let arguments = self.value(arguments)?;
        #[cfg(feature = "test-support")]
        if self.fixture.is_some() {
            self.emit(&Node::Request {
                operation: operation.into(),
                arguments,
            });
            return Ok(false);
        }
        if self.is_replay() {
            match self.pop()? {
                Node::Request {
                    operation: expected,
                    arguments: wanted,
                } if expected == operation && wanted == arguments => Ok(false),
                Node::Seed { .. }
                | Node::Action { .. }
                | Node::Request { .. }
                | Node::Call { .. }
                | Node::Check { .. }
                | Node::Opaque { .. }
                | Node::End => self.fail("request identity or arguments diverged"),
            }
        } else {
            self.emit(&Node::Request {
                operation: operation.into(),
                arguments,
            });
            Ok(true)
        }
    }

    /// Synchronous outside observation. The closure must contain the
    /// ENTIRE native access including preflight (config/path probes);
    /// replay returns the recorded result, including `Err` shapes, and
    /// never invokes it.
    pub fn call<A: Serialize, R: Serialize + DeserializeOwned>(
        &self,
        operation: &str,
        arguments: &A,
        native: impl FnOnce() -> R,
    ) -> io::Result<R> {
        self.healthy()?;
        if self.finished.get() && !self.is_replay() {
            return self.fail("recording finished");
        }
        if !self.is_replay() && !self.captures() && !self.has_fixture() {
            return Ok(native());
        }
        let arguments = self.value(arguments)?;
        #[cfg(feature = "test-support")]
        if let Some(fixture) = &self.fixture {
            let result = match (fixture.respond)(operation, &arguments) {
                Ok(result) => result,
                Err(error) => {
                    if self.fault.get().is_none() {
                        self.fault.set(Some("fixture observation missing"));
                    }
                    return Err(error);
                }
            };
            self.emit(&Node::Call {
                operation: operation.into(),
                arguments,
                result: result.clone(),
            });
            return self.decode(result);
        }
        if self.is_replay() {
            match self.pop()? {
                Node::Call {
                    operation: expected,
                    arguments: wanted,
                    result,
                } if expected == operation && wanted == arguments => self.decode(result),
                Node::Seed { .. }
                | Node::Action { .. }
                | Node::Request { .. }
                | Node::Call { .. }
                | Node::Check { .. }
                | Node::Opaque { .. }
                | Node::End => self.fail("synchronous service call diverged"),
            }
        } else {
            let result = native();
            self.emit(&Node::Call {
                operation: operation.into(),
                arguments,
                result: self.value(&result)?,
            });
            Ok(result)
        }
    }

    /// Snapshot editor-owned queued observations at their delivery turn.
    /// Unlike native `call`, a hermetic recording fixture owns this queue
    /// and must drain it instead of asking the fixture for an OS response.
    /// Replay still consumes the captured result without touching the queue.
    pub fn observe_owned<A: Serialize, R: Serialize + DeserializeOwned>(
        &self,
        operation: &str,
        arguments: &A,
        observe: impl FnOnce() -> R,
    ) -> io::Result<R> {
        #[cfg(feature = "test-support")]
        if self.has_fixture() {
            self.healthy()?;
            if self.finished.get() {
                return self.fail("recording finished");
            }
            let arguments = self.value(arguments)?;
            let result = observe();
            self.emit(&Node::Call {
                operation: operation.into(),
                arguments,
                result: self.value(&result)?,
            });
            return Ok(result);
        }
        self.call(operation, arguments, observe)
    }

    /// Both modes must produce this observation bit-for-bit.
    pub fn check<C: Serialize>(&self, state: &C) -> io::Result<()> {
        self.healthy()?;
        if self.finished.get() && !self.is_replay() {
            return self.fail("recording finished");
        }
        if !self.is_replay() && !self.captures() {
            return Ok(());
        }
        let value = self.value(state)?;
        if self.is_replay() {
            match self.pop()? {
                Node::Check { value: expected } if value == expected => Ok(()),
                Node::Check { value: expected } => {
                    // Never print captured values (documents, registers,
                    // paths or terminal output). The first differing
                    // schema-owned field is enough to locate the
                    // producer without leaking the private observation.
                    let reason = [
                        ("documents", "replay documents diverged"),
                        ("panes", "replay panes diverged"),
                        ("mru", "replay buffer order diverged"),
                        ("active", "replay active pane diverged"),
                        ("mode", "replay editor mode diverged"),
                        ("quit", "replay quit state diverged"),
                        ("message", "replay status message diverged"),
                        ("headless", "replay logical state diverged"),
                        ("hover", "replay hover state diverged"),
                        ("hunks", "replay hunk state diverged"),
                        ("staged_hunks", "replay staged hunks diverged"),
                        ("picker_items", "replay picker state diverged"),
                        ("columns", "replay frame columns diverged"),
                        ("rows", "replay frame rows diverged"),
                        ("cursor", "replay frame cursor diverged"),
                        ("cells", "replay private frame cells diverged"),
                    ]
                    .into_iter()
                    .find(|(field, _)| expected.get(field) != value.get(field))
                    .map_or("editor state diverged", |(_, reason)| reason);
                    let nested = if reason == "replay logical state diverged" {
                        expected
                            .get("headless")
                            .and_then(Value::as_str)
                            .zip(value.get("headless").and_then(Value::as_str))
                            .and_then(|(left, right)| {
                                serde_json::from_str::<Value>(left)
                                    .ok()
                                    .zip(serde_json::from_str::<Value>(right).ok())
                            })
                    } else {
                        None
                    };
                    if let Some((left, right)) = nested {
                        let reason = [
                            ("mode", "replay logical mode diverged"),
                            ("cursor", "replay logical cursor diverged"),
                            ("line", "replay logical line diverged"),
                            ("col", "replay logical column diverged"),
                            ("pending", "replay pending input diverged"),
                            ("message", "replay logical message diverged"),
                            ("extra_cursors", "replay selection state diverged"),
                            ("panes", "replay logical panes diverged"),
                            ("active_pane", "replay logical active pane diverged"),
                            ("picker", "replay logical picker diverged"),
                            ("picker_input", "replay picker input diverged"),
                            ("picker_items", "replay picker count diverged"),
                            ("picker_streaming", "replay picker stream diverged"),
                            ("register", "replay register state diverged"),
                            ("dirty", "replay dirty state diverged"),
                            ("terminal", "replay terminal state diverged"),
                            ("should_quit", "replay logical quit diverged"),
                            ("documents", "replay logical documents diverged"),
                        ]
                        .into_iter()
                        .find(|(field, _)| left.get(field) != right.get(field))
                        .map_or(reason, |(_, reason)| reason);
                        return self.fail(reason);
                    }
                    self.fail(reason)
                }
                Node::Seed { .. }
                | Node::Action { .. }
                | Node::Request { .. }
                | Node::Call { .. }
                | Node::Opaque { .. }
                | Node::End => self.fail("editor state diverged"),
            }
        } else {
            self.emit(&Node::Check { value });
            Ok(())
        }
    }

    /// Deliberate recording end. Live only; a replayed tape ends itself.
    pub fn finish(&self) -> io::Result<()> {
        self.healthy()?;
        if self.is_replay() {
            return self.fail("live finish entered replay");
        }
        if self.finished.get() {
            return self.fail("recording finished");
        }
        self.finished.set(true);
        self.emit(&Node::End);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
}
