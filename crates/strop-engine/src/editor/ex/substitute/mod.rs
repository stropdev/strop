//! `:substitute`: one parsed specification and one pure plan for preview,
//! apply and confirm.
//!
//! Typed patterns use the buffer-search Vim-magic grammar and `/`'s case policy
//! (`\c` / `\C` and the `i` / `I` flags override it). Reusing a project
//! search keeps its compiled matcher and case mode.
//! The replacement is Vim's (`replace.rs`): `&`, `\1`, `~`, `\r`, `\u`….

mod confirm;
mod parse;
#[cfg(test)]
mod parse_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
use strop_core::Buffer;
use strop_core::Range;

use super::range::ExPattern;
use crate::editor::ex::*;
use crate::editor::Editor;
use crate::reducers::editing::resolution::ResolutionPurpose;
pub(crate) use crate::world::substitute::{
    plan, replace, Flags, SubstituteError, SubstituteSpec, SubstitutionPlan,
};
pub(crate) use crate::world::substitute::{SubstitutePreviewState, SubstitutionPreview};

pub(crate) use confirm::*;
pub(crate) use parse::*;

/// What `:&`, `&`, `g&` and `~` repeat.
#[derive(Debug, Clone)]
pub(crate) struct LastSubstitute {
    pattern: ExPattern,
    pub replacement: String,
    pub flags: Flags,
}

/// Read only the plan stamped for the exact current Ex body, source,
/// pane and saved cursors. Parsing happens before consulting that cache.
pub(crate) fn substitute_preview(editor: &Editor) -> Option<SubstitutePreviewState<'_>> {
    let prompt = editor.cmdline.line()?;
    let crate::world::cmdline::Context::Ex(origin) = prompt.context() else {
        return None;
    };
    if !editor.cmdline_origin_valid(origin)
        || editor.sels().extra_heads() != origin.pane.sels.extra_heads()
    {
        return Some(SubstitutePreviewState::Unavailable(
            "substitution source, cursor or focus changed".into(),
        ));
    }
    // parsed once per change of the line (cmdline/parsed.rs)
    let spec = match editor.cmdline.parsed.substitute.as_ref()? {
        Ok(spec) => spec,
        Err(error) if error.is_incomplete() => {
            return Some(SubstitutePreviewState::Incomplete(error.to_string()));
        }
        Err(error) => return Some(SubstitutePreviewState::Invalid(error.to_string())),
    };
    let cursors = origin.pane.sels.heads();
    if editor.substitution_is_large() && !editor.substitution_ready(spec, &cursors) {
        return Some(if editor.substitution_resolving(spec, &cursors) {
            SubstitutePreviewState::Resolving
        } else {
            SubstitutePreviewState::Unavailable("substitution resolver is unavailable".into())
        });
    }
    match editor.prepared_substitution(spec, &cursors) {
        Some(Ok(plan)) if plan.edits.is_empty() => Some(SubstitutePreviewState::NoTarget),
        Some(Ok(plan)) => {
            let top = origin.pane.view_top;
            let bottom = top.saturating_add(editor.view_rows());
            let above = plan.changed_lines.partition_point(|&line| line < top);
            let below = plan.changed_lines.len()
                - plan.changed_lines.partition_point(|&line| line < bottom);
            Some(SubstitutePreviewState::Ready(SubstitutionPreview {
                plan,
                above,
                below,
            }))
        }
        Some(Err(error)) => Some(SubstitutePreviewState::Unavailable(error.to_owned())),
        None => Some(SubstitutePreviewState::Unavailable(
            "substitution preview is not prepared".into(),
        )),
    }
}

