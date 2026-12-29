//! Editor methods for filename drafts (`#501`): pure draft state lives in
//! `crate::world::draft`.

mod editing;
mod registers;
#[cfg(test)]
mod tests;

use super::*;
pub(crate) use crate::world::draft::{
    compile, Draft, EditIntent, FileRegister, Origin, Phase, RegisterEntry, RowChange, Stamp,
    OVER_LIMIT, ROW_LIMIT,
};
use std::sync::Arc;
