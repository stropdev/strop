//! Picker acceptance: open the selected file and preserve coordinate domains.
use super::super::{io::OpenDestination, Editor};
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
                Ok(_) => self.message = "project root selected".into(),
                Err(error) => self.message = error.to_string(),
            },
            Payload::RemoteDirectory(directory) => self.request_target(
                crate::files::FileTarget::Remote(directory.into()),
                super::super::io::OpenIntent::Browse,
            ),
            Payload::RemoteConnect => self.open_remote_address(),
            // A jumplist menu entry: record the present position first,
            // so ctrl-o after the picker jump returns here (0047 §2).
            Payload::Jump { document, offset } => {
                if self.docs.get(document).is_some() {
                    self.begin_jump_in(destination);
                    // accepting a menu entry is a new landing (0051 §7):
                    // deliberate placement, not a ctrl-o view restore
                    self.jump_land(document, offset);
                }
            }
            // Indentation choices retain a captured source owner and are
            // handled before closing the selector, never against current focus.
            Payload::IndentChoice(_) => {
                self.message = "indentation choice requires its original selector".into()
            }
            // Theme rows apply through their own selector, never the
            // generic accept path (same owner rule as indentation).
            Payload::ThemeChoice(_) => {
                self.message = "theme choice requires its original selector".into()
            }
            Payload::Action(_) => self.message = "action choice requires its original list".into(),
            // Branch rows carry the typed filter text for the create
            // row: they are accepted by the branch picker itself.
            Payload::Branch(_) => self.message = "branch choice requires its original list".into(),
            // A project status row (0063 §2): Enter browses the project
            // root as a directory — never a symbol location jump.
            Payload::ProjectStatus(root) => {
                self.request_open(root, super::super::io::OpenIntent::Browse);
            }
            Payload::File(_) => {
                self.message = "file choice requires its captured project scope".into()
            }
            Payload::Buffer(i) => {
                if (i != self.current() || destination != OpenDestination::Current)
                    && self.docs.get(i).is_some()
                {
                    self.begin_jump_in(destination);
                    self.switch_to(i);
                }
            }
            Payload::Symbol { .. } => {
                self.message = "symbol choice requires its original list".into();
            }
            Payload::Grep {
                location,
                line,
                col,
                ..
            } => {
                self.open_picker_location(location, line, col, context, destination);
            }
            // A remote hit routes through the endpoint's file identity
            // (0036): the analogous local path is never opened.
            Payload::Remote {
                endpoint,
                path,
                line,
                col,
            } => {
                self.open_picker_location(
                    strop_workspace::ResourceLocation::remote(endpoint, path),
                    line,
                    col,
                    context,
                    destination,
                );
            }
        }
    }
}