/// `:s`, `:&`, `:&&`, `:~`: execute the same parsed spec through the
/// same plan the card showed.
pub(crate) fn ex_substitute(editor: &mut Editor, call: &super::ExCall<'_>) -> super::ExResult {
    let Some(form) = Form::of(call.name) else {
        return Ok(());
    };
    let line = editor.buf().line_of(editor.head());
    let spec = match parse_substitute(editor, form, call.range, line, call.arg) {
        Ok(spec) => spec,
        Err(error) => return Err(error.to_string()),
    };
    if spec.flags.confirm && editor.cmdline.ex.compound > 0 {
        // The question would have to stop a `:g` or `:normal` in the
        // middle of its one undo step.
        return Err("the c flag cannot ask inside :g or :normal".into());
    }
    remember_substitute(editor, &spec);
    let cursors = editor.all_cursors();
    // Confirmation scans incrementally in bounded steps so a large file
    // asks its first question without waiting for a whole-buffer scan.
    if spec.flags.confirm && !spec.flags.count_only {
        editor.analysis.resolution.cancel_preview();
        if let Some(cached) = editor.take_substitution(&spec, &cursors) {
            let plan = cached.map_err(|error| format!("substitution failed: {error}"))?;
            if plan.edits.is_empty() {
                if !spec.flags.quiet {
                    return Err(format!("pattern not found: {}", spec.pattern));
                }
                return Ok(());
            }
            begin_confirm(editor, plan);
            return Ok(());
        }
        return begin_confirm_spec(editor, spec);
    }
    // A compound command (`:g`, `:normal`) needs the answer now; a lone
    // `:s` on a large buffer resolves off the input path.
    let inline = editor.cmdline.ex.compound > 0;
    if !inline && editor.substitution_is_large() && !editor.substitution_ready(&spec, &cursors) {
        editor.defer_substitute(spec, cursors, ResolutionPurpose::Execute);
        return Ok(());
    }
    let plan = match editor.take_substitution(&spec, &cursors) {
        Some(Ok(plan)) => plan,
        Some(Err(error)) => {
            return Err(format!("substitution failed: {error}"));
        }
        None => match plan(editor.buf(), &spec) {
            Ok(plan) => plan,
            Err(error) => return Err(format!("substitution failed: {error}")),
        },
    };
    apply_substitution(editor, spec, plan)
}

pub(crate) fn execute_prepared_substitution(editor: &mut Editor, spec: SubstituteSpec) {
    let cursors = editor.all_cursors();
    match editor.take_substitution(&spec, &cursors) {
        Some(Ok(plan)) => {
            if let Err(error) = apply_substitution(editor, spec, plan) {
                editor.fail(error);
            }
        }
        Some(Err(error)) => editor.fail(format!("substitution failed: {error}")),
        None => editor.fail("substitution plan invalidated before apply".into()),
    }
}

fn apply_substitution(
    editor: &mut Editor,
    spec: SubstituteSpec,
    plan: SubstitutionPlan,
) -> super::ExResult {
    if plan.edits.is_empty() {
        if !spec.flags.quiet {
            return Err(format!("pattern not found: {}", spec.pattern));
        }
        return Ok(());
    }
    let hits = plan.edits.len();
    let lines = plan.changed_lines.len();
    if spec.flags.count_only {
        editor.world.message = format!(
            "{hits} match{} on {lines} line{}",
            if hits == 1 { "" } else { "es" },
            if lines == 1 { "" } else { "s" }
        );
        return Ok(());
    }
    if spec.flags.confirm {
        begin_confirm(editor, plan);
        return Ok(());
    }
    let start = editor.buf().line_start(spec.range.0);
    let old_end = editor.buf().line_end(spec.range.1);
    // The cursor lands on the last line a substitution touched: the
    // end of the last replacement, in the text as it will be.
    let (mut delta, mut landing) = (0isize, 0usize);
    for edit in &plan.edits {
        delta += edit.text.len() as isize - edit.range.len() as isize;
        landing = edit.range.end.get().saturating_add_signed(delta);
    }
    let previous_jumps = editor.view().jumps.clone();
    editor.push_jump();
    if let Err(error) = editor.apply(editor.current(), editor.buf().revision(), plan.edits, false) {
        editor.view_mut().jumps = previous_jumps;
        return Err(format!("substitution failed: {error}"));
    }
    let end = old_end
        .saturating_add_signed(delta)
        .min(editor.buf().len_bytes());
    ex_land(
        editor,
        editor.buf().line_of(landing.min(editor.buf().len_bytes())),
    );
    editor.flash(Range::charwise(start, end));
    editor.world.message = format!(
        "{hits} change{} on {lines} line{}",
        if hits == 1 { "" } else { "s" },
        if lines == 1 { "" } else { "s" }
    );
    Ok(())
}
