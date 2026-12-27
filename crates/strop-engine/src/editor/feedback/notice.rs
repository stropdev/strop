//! Ephemeral presentation. Unlike a retained record, this owns no recovery
//! action and is visible only while the editor still says the same thing.
use strop_paint::{EchoKind, EchoView, KeyHint};

mod disk;
mod unsaved;

#[derive(Debug, Clone)]
pub(crate) struct Notice {
    pub kind: EchoKind,
    pub text: String,
    pub hints: Vec<KeyHint>,
    pub right: Option<String>,
    pub second: Option<String>,
}

impl Notice {
    pub(crate) fn view(&self) -> EchoView<'_> {
        EchoView {
            kind: self.kind,
            text: &self.text,
            hints: &self.hints,
            right: self.right.as_deref(),
            second: self.second.as_deref(),
        }
    }

    pub(crate) fn folder_pending(
        counts: crate::editor::filesystem::draft::PendingChanges,
    ) -> Option<Self> {
        let total = counts.total();
        if total == 0 {
            return None;
        }
        let mut parts = Vec::new();
        if counts.new > 0 {
            parts.push(format!("{} new", counts.new));
        }
        if counts.rename > 0 {
            parts.push(if counts.rename == 1 {
                "1 rename".to_string()
            } else {
                format!("{} renames", counts.rename)
            });
        }
        if counts.copy > 0 {
            parts.push(if counts.copy == 1 {
                "1 copy".to_string()
            } else {
                format!("{} copies", counts.copy)
            });
        }
        if counts.remove > 0 {
            parts.push(if counts.trash {
                format!("{} trash", counts.remove)
            } else if counts.remove == 1 {
                "1 delete".to_string()
            } else {
                format!("{} deletes", counts.remove)
            });
        }
        let lead = if total == 1 {
            "1 change waiting".to_string()
        } else {
            format!("{total} changes waiting")
        };
        Some(Self {
            kind: EchoKind::Message,
            text: format!("{lead}: {}", parts.join(", ")),
            hints: vec![
                KeyHint {
                    keys: ":w",
                    label: "review them".into(),
                    short: Some((":w", "review")),
                    rank: 0,
                },
                KeyHint {
                    keys: ":e!",
                    label: "drop them".into(),
                    short: Some((":e!", "drop")),
                    rank: 1,
                },
            ],
            right: None,
            second: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::{paint_view::echo_view, Editor};
    use strop_core::Buffer;

    #[test]
    fn a_later_message_or_key_cannot_inherit_the_previous_notice() {
        let mut editor = Editor::new(Buffer::from_text("line\n"));
        let text = "hit 3 of 30";
        let notice = || Notice {
            kind: EchoKind::Message,
            text: text.into(),
            hints: vec![KeyHint {
                keys: "]q",
                label: "next".into(),
                short: None,
                rank: 0,
            }],
            right: Some("3/30".into()),
            second: Some("result in another file".into()),
        };
        editor.say(notice());
        assert_eq!(editor.message(), text);
        assert_eq!(echo_view(&editor), Some(notice().view()));
        editor.message = "written".into();
        let view = echo_view(&editor).unwrap();
        assert_eq!(view.text, "written");
        assert!(view.hints.is_empty() && view.right.is_none() && view.second.is_none());
        editor.say(notice());
        editor.feed_text("l");
        editor.message = text.into();
        assert!(echo_view(&editor).unwrap().hints.is_empty());
        editor.fail(text.into());
        assert!(editor.message_failed());
        editor.say(notice());
        assert!(!editor.message_failed());
    }
}
