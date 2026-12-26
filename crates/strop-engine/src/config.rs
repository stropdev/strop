//! Configuration (0005-lite): real TOML from day one, embedded defaults,
//! never bricks (0005 §2). This is the editor-facing config object: six
//! keys, from the default and the user file (#467).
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
    /// Automatic completion requests (0059 C06).
    pub completion: CompletionSettings,
    /// The interface palette. `--theme` and `:theme` override
    /// per session; nothing here is hot-reloaded.
    pub theme: strop_core::theme::ThemeId,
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
    /// The kernel's name for the same style.
    pub(crate) fn kernel(self) -> strop_kernel::indent::Style {
        match self {
            IndentStyle::Spaces => strop_kernel::indent::Style::Spaces,
            IndentStyle::Tabs => strop_kernel::indent::Style::Tabs,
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
            completion: CompletionSettings::default(),
            theme: strop_core::theme::ThemeId::default(),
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
    /// The one typed knob→value projection (0051 R10): `print_knobs`,
    /// `:explain` and selectors read real values from this path. A key
    /// absent from KNOBS is `None` — never a fabricated "?" placeholder.
    pub(crate) fn knob_value(&self, key: &str) -> Option<String> {
        Some(match key {
            "tab_size" => self.tab_size.to_string(),
            "indent_style" => format!("{:?}", self.indent_style).to_lowercase(),
            "auto_format" => self.auto_format.to_string(),
            "mouse" => self.mouse.to_string(),
            "completion.auto_popup" => self.completion.auto_popup.to_string(),
            "theme" => self.theme.name().to_string(),
            _ => return None,
        })
    }

    /// `strop config`: the knobs with their live values (KNOBS is the
    /// data source).
    pub fn print_knobs(&self) {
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

        for (knob, value) in rows {
            println!(
                "  {:<key_width$} {:<kind_width$} {:<value_width$} {}",
                knob.key, knob.kind, value, knob.desc
            );
        }
    }

    /// Load the user config; errors are returned as a message for the
    /// statusline — the editor always starts with defaults (0005 §2).
    pub fn load() -> (Self, Option<String>) {
        let Some(path) = config_path() else {
            return (Self::default(), None);
        };
        Self::load_from(&path)
    }

    /// Load the user config file; absent is defaults, malformed is
    /// defaults plus the message.
    pub(crate) fn load_from(path: &std::path::Path) -> (Self, Option<String>) {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (Self::default(), None);
            }
            Err(error) => {
                return (
                    Self::default(),
                    Some(format!(
                        "config {}: {error} — using defaults",
                        path.display()
                    )),
                );
            }
        };
        match Self::parse(&text) {
            Ok((config, rejected, replacement)) => {
                let mut warnings = Vec::new();
                if let Some(message) = replacement {
                    warnings.push(message);
                }
                if !rejected.is_empty() {
                    warnings.push(format!(
                        "{} — the default is used for {}; every other setting applies",
                        rejected
                            .iter()
                            .map(|(_, error)| error.as_str())
                            .collect::<Vec<_>>()
                            .join("; "),
                        rejected
                            .iter()
                            .map(|(key, _)| key.as_str())
                            .collect::<Vec<_>>()
                            .join(", "),
                    ));
                }
                let message = (!warnings.is_empty())
                    .then(|| format!("config {}: {}", path.display(), warnings.join("; ")));
                (config, message)
            }
            Err(e) => (
                Self::default(),
                Some(format!("config {}: {e} — using defaults", path.display())),
            ),
        }
    }

    /// Parse the file. A TOML syntax error rejects it; a key that is
    /// unknown (a key an earlier version had, a typo) or holds a bad value
    /// is dropped on its own (its default stays) and returned with the
    /// reason, so one stale key never discards every other setting. A
    /// table is judged key by key, as `completion.enabled` in a file that
    /// also sets `completion.auto_popup`.
    fn parse(text: &str) -> Result<ParsedConfig, String> {
        let table = toml::from_str::<toml::Table>(text).map_err(|e| e.to_string())?;
        let accepts = |table: &toml::Table| {
            toml::Value::Table(table.clone())
                .try_into::<Config>()
                .map_err(|e| e.to_string())
                .and_then(Config::validated)
        };
        let mut kept = toml::Table::new();
        let mut rejected = Vec::new();
        let mut migration = None;
        for (key, value) in table {
            if key == "theme" {
                if let Some(replacement) = value
                    .as_str()
                    .and_then(strop_core::theme::ThemeId::replacement)
                {
                    let name = replacement.name();
                    migration = Some(format!("theme {value} was removed; using {name}"));
                    kept.insert(key, toml::Value::String(name.into()));
                    continue;
                }
            }
            let mut trial = kept.clone();
            trial.insert(key.clone(), value.clone());
            match (accepts(&trial), value) {
                (Ok(_), value) => {
                    kept.insert(key, value);
                }
                (Err(_), toml::Value::Table(inner)) => {
                    let mut kept_inner = toml::Table::new();
                    for (name, value) in inner {
                        let mut trial = kept.clone();
                        let mut candidate = kept_inner.clone();
                        candidate.insert(name.clone(), value.clone());
                        trial.insert(key.clone(), toml::Value::Table(candidate));
                        match accepts(&trial) {
                            Ok(_) => {
                                kept_inner.insert(name, value);
                            }
                            Err(error) => {
                                rejected.push((format!("{key}.{name}"), error.trim().to_string()));
                            }
                        }
                    }
                    if !kept_inner.is_empty() {
                        kept.insert(key, toml::Value::Table(kept_inner));
                    }
                }
                (Err(error), _) => rejected.push((key, error.trim().to_string())),
            }
        }
        Ok((accepts(&kept)?, rejected, migration))
    }

    /// `tab_size` outside the supported range (0051 R08): refused
    /// visibly like any malformed config — never a silent clamp, never
    /// a zero-width Tab or an enormous indent allocation.
    fn validated(self) -> Result<Self, String> {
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

/// One parsed file: the config, and the keys it named but could not use,
/// each with the reason, and a notice for a migrated theme.
type ParsedConfig = (Config, Vec<(String, String)>, Option<String>);

fn config_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("strop").join("config.toml"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tab_size() {
        let c: Config = toml::from_str("tab_size = 2").unwrap();
        assert_eq!(c.tab_size, 2);
        assert_eq!(c.indent(), "  ");
    }

    #[test]
    fn a_key_an_earlier_version_had_is_named_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let source = "tab_size = 8\nindent_detect = false\ncursor_fade = false\n\
                      [language.go]\ntab_size = 8\n[completion]\nenabled = false\nauto_popup = false\n";
        std::fs::write(&path, source).unwrap();
        let (config, error) = Config::load_from(&path);
        let error = error.expect("the removed keys are reported");
        for key in [
            "indent_detect",
            "cursor_fade",
            "language",
            "completion.enabled",
        ] {
            assert!(error.contains(key), "{key}: {error}");
        }
        assert!(error.contains("every other setting applies"), "{error}");
        assert_eq!(config.tab_size, 8);
        assert!(!config.completion.auto_popup, "a sibling key still applies");
    }

    #[test]
    fn a_bad_value_is_dropped_on_its_own() {
        for source in ["tab_size = \"oops\"", "tab_size = 99"] {
            let (config, rejected, _) = Config::parse(source).unwrap();
            assert_eq!(config.tab_size, Config::default().tab_size, "{source}");
            assert_eq!(rejected.len(), 1, "{source}");
            assert_eq!(rejected[0].0, "tab_size", "{source}");
        }
        assert!(
            Config::parse("tab_size = ").is_err(),
            "a syntax error still rejects the layer"
        );
    }

    #[test]
    fn removed_theme_warns_once_and_keeps_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (name, fallback) in [
            ("hone", "copper"),
            ("kiln", "copper"),
            ("slate", "copper"),
            ("paper-dark", "copper"),
            ("paper", "copper-light"),
            ("vellum", "copper-light"),
        ] {
            let source = format!("theme = {name:?}\ntab_size = 8\n");
            std::fs::write(&path, &source).unwrap();
            let (config, message) = Config::load_from(&path);
            assert_eq!(config.theme.name(), fallback);
            assert_eq!(config.tab_size, 8);
            let warning = message.unwrap();
            assert_eq!(warning.matches(name).count(), 1, "{warning}");
            assert!(warning.contains(fallback), "{warning}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
        }
    }

    #[test]
    fn an_unknown_theme_keeps_every_other_setting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "theme = \"nope\"\ntab_size = 8\n").unwrap();
        let (config, error) = Config::load_from(&path);
        let error = error.expect("the bad key is reported");
        assert!(error.contains("theme"), "{error}");
        assert!(error.contains("every other setting applies"), "{error}");
        assert_eq!(config.tab_size, 8);
        assert_eq!(config.theme.name(), Config::default().theme.name());
    }

    #[test]
    fn missing_config_file_remains_silent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.toml");
        let (config, error) = Config::load_from(&path);
        assert!(error.is_none());
        assert_eq!(config.tab_size, Config::default().tab_size);
    }

    #[test]
    fn non_not_found_config_read_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let (config, error) = Config::load_from(dir.path());
        let error = error.expect("reading a directory as config must be reported");
        assert!(error.contains(&dir.path().display().to_string()), "{error}");
        assert!(error.contains("using defaults"), "{error}");
        assert_eq!(config.tab_size, Config::default().tab_size);
    }

    #[test]
    fn invalid_utf8_config_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, [0xff, 0xfe]).unwrap();
        let (config, error) = Config::load_from(&path);
        let error = error.expect("invalid UTF-8 must be reported");
        assert!(error.contains(&path.display().to_string()), "{error}");
        assert!(error.contains("using defaults"), "{error}");
        assert_eq!(config.tab_size, Config::default().tab_size);
    }

    #[test]
    fn unknown_config_keys_are_named_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        for (source, unknown_key) in [
            ("tabsize = 8\n", "tabsize"),
            ("[completion]\nautoComplete = false\n", "autoComplete"),
        ] {
            std::fs::write(&path, source).unwrap();
            let (config, error) = Config::load_from(&path);
            let error =
                error.unwrap_or_else(|| panic!("unknown key {unknown_key:?} must be reported"));
            assert!(error.contains(unknown_key), "{error}");
            assert!(error.contains("the default is used"), "{error}");
            assert_eq!(config.tab_size, Config::default().tab_size);
            assert!(config.completion.auto_popup);
        }
    }

    #[test]
    fn config_columns_fit_real_keys_and_theme_names() {
        const CHILD: &str = "STROP_CONFIG_COLUMNS_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let config = Config {
                theme: strop_core::theme::ThemeId::CopperLight,
                ..Config::default()
            };
            println!();
            config.print_knobs();
            return;
        }

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "config::tests::config_columns_fit_real_keys_and_theme_names",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "config output child failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.contains("copper-light"), "{stdout}");

        let mut description_column = None;
        for knob in KNOBS {
            let prefix = format!("  {}", knob.key);
            let row = stdout
                .lines()
                .find(|line| line.contains(&prefix))
                .unwrap_or_else(|| panic!("missing {} row:\n{stdout}", knob.key));
            let column = row
                .find(knob.desc)
                .unwrap_or_else(|| panic!("missing description in {row:?}"));
            if let Some(expected) = description_column {
                assert_eq!(
                    column, expected,
                    "description columns must align:\n{stdout}"
                );
            } else {
                description_column = Some(column);
            }
        }
    }
}
