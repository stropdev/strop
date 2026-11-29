//! Indent resolution for opened documents (indent detection RFC): the
//! sources a document's indent can come from, strongest first, resolved
//! per property by `strop_kernel::indent::resolve`.

use super::Editor;
use crate::config::IndentStyle;
use crate::editor::document::{Indent, IndentSource};
use strop_core::id::DocumentId;
use strop_kernel::indent::{self, Say, Style, Verdict};
use strop_syntax::indent_defaults::{IndentDefault, RowStyle};

/// What each index of the `sources` slice is, and the fallback after them.
const SOURCES: [IndentSource; 5] = [
    IndentSource::Manual,
    IndentSource::Detected,
    IndentSource::LanguageConfig,
    IndentSource::Language,
    IndentSource::Configured,
];

const SILENT: Say = Say {
    style: None,
    width: None,
    tab: None,
};

fn kernel_style(style: IndentStyle) -> Style {
    match style {
        IndentStyle::Spaces => Style::Spaces,
        IndentStyle::Tabs => Style::Tabs,
    }
}

fn config_style(style: Style) -> IndentStyle {
    match style {
        Style::Spaces => IndentStyle::Spaces,
        Style::Tabs => IndentStyle::Tabs,
    }
}

/// A width the configuration holds to 1–16, as the kernel's `u32`.
fn columns(width: usize) -> u32 {
    u32::try_from(width).unwrap_or(u32::MAX)
}

impl Editor {
    /// Re-resolve every open document (config lands after the startup
    /// buffer's construction in main).
    pub fn reresolve_indents(&mut self) {
        let ids: Vec<_> = self.docs.iter().map(|(id, _)| id).collect();
        for id in ids {
            self.resolve_indent_for(id);
        }
    }

    /// Indent resolution (indent detection RFC), per property, strongest
    /// first: `:tab-size`/`:indent-style` on the buffer, the file's lines
    /// (unless `indent_detect` is off or the language's row says not to),
    /// `[language.<name>]`, the built-in language row, then the flat
    /// `tab_size`/`indent_style`. Overrides live on the document, so
    /// reloads and config refreshes preserve them.
    pub(crate) fn resolve_indent_for(&mut self, document: DocumentId) {
        let Some(doc) = self.docs.get(document) else {
            return;
        };
        let row =
            strop_syntax::indent_defaults::indent_row(doc.syntax_path(), doc.syntax_language());
        let builtin = row.map_or(IndentDefault::Configured, |row| row.default);
        let consult = self.config.indent_detect
            && !matches!(
                builtin,
                IndentDefault::Row {
                    consult_content: false,
                    ..
                }
            );
        let manual = Say {
            style: doc.indent_override.style.map(kernel_style),
            width: doc.indent_override.width.map(columns),
            tab: doc.indent_override.width.map(columns),
        };
        let detected = match doc.detection.map(|detection| detection.verdict) {
            Some(_) if !consult => SILENT,
            Some(Verdict::Tabs) => Say {
                style: Some(Style::Tabs),
                ..SILENT
            },
            Some(Verdict::Spaces { width }) => Say {
                style: Some(Style::Spaces),
                width: Some(width),
                tab: None,
            },
            Some(Verdict::SpacesAndTabs { width }) => Say {
                style: Some(Style::Spaces),
                width: Some(width),
                tab: Some(8),
            },
            Some(Verdict::Unknown) | None => SILENT,
        };
        let configured = row
            .and_then(|row| self.config.language.get(row.name))
            .map_or(SILENT, |language| Say {
                style: language.indent_style.map(kernel_style),
                width: language.tab_size.map(columns),
                tab: language.tab_size.map(columns),
            });
        let language = match builtin {
            IndentDefault::Row { style, width, .. } => Say {
                style: Some(match style {
                    RowStyle::Spaces => Style::Spaces,
                    RowStyle::Tabs => Style::Tabs,
                }),
                width,
                tab: None,
            },
            IndentDefault::Configured => SILENT,
        };
        let resolved = indent::resolve(
            &[manual, detected, configured, language],
            kernel_style(self.config.indent_style),
            columns(self.config.tab_size),
        );
        let Some(doc) = self.docs.get_mut(document) else {
            return;
        };
        doc.indent = Indent {
            style: config_style(resolved.style),
            width: resolved.width as usize,
            style_source: SOURCES[resolved.from[0]],
            width_source: SOURCES[resolved.from[1]],
        };
    }
}
