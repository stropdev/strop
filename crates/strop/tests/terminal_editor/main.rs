mod completion;
mod conformance;
mod folder;
mod git;
mod harness;
mod journeys;
mod mixed_fixture;
mod mixed_search;
mod mixed_symbols;
mod mixed_work;
mod mouse;
mod perf;
#[cfg(feature = "terminal")]
mod real_terminal;

#[path = "../conformance/scenario.rs"]
mod scenario;

pub(crate) use harness::*;
pub(crate) use perf::benchmark_binary;
