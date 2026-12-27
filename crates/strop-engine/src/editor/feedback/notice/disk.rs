//! External disk divergence notices (#1063): name the file and both ways out
//! when the buffer is current, so a person can either take the disk version or
//! keep their own buffer.
use super::{EchoKind, KeyHint, Notice};
use crate::editor::document::ExternalChange;

impl Notice {
    pub(in crate::editor) fn disk_change(
        label: &str,
        change: ExternalChange,
        current: bool,
    ) -> Self {
        let (text, hints) = match change {
            ExternalChange::Changed => (
                format!("{label} changed on disk; your edits are kept"),
                if current {
                    vec![
                        KeyHint {
                            keys: ":e!",
                            label: "take the disk".into(),
                            short: Some((":e!", "disk")),
                            rank: 0,
                        },
                        KeyHint {
                            keys: ":w!",
                            label: "keep yours".into(),
                            short: Some((":w!", "yours")),
                            rank: 1,
                        },
                    ]
                } else {
                    Vec::new()
                },
            ),
            ExternalChange::Deleted => (
                format!("{label} was deleted on disk; your buffer is kept"),
                if current {
                    vec![
                        KeyHint {
                            keys: ":w!",
                            label: "write it back".into(),
                            short: Some((":w!", "write")),
                            rank: 0,
                        },
                        KeyHint {
                            keys: ":bd!",
                            label: "drop buffer".into(),
                            short: Some((":bd!", "drop")),
                            rank: 1,
                        },
                    ]
                } else {
                    Vec::new()
                },
            ),
        };
        Self {
            kind: EchoKind::Warning,
            text,
            hints,
            right: None,
            second: None,
        }
    }
}
