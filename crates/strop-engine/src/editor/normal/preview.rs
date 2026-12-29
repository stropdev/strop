//! normal/preview.rs — the pending-operation preview (0001 pillar 2).
//! The same typed command and saved origin feed preview and execution:
//! a search prompt composes with its operator exactly as typed.

use strop_core::Range;
use strop_grammar::{self as grammar, Parse};

use crate::editor::Editor;

impl Editor {
    /// The live preview: what would the pending keys do right now?
    /// The plan the executor would apply — every cursor's range (0014
    /// wave 3): the preview cannot lie. Query errors surface as `Err`
    /// (the modeline shows them); no operator or no origin means no
    /// preview at all.
    pub fn preview(&self) -> Result<Option<(Vec<Range>, String)>, String> {
        if let Some(state) = self.substitute_preview() {
            return match state {
                crate::editor::SubstitutePreviewState::Ready(preview) => {
                    Ok(Some((preview.ranges().collect(), preview.summary())))
                }
                crate::editor::SubstitutePreviewState::Invalid(error)
                | crate::editor::SubstitutePreviewState::Unavailable(error) => Err(error),
                crate::editor::SubstitutePreviewState::Resolving
                | crate::editor::SubstitutePreviewState::NoTarget
                | crate::editor::SubstitutePreviewState::Incomplete(_) => Ok(None),
            };
        }
        if self.cmdline_is_filter() {
            if let Some(Ok((first, last))) = self.cmdline_range() {
                let buf = self.buf();
                let start = buf.line_start(first);
                let end = if last < buf.last_content_line() {
                    buf.line_start(last.saturating_add(1))
                } else {
                    buf.len_bytes()
                };
                let count = last.saturating_add(1).saturating_sub(first);
                let summary = format!("filter {count} line{}", if count == 1 { "" } else { "s" });
                return Ok(Some((vec![Range::linewise(start, end)], summary)));
            }
        }
        if let Some(preview) = self.surround_preview()? {
            return Ok(Some(preview));
        }
        let Some((command, cursors)) = self.preview_command()? else {
            return Ok(None);
        };
        if command.op.is_none()
            || (self.resolution_is_large(&command) && !self.resolution_ready(&command, &cursors))
        {
            return Ok(None);
        }
        let resolved = self.resolved_many(&command, &cursors)?;
        let Some(Some(primary)) = resolved.first() else {
            return Ok(None);
        };
        let Some(plan) = self.resolved_plan(&command, &cursors)? else {
            return Ok(None);
        };
        Ok(Some((
            plan.targets.iter().map(|target| target.range).collect(),
            primary.spec.clone(),
        )))
    }

    /// A surround waiting for its last key shows what it will touch
    /// (pending-key cards RFC §3): after `mr(` the two delimiters every
    /// cursor will replace, from the same `Resolved::pair` execute edits;
    /// after `ms` and a motion, what every cursor will wrap.
    fn surround_preview(&self) -> Result<Option<(Vec<Range>, String)>, String> {
        if self.cmdline.line().is_some() || self.editing.walker.state.op.is_some() {
            return Ok(None);
        }
        let typed = self.editing.walker.prefix_display();
        let keys = match typed.strip_prefix("mr") {
            Some(from) if from.chars().count() == 1 => format!("md{from}"),
            _ => match typed.strip_prefix("ms") {
                Some(motion) if motion != "s" && grammar::expects_pair(&typed).is_some() => {
                    format!("y{motion}")
                }
                _ => return Ok(None),
            },
        };
        let Parse::Complete(mut command) = grammar::parse(&keys) else {
            return Ok(None);
        };
        command.count = self.editing.walker.state.count();
        let cursors = self.all_cursors();
        let resolved = self.resolved_many(&command, &cursors)?;
        let mut ranges = Vec::with_capacity(2 * resolved.len());
        let mut spec = None;
        for resolved in resolved.iter().flatten() {
            match resolved.pair {
                Some((open, close)) => ranges.extend([open, close]),
                None => ranges.push(resolved.range),
            }
            spec.get_or_insert_with(|| resolved.spec.clone());
        }
        Ok(spec.map(|spec| (ranges, spec)))
    }

    pub(crate) fn preview_is_resolving(&self) -> bool {
        let Ok(Some((command, cursors))) = self.preview_command() else {
            return false;
        };
        command.op.is_some()
            && self.resolution_is_large(&command)
            && !self.resolution_ready(&command, &cursors)
    }

    pub(crate) fn prepare_resolution_preview(&mut self) {
        if self.analysis.resolution.blocked()
            || self
                .cmdline
                .line()
                .is_some_and(|line| line.search().is_some())
        {
            return;
        }
        if let Some(prompt) = self.cmdline.line() {
            if let crate::world::cmdline::Context::Ex(origin) = prompt.context() {
                if !self.cmdline_origin_valid(origin) {
                    self.analysis.resolution.cancel_preview();
                    return;
                }
                let heads = origin.pane.sels.heads();
                match &self.cmdline.parsed.substitute {
                    Some(Ok(spec)) => {
                        self.prepare_substitute_resolution(spec.clone(), heads);
                    }
                    Some(Err(_)) | None => self.analysis.resolution.cancel_preview(),
                }
                return;
            }
        }
        match self.preview_command() {
            Ok(Some((command, cursors))) => {
                self.defer_resolution(
                    &command,
                    cursors,
                    super::super::resolution::ResolutionPurpose::Preview,
                );
            }
            Ok(None) => self.analysis.resolution.cancel_preview(),
            Err(error) => {
                self.analysis.resolution.cancel_preview();
                self.world.message = error;
            }
        }
    }

    fn preview_command(&self) -> Result<Option<(grammar::Command, Vec<usize>)>, String> {
        if let Some(prompt) = self.cmdline.line() {
            let Some((origin, state)) = prompt.search() else {
                return Ok(None);
            };
            if state.op.is_none() || !self.cmdline_origin_valid(origin) {
                return Ok(None);
            }
            let Some(command) = self.search_line_command(prompt, false)? else {
                return Ok(None);
            };
            Ok(Some((command, origin.pane.sels.heads())))
        } else {
            let Some((operator, motion)) = self.editing.walker.op_motion() else {
                return Ok(None);
            };
            let keys = operator.key().to_string() + motion;
            let mut command = match grammar::parse(&keys) {
                Parse::Complete(command) => command,
                Parse::QueryError(error) => return Err(error.to_string()),
                Parse::Incomplete | Parse::Invalid => return Ok(None),
            };
            command.count = self.editing.walker.state.count();
            command.register = self.editing.walker.state.register;
            if let std::borrow::Cow::Owned(bound) = super::bind::bind_command(self, &command)? {
                command = bound;
            }
            Ok(Some((command, self.all_cursors())))
        }
    }
}
