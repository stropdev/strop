//! Structural oracle adapter over the active document's synchronous
//! `strop_syntax::SyntaxTree` (#351).
//!
//! Kept as a free helper rather than an `impl Editor` method so the
//! engine's `impl Editor` budget stays flat while `resolved_many`,
//! `resolved_plan`, and Visual text-object selection share one oracle.

use ropey::Rope;
use strop_grammar::{StructuralObject, StructuralOracle};
use strop_syntax::{textobjects, Queries, SyntaxTree};

use crate::editor::Editor;

pub(crate) struct TreeOracle<'a> {
    tree: &'a SyntaxTree,
    rope: Rope,
    queries: &'a Queries,
}

impl StructuralOracle for TreeOracle<'_> {
    fn object_range(
        &self,
        object: StructuralObject,
        inner: bool,
        cursor: usize,
        count: usize,
    ) -> Option<(usize, usize)> {
        let kind = match object {
            StructuralObject::Function => textobjects::TextObjectKind::Function,
            StructuralObject::Class => textobjects::TextObjectKind::Class,
            StructuralObject::Argument => textobjects::TextObjectKind::Parameter,
            StructuralObject::Comment => textobjects::TextObjectKind::Comment,
        };
        textobjects::object_range(
            self.tree,
            &self.rope,
            self.queries,
            kind,
            inner,
            cursor,
            count,
        )
    }

    fn function_motion(
        &self,
        backward: bool,
        end: bool,
        cursor: usize,
        count: usize,
    ) -> Option<usize> {
        textobjects::function_motion(
            self.tree,
            &self.rope,
            self.queries,
            backward,
            end,
            cursor,
            count,
        )
    }
}

pub(crate) fn tree_oracle(editor: &Editor) -> Option<TreeOracle<'_>> {
    let tree = editor.syntax_tree(editor.current())?;
    Some(TreeOracle {
        tree,
        rope: editor.buf().snapshot(),
        queries: &editor.analysis.queries,
    })
}
