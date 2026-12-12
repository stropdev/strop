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
    fn now(&self) -> Tick {
        Tape::now(self)
    }
    fn is_replay(&self) -> bool {
        Tape::is_replay(self)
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
        let arguments = serde_json::to_value(arguments).map_err(io::Error::other)?;
        let mut native = Some(native);
        let mut unrecordable = None;
        let answer = self.call_value(operation, &arguments, &mut || {
            let Some(native) = native.take() else {
                return Value::Null; // a call observes once
            };
            serde_json::to_value(native()).unwrap_or_else(|error| {
                unrecordable = Some(error);
                Value::Null
            })
        })?;
        if let Some(error) = unrecordable {
            return Err(io::Error::other(error));
        }
        serde_json::from_value(answer).map_err(io::Error::other)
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
}
