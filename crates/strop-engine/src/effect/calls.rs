//! The reducer's synchronous questions to the host (`docs/specs/state.md`, `Ctx::calls`).
//!
//! A step that must observe the outside world (an environment value, a flag a reader thread
//! raised) asks through [`Calls`]. The answer is recorded on the tape live and replayed from it,
//! so a replay never reaches the host. [`Calls`] is object safe, so a feature module takes
//! `&dyn Calls` and never names the tape; [`dyn Calls::call`](Calls) is the typed front.

use std::io;

use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use strop_trace::replay::{Tape, Tick};

/// What a feature module may ask of its host while it reduces.
pub trait Calls {
    /// Observe `operation` once: live, `native` runs and its answer is recorded; in a replay the
    /// recorded answer is returned and `native` never runs.
    fn call_value(
        &self,
        operation: &str,
        arguments: &Value,
        native: &mut dyn FnMut() -> Value,
    ) -> io::Result<Value>;
    /// Admit one asynchronous native launch: `true` grants it (live), `false` means a recorded
    /// request matched and the native side is suppressed.
    fn request_value(&self, operation: &str, arguments: &Value) -> io::Result<bool>;
    /// [`Calls::call_value`] for a result the caller owns (a handle moved out of a mailbox): a
    /// fixture drains its own queue instead of answering from the fixture's responses.
    fn observe_owned_value(
        &self,
        operation: &str,
        arguments: &Value,
        observe: &mut dyn FnMut() -> Value,
    ) -> io::Result<Value>;
    /// Classify the next boundary as private: live execution goes on, but the recording no
    /// longer captures content, and a replay that reaches it fails.
    fn omit_content(&self, scope: &'static str) -> io::Result<()>;
    /// The action's logical time.
    fn now(&self) -> Tick;
    /// Whether this run replays a recording.
    fn is_replay(&self) -> bool;
}

impl Calls for Tape {
    fn call_value(
        &self,
        operation: &str,
        arguments: &Value,
        native: &mut dyn FnMut() -> Value,
    ) -> io::Result<Value> {
        self.call(operation, arguments, native)
    }
    fn request_value(&self, operation: &str, arguments: &Value) -> io::Result<bool> {
        self.request(operation, arguments)
    }
    fn observe_owned_value(
        &self,
        operation: &str,
        arguments: &Value,
        observe: &mut dyn FnMut() -> Value,
    ) -> io::Result<Value> {
        self.observe_owned(operation, arguments, observe)
    }
    fn omit_content(&self, scope: &'static str) -> io::Result<()> {
        Tape::omit_content(self, scope)
    }
    fn now(&self) -> Tick {
        Tape::now(self)
    }
    fn is_replay(&self) -> bool {
        Tape::is_replay(self)
    }
}

/// Run `native` once and keep what it returned: the tape records its JSON, but the caller gets
/// the value itself, not a copy decoded from the JSON (a handle shared with a mailbox stays
/// shared). In a replay `native` never runs and the answer is decoded from the recording.
fn observed<A: Serialize, R: Serialize + DeserializeOwned>(
    arguments: &A,
    native: impl FnOnce() -> R,
    ask: impl FnOnce(&Value, &mut dyn FnMut() -> Value) -> io::Result<Value>,
) -> io::Result<R> {
    let arguments = serde_json::to_value(arguments).map_err(io::Error::other)?;
    let mut native = Some(native);
    let mut kept = None;
    let mut unrecordable = None;
    let answer = ask(&arguments, &mut || {
        let Some(native) = native.take() else {
            return Value::Null; // a call observes once
        };
        let result = native();
        let recorded = serde_json::to_value(&result).unwrap_or_else(|error| {
            unrecordable = Some(error);
            Value::Null
        });
        kept = Some(result);
        recorded
    })?;
    if let Some(error) = unrecordable {
        return Err(io::Error::other(error));
    }
    match kept {
        Some(result) => Ok(result),
        None => serde_json::from_value(answer).map_err(io::Error::other),
    }
}

impl dyn Calls + '_ {
    /// [`Calls::call_value`] with the caller's own types. The tape records the same JSON it
    /// recorded when the tape was called directly.
    pub fn call<A: Serialize, R: Serialize + DeserializeOwned>(
        &self,
        operation: &str,
        arguments: &A,
        native: impl FnOnce() -> R,
    ) -> io::Result<R> {
        observed(arguments, native, |arguments, native| {
            self.call_value(operation, arguments, native)
        })
    }

    /// [`Calls::observe_owned_value`] with the caller's own types.
    pub fn observe_owned<A: Serialize, R: Serialize + DeserializeOwned>(
        &self,
        operation: &str,
        arguments: &A,
        observe: impl FnOnce() -> R,
    ) -> io::Result<R> {
        observed(arguments, observe, |arguments, observe| {
            self.observe_owned_value(operation, arguments, observe)
        })
    }

    /// [`Calls::request_value`] with the caller's own types.
    pub fn request<A: Serialize>(&self, operation: &str, arguments: &A) -> io::Result<bool> {
        let arguments = serde_json::to_value(arguments).map_err(io::Error::other)?;
        self.request_value(operation, &arguments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_call_answers_what_the_tape_answers_and_not_the_native_side() {
        let tape = Tape::fixture(|operation, _| {
            assert_eq!(operation, "probe");
            Ok(serde_json::json!(7))
        });
        let calls: &dyn Calls = &tape;
        let answer: u32 = calls
            .call("probe", &"asked", || unreachable!("a fixture answers"))
            .unwrap();
        assert_eq!(answer, 7);
        assert!(!calls.is_replay());
        assert_eq!(calls.now(), Tape::now(&tape));
    }

    #[test]
    fn a_live_call_returns_the_native_answer() {
        let tape = Tape::default();
        let calls: &dyn Calls = &tape;
        let answer: Option<String> = calls.call("probe", &(), || Some("x".to_owned())).unwrap();
        assert_eq!(answer.as_deref(), Some("x"));
    }

    #[test]
    fn an_owned_observation_keeps_the_value_it_observed() {
        let tape = Tape::default();
        let calls: &dyn Calls = &tape;
        let shared = std::sync::Arc::new(5_u32);
        let seen = std::sync::Arc::clone(&shared);
        let answer: std::sync::Arc<u32> = calls.observe_owned("probe", &(), move || seen).unwrap();
        assert!(
            std::sync::Arc::ptr_eq(&answer, &shared),
            "not a decoded copy"
        );
    }

    #[test]
    fn a_live_request_is_granted() {
        let tape = Tape::default();
        let calls: &dyn Calls = &tape;
        assert!(calls.request("probe", &(1, 2)).unwrap());
    }

    #[test]
    fn omitting_content_is_the_tapes_classification() {
        let tape = Tape::default();
        let calls: &dyn Calls = &tape;
        assert!(!tape.content_omitted());
        calls.omit_content("probe").unwrap();
        assert!(tape.content_omitted());
    }
}
