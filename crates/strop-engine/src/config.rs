//! Configuration (0005-lite): real TOML from day one, embedded defaults,
//! never bricks (0005 §2). This is the editor-facing config object: six
//! keys, from the defaults and the user file loaded at startup by
//! `strop_server::config` (#467, #500).
//!
//! `$XDG_CONFIG_HOME/strop/config.toml` (or ~/.config/strop/config.toml):
//! ```toml
//! tab_size = 4
//! indent_style = "spaces"   # or "tabs"
//! auto_format = true        # LSP format before :w (helix parity)
//! theme = "copper"          # built-in palette (:theme lists choices)
//! mouse = false             # leave the mouse to the terminal (`:set mouse=`)
//!
//! [completion]
//! auto_popup = true         # suggestions while typing; false keeps manual completion
//! ```
//!
//! A key that is not in the list (every key an earlier version had
//! included) is named in the message line once and ignored; the other
//! keys apply.
//!
//! LSP server config is a separate file with its own layering —
//! `languages.toml`, helix-shaped, owned by strop-lsp (0012): project
//! `.strop/languages.toml` > XDG > the embedded registry.

use serde::Deserialize;

/// Supported indent-width range (0051 R08): manual `:tab-size`
/// overrides AND the `tab_size` config value. Zero would make Tab a
/// no-op with a hangover of stale guides; huge values are allocation
/// and layout hazards — both are refused visibly, never clamped
/// silently.
pub(crate) const TAB_SIZE_MIN: usize = 1;
pub(crate) const TAB_SIZE_MAX: usize = 16;

/// Default maximum line width for `gq` prose/comment reflow (#1184).
pub const DEFAULT_TEXTWIDTH: usize = 80;

fn default_textwidth() -> usize {
    DEFAULT_TEXTWIDTH
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Indent unit width in spaces (`>>`, auto-indent, tab display): the
    /// default for a document whose lines and language show nothing.
    pub tab_size: usize,
    /// What auto-indent, `>>` and the Tab key emit when nothing else says.
    pub indent_style: IndentStyle,
    /// Format through the language server before writing (helix's
    /// auto-format). A formatter failure never blocks the write.
    pub auto_format: bool,
    /// Ask the terminal for mouse reports (mouse RFC): click, drag and
    /// the wheel go to the editor, Shift keeps the terminal's selection.
    /// Off requests nothing and leaves the mouse to the terminal.
    pub mouse: bool,
    /// Soft line-wrap (`:set wrap`, default false).
    #[serde(default)]
    pub wrap: bool,
    /// Break wrapped lines at word boundaries (`:set linebreak`, default false).
    #[serde(default)]
    pub linebreak: bool,
    /// Indent continuation rows of wrapped lines (`:set breakindent`, default false).
    #[serde(default)]
    pub breakindent: bool,
    /// Target column width for `gq` reflow (`:set textwidth=N`, default 80).
    #[serde(default = "default_textwidth")]
    pub textwidth: usize,
    /// Automatic completion requests (0059 C06).
    pub completion: CompletionSettings,
    /// The interface palette. `--theme` and `:theme` override
    /// per session; nothing here is hot-reloaded.
    pub theme: strop_core::theme::ThemeId,
    /// Declarative, recursion-free `[keys.{normal,visual,insert}]` remappings (`#80`).
    #[serde(default)]
    pub keys: strop_grammar::user_keys::UserKeysConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompletionSettings {
    pub auto_popup: bool,
}

impl Default for CompletionSettings {
    fn default() -> Self {
        Self { auto_popup: true }
    }
}

/// `indent_style` in config.toml.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum IndentStyle {
    Spaces,
    Tabs,
}

impl IndentStyle {
    /// The core indent model's name for the same style.
    pub(crate) fn core_style(self) -> strop_core::indent::Style {
        match self {
            IndentStyle::Spaces => strop_core::indent::Style::Spaces,
            IndentStyle::Tabs => strop_core::indent::Style::Tabs,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            tab_size: 4,
            indent_style: IndentStyle::Spaces,
            auto_format: true,
            mouse: true,
            wrap: false,
            linebreak: false,
            breakindent: false,
            textwidth: DEFAULT_TEXTWIDTH,
            completion: CompletionSettings::default(),
            theme: strop_core::theme::ThemeId::default(),
            keys: strop_grammar::user_keys::UserKeysConfig::default(),
        }
    }
}

/// Knob metadata (0005 §6): the settings popup renders from this table;
/// descriptions live here, never in popup code.
pub(crate) struct Knob {
    pub key: &'static str,
    pub kind: &'static str, // "bool" | "number"
    pub desc: &'static str,
}

