//! Ephemeral status notices (`#501`, RFC D3 `World.status`).

use crate::view::{EchoKind, EchoView, KeyHint};
use crate::world::draft::PendingChanges;
use strop_core::frontend_input::Key;

/// Idle Normal-mode newcomer hints (#451): the keys stay unbound.
const NEWCOMER_EXITS: &[(Key, &str, &str, &str)] = &[
    (Key::CtrlC, "Ctrl-C does not quit", ":q", "quits"),
    (Key::CtrlQ, "Ctrl-Q does not quit", ":q", "quits"),
    (Key::CtrlS, "Ctrl-S does not save", ":w", "saves"),
];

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

    pub(crate) fn folder_pending(counts: PendingChanges) -> Option<Self> {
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

    pub(crate) fn newcomer_exit(key: Key) -> Option<Self> {
        let &(_, text, keys, label) = NEWCOMER_EXITS
            .iter()
            .find(|(bound, _, _, _)| *bound == key)?;
        Some(Self {
            kind: EchoKind::Info,
            text: text.into(),
            hints: vec![KeyHint {
                keys,
                label: label.into(),
                short: None,
                rank: 0,
            }],
            right: None,
            second: None,
        })
    }
}
