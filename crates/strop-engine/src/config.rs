//! Configuration (0005-lite): real TOML from day one, embedded defaults,
//! never bricks (0005 §2). The full layering/hot-reload/settings-popup
//! arrives with 0005 proper; this is the editor-facing config object.
//!
//! `$XDG_CONFIG_HOME/strop/config.toml` (or ~/.config/strop/config.toml):
//! ```toml
//! tab_size = 4
//! indent_style = "spaces"   # or "tabs"
//! indent_detect = true      # infer a document's indent from its content
//! auto_format = true        # LSP format before :w (helix parity)
//! theme = "vellum"          # built-in palette (default "hone"; :theme lists choices)
//! mouse = false             # leave the mouse to the terminal (`:set mouse=`)
//!
//! [language.go]              # per language; beats the built-in language row
//! tab_size = 8
//! indent_style = "tabs"
//! ```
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
pub const TAB_SIZE_MIN: usize = 1;
pub const TAB_SIZE_MAX: usize = 16;

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Indent unit width in spaces (`>>`, auto-indent, tab display).
    /// A document's detected indent overrides this per buffer when
    /// `indent_detect` is on.
    pub tab_size: usize,
    /// Indent guides (dim │ per level) on/off.
    pub indent_guides: bool,
    /// What auto-indent, `>>` and the Tab key emit.
    pub indent_style: IndentStyle,
    /// Infer an opened document's indent (unit and width) from its
    /// content; the config above is the fallback and the new-file
    /// default.
    pub indent_detect: bool,
    /// Format through the language server before writing (helix's
    /// auto-format). A formatter failure never blocks the write.
    pub auto_format: bool,
    /// Search surfaces show unignored dotfiles/dotfolders by default
    /// (0051 R03). `hidden:include|exclude` in a query overrides.
    pub search_show_hidden: bool,
    /// Search surfaces respect .gitignore/.ignore/.rgignore (0051 R03).
    /// `ignored:include|exclude` in a query overrides.
    pub search_respect_ignore: bool,
    /// Fade the Normal-mode block cursor back in after focus returns,
    /// pane/buffer switches and large jumps (0064 §2). Presentation
    /// only; off leaves the cursor steady with zero behavior change.
    pub cursor_fade: bool,
    /// Ask the terminal for mouse reports (mouse RFC): click, drag and
    /// the wheel go to the editor, Shift keeps the terminal's selection.
    /// Off requests nothing and leaves the mouse to the terminal.
    pub mouse: bool,
    /// Code-completion lifecycle and automatic request admission (0059 C06).
    pub completion: CompletionSettings,
    /// The interface palette. `--theme` and `:theme` override
    /// per session; nothing here is hot-reloaded.
    pub theme: strop_core::theme::ThemeId,
    /// `[language.<name>]`: indentation for one language (indent
    /// detection RFC), stronger than the built-in language row and the
    /// flat keys above, weaker than the file's own lines.
    pub language: std::collections::BTreeMap<String, LanguageIndent>,
    /// Winning-layer record per knob (0056 AR14); populated by `load`.
    /// Crate-visible so struct-update test fixtures keep working.
    #[serde(skip)]
    pub(crate) provenance: Provenance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct CompletionSettings {
    pub enabled: bool,
    pub auto_popup: bool,
}

impl Default for CompletionSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_popup: true,
        }
    }
}

/// Which layer won for a knob (0056 AR14): the embedded default or the
/// user config file. Editor knobs have no project layer; project
/// layering exists for `languages.toml` under `:trust`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigLayer {
    Default,
    User,
}

impl ConfigLayer {
    pub fn label(self) -> &'static str {
        match self {
            ConfigLayer::Default => "default",
            ConfigLayer::User => "user",
        }
    }
}

/// Where each knob's winning value came from. Not part of the file
/// schema: deserializing a bare Config (tests, defaults) yields empty
/// provenance, and every knob reports `Default`.
#[derive(Debug, Default, Clone)]
pub(crate) struct Provenance {
    pub(crate) user_path: Option<std::path::PathBuf>,
    user_keys: std::collections::BTreeSet<String>,
}

