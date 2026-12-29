//! Insert intent distinguishes keys from verbatim accepted/pasted text (`#501`).

use strop_core::frontend_input::Key;

#[derive(Debug, Clone, Copy)]
pub enum InsertTargets {
    Primary,
    All,
}

#[derive(Debug, Clone)]
pub struct RelativeSnippetStop {
    pub(crate) index: u32,
    pub(crate) start_from_end: isize,
    pub(crate) end_from_end: isize,
}

#[derive(Debug, Clone)]
pub enum InsertStep {
    Key(Key),
    Literal {
        text: String,
        targets: InsertTargets,
    },
    Snippet(Vec<RelativeSnippetStop>),
}
