//! Picker acceptance: open the selected file and preserve coordinate domains.
use super::super::Editor;
use crate::reducers::files::io::{OpenDestination, OpenIntent};
use strop_core::workspace::ResourceLocation;
use strop_picker::Payload;

impl Editor {
    pub(crate) fn accept_picker(
        &mut self,
        payload: Payload,
        context: Option<strop_lsp::ReplyContext>,
        destination: OpenDestination,
    ) {
        match payload {
            Payload::WorkspaceRoot(root) => match self.select_root(root) {
                Ok(_) => self.world.message = "project root selected".into(),
                Err(error) => self.world.message = error.to_string(),
            },
            Payload::RemoteDirectory(directory) => self.request_target(
                crate::files::FileTarget::Remote(directory.into()),
                super::super::io::OpenIntent::Browse,
            ),
            Payload::RemoteConnect(Some(location)) => self.request_target(
                crate::files::FileTarget::Remote(location),
                super::super::io::OpenIntent::RemoteDestination,
            ),
            Payload::RemoteConnect(None) => self.open_remote_address(),
            // A jumplist menu entry: record the present position first,
            // so ctrl-o after the picker jump returns here (0047 §2).
            Payload::Jump { document, offset } => self.accept_jump(document, offset, destination),
            // Indentation choices retain a captured source owner and are
            // handled before closing the selector, never against current focus.
            Payload::IndentChoice(_) => {
                self.world.message = "indentation choice requires its original selector".into()
            }
            // Theme rows apply through their own selector, never the
            // generic accept path (same owner rule as indentation).
            Payload::ThemeChoice(_) => {
                self.world.message = "theme choice requires its original selector".into()
            }
            Payload::Action(_) => {
                self.world.message = "action choice requires its original list".into()
            }
            // Branch rows carry the typed filter text for the create
            // row: they are accepted by the branch picker itself.
            Payload::Branch(_) => {
                self.world.message = "branch choice requires its original list".into()
            }
            // A project status row (0063 §2): Enter browses the project
            // root as a directory — never a symbol location jump.
            Payload::ProjectStatus(root) => {
                self.request_open(root, super::super::io::OpenIntent::Browse);
            }
            Payload::File(_) => {
                self.world.message = "file choice requires its captured project scope".into()
            }
            Payload::Buffer(i) => {
                if (i != self.current() || destination != OpenDestination::Current)
                    && self.world.docs.get(i).is_some()
                {
                    self.begin_jump_in(destination);
                    self.switch_to(i);
                }
            }
            Payload::Symbol { .. } => {
                self.world.message = "symbol choice requires its original list".into();
            }
            Payload::Grep { .. } | Payload::Remote { .. } => {
                if context.is_some_and(|context| !self.lsp_context_fresh(&context)) {
                    return;
                }
                match location(&payload, context) {
                    Ok((location, intent)) => {
                        self.request_navigation_target(location, intent, destination)
                    }
                    Err(message) => self.world.message = message,
                }
            }
        }
    }
}

/// A location list carries the server's column units until landing. The
/// diagnostic list already has byte columns, including on a remote host.
pub(super) fn location(
    payload: &Payload,
    context: Option<strop_lsp::ReplyContext>,
) -> Result<(ResourceLocation, OpenIntent), String> {
    let (location, line, col) = match payload {
        Payload::Grep {
            location,
            line,
            col,
            ..
        } => (location.clone(), line, col),
        Payload::Remote {
            endpoint,
            path,
            line,
            col,
        } => (
            ResourceLocation::remote(endpoint.clone(), path.clone()),
            line,
            col,
        ),
        Payload::File(_)
        | Payload::Buffer(_)
        | Payload::Symbol { .. }
        | Payload::WorkspaceRoot(_)
        | Payload::RemoteDirectory(_)
        | Payload::RemoteConnect(_)
        | Payload::Action(_)
        | Payload::Jump { .. }
        | Payload::IndentChoice(_)
        | Payload::ThemeChoice(_)
        | Payload::ProjectStatus(_)
        | Payload::Branch(_) => return Err("result has no location".into()),
    };
    let line = strop_core::id::LineIndex::new(line.checked_sub(1).ok_or("invalid result line")?);
    let col = col.checked_sub(1).ok_or("invalid result column")?;
    let intent = match context {
        Some(context) => OpenIntent::LspLocation {
            context,
            position: strop_lsp::ServerPosition {
                line,
                column: strop_lsp::ServerColumn::new(col),
            },
        },
        None => OpenIntent::Grep {
            line,
            column: strop_core::id::ByteColumn::new(col),
        },
    };
    Ok((location, intent))
}