pub(crate) const KNOBS: &[Knob] = &[
    Knob {
        key: "tab_size",
        kind: "number",
        desc: "indent width in spaces",
    },
    Knob {
        key: "indent_style",
        kind: "string",
        desc: "auto-indent unit: spaces or tabs",
    },
    Knob {
        key: "auto_format",
        kind: "bool",
        desc: "format through the language server before :w",
    },
    Knob {
        key: "mouse",
        kind: "bool",
        desc: "click, drag and the wheel go to the editor (Shift keeps the terminal's)",
    },
    Knob {
        key: "wrap",
        kind: "bool",
        desc: "soft-wrap long lines inside the pane (`:set wrap`)",
    },
    Knob {
        key: "linebreak",
        kind: "bool",
        desc: "break wrapped lines at word boundaries (`:set linebreak`)",
    },
    Knob {
        key: "breakindent",
        kind: "bool",
        desc: "indent continuation rows of wrapped lines (`:set breakindent`)",
    },
    Knob {
        key: "textwidth",
        kind: "number",
        desc: "maximum line width for gq reflow (`:set textwidth=N`)",
    },
    Knob {
        key: "completion.auto_popup",
        kind: "bool",
        desc: "automatic suggestions while typing; off keeps manual completion",
    },
    Knob {
        key: "theme",
        kind: "string",
        desc: "built-in interface palette; :theme lists choices",
    },
];

impl Config {
    /// The one typed knob→value projection (0051 R10): `knob_report`,
    /// `:explain` and selectors read real values from this path. A key
    /// absent from KNOBS is `None` — never a fabricated "?" placeholder.
    pub(crate) fn knob_value(&self, key: &str) -> Option<String> {
        Some(match key {
            "tab_size" => self.tab_size.to_string(),
            "indent_style" => format!("{:?}", self.indent_style).to_lowercase(),
            "auto_format" => self.auto_format.to_string(),
            "mouse" => self.mouse.to_string(),
            "wrap" => self.wrap.to_string(),
            "linebreak" => self.linebreak.to_string(),
            "breakindent" => self.breakindent.to_string(),
            "textwidth" => self.textwidth.to_string(),
            "completion.auto_popup" => self.completion.auto_popup.to_string(),
            "theme" => self.theme.name().to_string(),
            _ => return None,
        })
    }

    /// `strop config`: the knobs with their live values (KNOBS is the
    /// data source).
    pub fn knob_report(&self) -> String {
        let rows = KNOBS
            .iter()
            .filter_map(|knob| {
                let Some(value) = self.knob_value(knob.key) else {
                    debug_assert!(false, "declared config knob has no value projection");
                    return None;
                };
                Some((knob, value))
            })
            .collect::<Vec<_>>();
        let key_width = rows.iter().map(|row| row.0.key.len()).max().unwrap_or(0);
        let kind_width = rows.iter().map(|row| row.0.kind.len()).max().unwrap_or(0);
        let value_width = rows.iter().map(|row| row.1.len()).max().unwrap_or(0);

        let mut report = String::new();
        for (knob, value) in rows {
            report.push_str(&format!(
                "  {:<key_width$} {:<kind_width$} {:<value_width$} {}\n",
                knob.key, knob.kind, value, knob.desc
            ));
        }
        report
    }

    /// `tab_size` outside the supported range (0051 R08): refused
    /// visibly like any malformed config — never a silent clamp, never
    /// a zero-width Tab or an enormous indent allocation.
    pub fn validated(self) -> Result<Self, String> {
        let range = TAB_SIZE_MIN..=TAB_SIZE_MAX;
        if !range.contains(&self.tab_size) {
            return Err(format!(
                "tab_size must be {TAB_SIZE_MIN}–{TAB_SIZE_MAX}, got {}",
                self.tab_size
            ));
        }
        Ok(self)
    }

    pub fn indent(&self) -> String {
        match self.indent_style {
            IndentStyle::Spaces => " ".repeat(self.tab_size),
            IndentStyle::Tabs => "\t".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_columns_fit_real_keys_and_theme_names() {
        let config = Config {
            theme: strop_core::theme::ThemeId::CopperLight,
            ..Config::default()
        };
        let report = config.knob_report();
        assert!(report.contains("copper-light"), "{report}");

        let mut description_column = None;
        for knob in KNOBS {
            let prefix = format!("  {}", knob.key);
            let row = report
                .lines()
                .find(|line| line.contains(&prefix))
                .unwrap_or_else(|| panic!("missing {} row:\n{report}", knob.key));
            let column = row
                .find(knob.desc)
                .unwrap_or_else(|| panic!("missing description in {row:?}"));
            if let Some(expected) = description_column {
                assert_eq!(
                    column, expected,
                    "description columns must align:\n{report}"
                );
            } else {
                description_column = Some(column);
            }
        }
    }
}
