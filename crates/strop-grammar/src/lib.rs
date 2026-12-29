//! strop-grammar: the pure operator-pending resolver (0001 §5.2) and
//! the compiled search query (0031 R5).
//!
//! One resolver, two consumers: the app executes what this resolves, the
//! renderer previews what this resolves. No UI code in here, ever.
#![deny(unreachable_pub)]

mod parse;
mod query;
mod resolve;
mod tables;
#[cfg(test)]
mod tests;

pub use parse::{expects_pair, parse, PairSlot};
pub use query::{
    compile_project, search_all, search_backward, search_forward, search_visit,
    search_visit_captures, search_visit_captures_until, CompiledQuery, QueryError, SearchMatch,
};
pub use resolve::{
    cursor_after, cursor_after_refusal, delimiter_pair, find_character, is_keyword, literal_from,
    matching_delimiter_at, plan, plan_with_oracle, resolve, resolve_many, resolve_many_cancellable,
    resolve_many_with_oracle, resolve_with_oracle, select_object, select_object_with_oracle,
    word_run, ActionPlan, MatchCancelled, ObjectSelection, PlannedTarget, StructuralObject,
    StructuralOracle,
};

pub use tables::{object, pair, ObjectRow, PairRow, OBJECTS, PAIRS};
pub use types::*;
mod types;
pub mod user_keys;
