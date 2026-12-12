use crate::query::FileSelectionPlan;
use std::path::Path;

/// Portable display/search spelling; the native path remains the I/O identity.
pub fn display_path(path: &Path) -> std::borrow::Cow<'_, str> {
    let value = path.to_string_lossy();
    if std::path::MAIN_SEPARATOR == '/' {
        value
    } else {
        std::borrow::Cow::Owned(value.replace(std::path::MAIN_SEPARATOR, "/"))
    }
}

/// Session/workspace visibility defaults (query qualifiers override).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionPolicy {
    /// Show unignored dotfiles/dotfolders.
    pub hidden: bool,
    /// Respect .gitignore/.ignore/.rgignore.
    pub respect_ignore: bool,
}

impl SelectionPolicy {
    /// The effective policy for one query: its explicit qualifiers win.
    pub fn effective(&self, plan: &FileSelectionPlan) -> SelectionPolicy {
        SelectionPolicy {
            hidden: plan.hidden.unwrap_or(self.hidden),
            // `ignored:include` INCLUDES ignored entries = do not respect
            // the ignore files; `ignored:exclude` respects them.
            respect_ignore: plan
                .ignored
                .map(|include| !include)
                .unwrap_or(self.respect_ignore),
        }
    }
}

/// The protected-path exclusion as rg argv fragments (`--glob !.git`…).
/// Shared by every rg invocation so no surface searches repository
/// internals by accident.
pub const RG_PROTECTED_ARGS: &[&str] = &["--glob", "!.git", "--glob", "!.git/**"];
