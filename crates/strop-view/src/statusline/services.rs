//! The language-service badge (0088 §2 rule 4, U3): a 4-cell `LSP!` only
//! when a service has failed, `LSP?` when one was refused, a count when
//! several did — and nothing at all while services start or run. The
//! complete scoped list and reasons live in `:explain`.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use strop_engine::editor::paint_view::ServiceBadge;
use strop_engine::editor::LspPhase;

use crate::style::Tokens;

pub(super) fn width(badge: &ServiceBadge) -> usize {
    badge.text.chars().count()
}

pub(super) fn span<'a>(badge: &'a ServiceBadge, t: &Tokens) -> Span<'a> {
    let color = match badge.phase {
        LspPhase::Failed => t.error,
        LspPhase::Refused | LspPhase::Starting | LspPhase::Ready => t.warning,
    };
    Span::styled(
        badge.text.as_str(),
        Style::default().fg(color).add_modifier(Modifier::BOLD),
    )
}
