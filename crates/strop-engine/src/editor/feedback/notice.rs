//! Ephemeral presentation. Unlike a retained record, this owns no recovery
//! action and is visible only while the editor still says the same thing.
use strop_paint::{EchoKind, EchoView, KeyHint};

mod disk;
mod unsaved;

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