/// One `[language.<name>]` table: `tab_size` is the indent width and the
/// width of a tab, as the flat key is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct LanguageIndent {
    pub tab_size: Option<usize>,
    pub indent_style: Option<IndentStyle>,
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
    pub fn kernel(self) -> strop_kernel::indent::Style {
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
            indent_guides: true,
            indent_style: IndentStyle::Spaces,
            indent_detect: true,
            auto_format: true,
            search_show_hidden: true,
            search_respect_ignore: true,
            cursor_fade: true,
            mouse: true,
            completion: CompletionSettings::default(),
            theme: strop_core::theme::ThemeId::default(),
            language: std::collections::BTreeMap::new(),
            provenance: Provenance::default(),
        }
    }
}

/// Knob metadata (0005 §6): the settings popup renders from this table;
/// descriptions live here, never in popup code.
pub struct Knob {
    pub key: &'static str,
    pub kind: &'static str, // "bool" | "number"
    pub desc: &'static str,
}

pub const KNOBS: &[Knob] = &[
    Knob {
        key: "tab_size",
        kind: "number",
        desc: "indent width in spaces",
    },
    Knob {
        key: "indent_guides",
        kind: "bool",
        desc: "dim │ guide per indent level",
    },
    Knob {
        key: "indent_style",
        kind: "string",
        desc: "auto-indent unit: spaces or tabs",
    },
    Knob {
        key: "indent_detect",
        kind: "bool",
        desc: "infer each document's indent from its content",
    },
    Knob {
        key: "auto_format",
        kind: "bool",
        desc: "format through the language server before :w",
    },
    Knob {
        key: "search_show_hidden",
        kind: "bool",
        desc: "search shows dotfiles by default",
    },
    Knob {
        key: "search_respect_ignore",
        kind: "bool",
        desc: "search respects ignore files",
    },
    Knob {
        key: "cursor_fade",
        kind: "bool",
        desc: "fade the Normal-mode cursor in after jumps/focus returns",
    },
    Knob {
        key: "mouse",
        kind: "bool",
        desc: "click, drag and the wheel go to the editor (Shift keeps the terminal's)",
    },
    Knob {
        key: "completion.enabled",
        kind: "bool",
        desc: "code completion and its source-index lifecycle",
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
    pub fn knob_value(&self, key: &str) -> Option<String> {
        Some(match key {
            "tab_size" => self.tab_size.to_string(),
            "indent_guides" => self.indent_guides.to_string(),
            "indent_style" => format!("{:?}", self.indent_style).to_lowercase(),
            "indent_detect" => self.indent_detect.to_string(),
            "auto_format" => self.auto_format.to_string(),
            "search_show_hidden" => self.search_show_hidden.to_string(),
            "search_respect_ignore" => self.search_respect_ignore.to_string(),
            "cursor_fade" => self.cursor_fade.to_string(),
            "mouse" => self.mouse.to_string(),
            "completion.enabled" => self.completion.enabled.to_string(),
            "completion.auto_popup" => self.completion.auto_popup.to_string(),
            "theme" => self.theme.name().to_string(),
            _ => return None,
        })
    }

    /// `strop config`: the knobs with live values and winning layers
    /// (KNOBS is the data source; this is its first consumer — the
    /// settings popup is next).
    pub fn print_knobs(&self) {
        let rows = KNOBS
            .iter()
            .filter_map(|knob| {
                let Some(value) = self.knob_value(knob.key) else {
                    debug_assert!(false, "declared config knob has no value projection");
                    return None;
                };
                Some((knob, value, self.knob_layer(knob.key).label()))
            })
            .collect::<Vec<_>>();
        let key_width = rows.iter().map(|row| row.0.key.len()).max().unwrap_or(0);
        let kind_width = rows.iter().map(|row| row.0.kind.len()).max().unwrap_or(0);
        let value_width = rows.iter().map(|row| row.1.len()).max().unwrap_or(0);
        let layer_width = rows.iter().map(|row| row.2.len()).max().unwrap_or(0);

        for (knob, value, layer) in rows {
            println!(
                "  {:<key_width$} {:<kind_width$} {:<value_width$} {:<layer_width$} {}",
                knob.key, knob.kind, value, layer, knob.desc
            );
        }
    }

    /// The winning layer for one knob (0056 AR14): `User` when the user
    /// file actually set the key, `Default` otherwise.
    pub fn knob_layer(&self, key: &str) -> ConfigLayer {
        if self.provenance.user_keys.contains(key) {
            ConfigLayer::User
        } else {
            ConfigLayer::Default
        }
    }

    /// The origin of the user layer, when one was loaded.
    pub fn user_layer_path(&self) -> Option<&std::path::Path> {
        self.provenance.user_path.as_deref()
    }

    /// Load the user config; errors are returned as a message for the
    /// statusline — the editor always starts with defaults (0005 §2).
    pub fn load() -> (Self, Option<String>) {
        let Some(path) = config_path() else {
            return (Self::default(), None);
        };
        Self::load_from(&path)
    }

    /// Load one explicit layer file; absent is defaults, malformed is
    /// defaults plus the message. Provenance records the path and the
    /// keys the layer actually set (0056 AR14).
    pub fn load_from(path: &std::path::Path) -> (Self, Option<String>) {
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
            Ok((mut config, keys, rejected)) => {
                config.provenance = Provenance {
                    user_path: Some(path.to_path_buf()),
                    user_keys: keys,
                };
                let message = (!rejected.is_empty()).then(|| {
                    format!(
                        "config {}: {} — the default is used for {}; every other setting applies",
                        path.display(),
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
                    )
                });
                (config, message)
            }
            Err(e) => (
                Self::default(),
                Some(format!("config {}: {e} — using defaults", path.display())),
            ),
        }
    }

    /// Parse one layer. A TOML syntax error rejects the layer; a key
    /// that is unknown or holds a bad value is dropped on its own (its
    /// default stays) and returned with the reason, so one typo in a
    /// theme name never discards every other setting. The key set is
    /// what the layer actually set — provenance names a knob's winning
    /// layer only when the layer named the key (0056 AR14).
    fn parse(text: &str) -> Result<ParsedLayer, String> {
        let table = toml::from_str::<toml::Table>(text).map_err(|e| e.to_string())?;
        let accepts = |table: &toml::Table| {
            toml::Value::Table(table.clone())
                .try_into::<Config>()
                .map_err(|e| e.to_string())
                .and_then(Config::validated)
        };
        let mut kept = toml::Table::new();
        let mut rejected = Vec::new();
        for (key, value) in table {
            let mut trial = kept.clone();
            trial.insert(key.clone(), value.clone());
            match accepts(&trial) {
                Ok(_) => {
                    kept.insert(key, value);
                }
                Err(error) => rejected.push((key, error.trim().to_string())),
            }
        }
        let config = accepts(&kept)?;
        let mut keys: std::collections::BTreeSet<String> = kept.keys().cloned().collect();
        if let Some(completion) = kept.get("completion").and_then(toml::Value::as_table) {
            for key in ["enabled", "auto_popup"] {
                if completion.contains_key(key) {
                    keys.insert(format!("completion.{key}"));
                }
            }
        }
        Ok((config, keys, rejected))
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
        for (name, language) in &self.language {
            if let Some(width) = language.tab_size.filter(|width| !range.contains(width)) {
                return Err(format!(
                    "language.{name}.tab_size must be {TAB_SIZE_MIN}–{TAB_SIZE_MAX}, got {width}"
                ));
            }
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

/// One parsed layer: the config, the keys it set, and the keys it named
/// but could not use, each with the reason.
type ParsedLayer = (
    Config,
    std::collections::BTreeSet<String>,
    Vec<(String, String)>,
);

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
    fn parses_indent_guides() {
        let c: Config = toml::from_str("indent_guides = false").unwrap();
        assert!(!c.indent_guides);
    }

    #[test]
    fn completion_provenance_tracks_individual_nested_controls() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "[completion]\nenabled = false\n").unwrap();
        let (disabled, error) = Config::load_from(&path);
        assert!(error.is_none());
        assert_eq!(
            disabled.knob_value("completion.enabled").as_deref(),
            Some("false")
        );
        assert_eq!(disabled.knob_layer("completion.enabled"), ConfigLayer::User);
        assert_eq!(
            disabled.knob_layer("completion.auto_popup"),
            ConfigLayer::Default
        );
        std::fs::write(&path, "[completion]\nauto_popup = false\n").unwrap();
        let (manual, error) = Config::load_from(&path);
        assert!(error.is_none());
        assert_eq!(
            manual.knob_value("completion.auto_popup").as_deref(),
            Some("false")
        );
        assert_eq!(
            manual.knob_layer("completion.auto_popup"),
            ConfigLayer::User
        );
        assert_eq!(
            manual.knob_layer("completion.enabled"),
            ConfigLayer::Default
        );
        let (_, keys, rejected) = Config::parse("[completion]\nenabled = \"false\"\n").unwrap();
        assert!(!keys.contains("completion.enabled"));
        assert_eq!(rejected.len(), 1);
        assert_eq!(rejected[0].0, "completion");
    }

    #[test]
    fn provenance_names_the_actual_winning_layer() {
        // 0056 AR14: a knob the user file set reports User; every other
        // knob reports Default — never a blanket "user config" claim.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "tab_size = 8\nauto_format = false\n").unwrap();
        let (config, error) = Config::load_from(&path);
        assert!(error.is_none());
        assert_eq!(config.tab_size, 8);
        assert_eq!(config.knob_layer("tab_size"), ConfigLayer::User);
        assert_eq!(config.knob_layer("auto_format"), ConfigLayer::User);
        assert_eq!(config.knob_layer("indent_guides"), ConfigLayer::Default);
        assert_eq!(config.knob_layer("cursor_fade"), ConfigLayer::Default);
        assert_eq!(config.user_layer_path(), Some(path.as_path()));
        // A config that never went through a layer is all defaults.
        let bare: Config = toml::from_str("tab_size = 2").unwrap();
        assert_eq!(bare.knob_layer("tab_size"), ConfigLayer::Default);
        assert!(bare.user_layer_path().is_none());
    }

    #[test]
    fn a_bad_value_is_dropped_on_its_own() {
        for source in ["tab_size = \"oops\"", "tab_size = 99"] {
            let (config, keys, rejected) = Config::parse(source).unwrap();
            assert_eq!(config.tab_size, Config::default().tab_size, "{source}");
            assert!(!keys.contains("tab_size"), "{source}");
            assert_eq!(rejected.len(), 1, "{source}");
            assert_eq!(rejected[0].0, "tab_size", "{source}");
        }
        assert!(
            Config::parse("tab_size = ").is_err(),
            "a syntax error still rejects the layer"
        );
    }

    #[test]
    fn language_tables_set_indentation_per_language() {
        let source = "tab_size = 8\n[language.go]\ntab_size = 4\nindent_style = \"tabs\"\n";
        let (config, _, rejected) = Config::parse(source).unwrap();
        assert!(rejected.is_empty(), "{rejected:?}");
        assert_eq!(config.tab_size, 8);
        assert_eq!(
            config.language.get("go"),
            Some(&LanguageIndent {
                tab_size: Some(4),
                indent_style: Some(IndentStyle::Tabs),
            })
        );
        for bad in [
            "[language.go]\ntab_size = 0\n",
            "[language.go]\nwidth = 2\n",
        ] {
            let (config, _, rejected) = Config::parse(bad).unwrap();
            assert!(config.language.is_empty(), "{bad}");
            assert_eq!(rejected.len(), 1, "{bad}");
            assert_eq!(rejected[0].0, "language", "{bad}");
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
        assert_eq!(config.knob_layer("tab_size"), ConfigLayer::User);
        assert_eq!(config.knob_layer("theme"), ConfigLayer::Default);
    }

    #[test]
    fn missing_config_file_remains_silent() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.toml");
        let (config, error) = Config::load_from(&path);
        assert!(error.is_none());
        assert_eq!(config.tab_size, Config::default().tab_size);
        assert!(config.user_layer_path().is_none());
    }

    #[test]
    fn non_not_found_config_read_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let (config, error) = Config::load_from(dir.path());
        let error = error.expect("reading a directory as config must be reported");
        assert!(error.contains(&dir.path().display().to_string()), "{error}");
        assert!(error.contains("using defaults"), "{error}");
        assert_eq!(config.tab_size, Config::default().tab_size);
        assert!(config.user_layer_path().is_none());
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
        assert!(config.user_layer_path().is_none());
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
                theme: strop_core::theme::ThemeId::PaperDark,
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
        assert!(stdout.contains("paper-dark"), "{stdout}");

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
