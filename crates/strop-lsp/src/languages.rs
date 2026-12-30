//! languages.toml layers (0012): helix-style server config, project over
//! XDG over the embedded registry. Loading is attach-time only — never
//! the input path — and a broken layer warns instead of bricking
//! (0005 §2).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// One `languages.toml` layer, helix-shaped (0012 §2): named server
/// definitions plus per-language server overrides. Unknown keys are
/// ignored — users paste helix configs carrying `scope`/`roots`/`
/// `file-types`, and compat beats 0005's reject-unknown strictness here.
/// Helix's `[[language]]` array-of-tables form is *not* accepted;
/// flatten pasted headers to `[language.NAME]` maps.
#[tauten::persisted]
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct LanguagesToml {
    /// `[language-server.NAME]`: command / args / config.
    #[serde(rename = "language-server")]
    pub language_server: BTreeMap<String, ServerDef>,
    /// `[language.LANG]`: `language-servers = [...]`.
    pub language: BTreeMap<String, LanguageDef>,
}

/// A server definition. Every field is optional so an entry naming a
/// registry server can *refine* it — set only what changes, the rest
/// inherits from the embedded spec.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct ServerDef {
    pub command: Option<String>,
    pub args: Option<Vec<String>>,
    /// `[language-server.NAME.config]` — arbitrary table, passed through
    /// as initializationOptions.
    pub config: Option<serde_json::Value>,
}

/// Shared wall-clock deadline for both external formatters (`#1106`) and
/// LSP `textDocument/formatting` (`#1109`).
pub const FORMAT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(3);

/// External formatter command configured under `[language.LANG]` (`#1106`).
#[derive(Debug, Default, Clone, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FormatterDef {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Resolved external formatter plus provenance for `:trust` gating (`#1106`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedFormatter {
    pub command: String,
    pub args: Vec<String>,
    pub project_root: Option<PathBuf>,
    pub from_project: bool,
}

/// Resolved user Wasm grammar path plus provenance for `:trust` gating (`#1182`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedGrammar {
    pub path: PathBuf,
    pub project_root: Option<PathBuf>,
    pub from_project: bool,
}

/// `[language.LANG]`: which servers, formatting, and grammar overrides the language uses.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(default)]
pub struct LanguageDef {
    #[serde(rename = "language-servers")]
    pub language_servers: Vec<String>,
    /// Optional per-language `gq` reflow width (`#1184`).
    pub textwidth: Option<usize>,
    /// Optional per-language external formatter (`#1106`).
    pub formatter: Option<FormatterDef>,
    /// Optional per-language sandboxed Wasm grammar path (`#1182`).
    pub grammar: Option<PathBuf>,
}

/// One malformed layer met while loading: the exact file plus what
/// went wrong. Layers never brick the editor (0005 §2) — the typed
/// diagnostic rides along to the modeline and trace instead, even when
/// a valid fallback server starts (0033 §2). `remote` names the
/// endpoint a fetched remote layer came from, so its path can never
/// masquerade as a local one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LayerDiagnostic {
    #[serde(with = "strop_core::path_serde")]
    pub path: PathBuf,
    pub message: String,
    #[serde(default)]
    pub remote: Option<strop_core::workspace::RemoteEndpoint>,
}

impl LayerDiagnostic {
    fn new(path: &Path, message: String) -> Self {
        Self {
            path: path.to_path_buf(),
            message,
            remote: None,
        }
    }

    pub fn remote_layer(
        endpoint: &strop_core::workspace::RemoteEndpoint,
        path: &Path,
        message: String,
    ) -> Self {
        Self {
            path: path.to_path_buf(),
            message,
            remote: Some(endpoint.clone()),
        }
    }

    /// Modeline/trace form: the endpoint plus the exact path and the
    /// problem — a remote layer never renders as a bare local path.
    pub fn display(&self) -> String {
        match &self.remote {
            Some(endpoint) => format!("{endpoint}{}: {}", self.path.display(), self.message),
            None => format!("{}: {}", self.path.display(), self.message),
        }
    }
}

/// The merged layers (0012 §1: project > XDG > embedded) plus where the
/// project layer came from — the registry resolves through this.
#[derive(Debug, Default, Clone)]
pub struct Languages {
    pub servers: BTreeMap<String, ServerDef>,
    pub languages: BTreeMap<String, LanguageDef>,
    /// Directory holding the project layer's `.strop/languages.toml`,
    /// when one was found — it anchors the workspace root (0012 §6).
    pub project_root: Option<PathBuf>,
    pub(crate) project_commands: std::collections::BTreeSet<String>,
    pub(crate) project_formatters: std::collections::BTreeSet<String>,
    pub(crate) project_grammars: std::collections::BTreeSet<String>,
    /// Merge-level notes (unspawnable defs, unknown server names).
    warnings: Vec<String>,
    /// Malformed layers met while loading, with their exact paths.
    layer_diagnostics: Vec<LayerDiagnostic>,
}

/// A fetched remote `.strop/languages.toml`: which endpoint it came
/// from, its native remote path and the raw bytes read over the owned
/// connection. Nothing here touched the local filesystem.
#[derive(Debug, Clone, Copy)]
pub struct RemoteLayer<'a> {
    pub endpoint: &'a strop_core::workspace::RemoteEndpoint,
    pub path: &'a Path,
    pub bytes: &'a [u8],
}

/// One local `languages.toml` layer read by the host adapter: absent files are
/// `Ok(None)`, readable files are `Ok(Some(text))`, and I/O failures carry the
/// error message so the pure merger records a typed diagnostic.
#[derive(Debug, Clone)]
pub struct LayerText<'a> {
    pub path: &'a Path,
    pub content: Result<Option<&'a str>, String>,
}

impl Languages {
    /// Merge-level problems (unspawnable defs, unknown server names) —
    /// surfaced at attach; never fatal (0005 §2).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Malformed layers (unreadable or unparseable TOML) with their
    /// exact paths — carried through the attach record to the modeline
    /// and trace even when a valid fallback server starts (0033 §2).
    pub fn layer_diagnostics(&self) -> &[LayerDiagnostic] {
        &self.layer_diagnostics
    }

    /// Parse and merge already-read local layers (XDG + optional project).
    pub fn load_layers(xdg: Option<LayerText<'_>>, project: Option<LayerText<'_>>) -> Self {
        let mut layers = Vec::new();
        let xdg_file = xdg.and_then(|layer| parse_local_layer(layer, &mut layers));
        let project_root = project
            .as_ref()
            .and_then(|layer| layer.path.parent().and_then(Path::parent))
            .map(Path::to_path_buf);
        let project_file = project.and_then(|layer| parse_local_layer(layer, &mut layers));
        let mut merged = Self::merge(xdg_file, project_file);
        merged.project_root = project_root;
        merged.layer_diagnostics = layers;
        merged
    }

    /// Layers for a REMOTE workspace (0036 RW8): the trusted local XDG
    /// layer may select the command, and the project layer is the
    /// fetched remote `.strop/languages.toml` — the local project
    /// layer of the editor's own cwd is never consulted for a remote
    /// workspace. Malformed remote content is a typed diagnostic
    /// naming the endpoint, never a silent fallback.
    pub fn load_remote_layers(
        xdg: Option<LayerText<'_>>,
        project: Option<RemoteLayer<'_>>,
    ) -> Self {
        let mut layers = Vec::new();
        let xdg_file = xdg.and_then(|layer| parse_local_layer(layer, &mut layers));
        let project_file = project.and_then(|layer| match std::str::from_utf8(layer.bytes) {
            Ok(text) => parse_layer(
                layer.path,
                text,
                &mut layers,
                |path: &Path, message: String| {
                    LayerDiagnostic::remote_layer(layer.endpoint, path, message)
                },
            ),
            Err(error) => {
                layers.push(LayerDiagnostic::remote_layer(
                    layer.endpoint,
                    layer.path,
                    format!("invalid UTF-8 ({error}) — layer ignored"),
                ));
                None
            }
        });
        let mut merged = Self::merge(xdg_file, project_file);
        merged.project_root = project
            .and_then(|layer| layer.path.parent().and_then(Path::parent))
            .map(Path::to_path_buf);
        merged.layer_diagnostics = layers;
        merged
    }

    /// Layer merge: per key, the project entry replaces the XDG entry —
    /// everything XDG configured for other keys survives.
    pub(crate) fn merge(xdg: Option<LanguagesToml>, project: Option<LanguagesToml>) -> Self {
        let project_commands = project
            .as_ref()
            .map(|layer| {
                layer
                    .language_server
                    .iter()
                    .filter(|(_, definition)| {
                        definition.command.is_some() || definition.args.is_some()
                    })
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let project_formatters = project
            .as_ref()
            .map(|layer| {
                layer
                    .language
                    .iter()
                    .filter(|(_, def)| def.formatter.is_some())
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let project_grammars = project
            .as_ref()
            .map(|layer| {
                layer
                    .language
                    .iter()
                    .filter(|(_, def)| def.grammar.is_some())
                    .map(|(name, _)| name.clone())
                    .collect()
            })
            .unwrap_or_default();
        let mut servers = BTreeMap::new();
        let mut languages: BTreeMap<String, LanguageDef> = BTreeMap::new();
        for layer in [xdg, project].into_iter().flatten() {
            servers.extend(layer.language_server);
            for (lang, def) in layer.language {
                languages
                    .entry(lang)
                    .and_modify(|existing| {
                        if !def.language_servers.is_empty() {
                            existing.language_servers = def.language_servers.clone();
                        }
                        if def.textwidth.is_some() {
                            existing.textwidth = def.textwidth;
                        }
                        if def.formatter.is_some() {
                            existing.formatter = def.formatter.clone();
                        }
                        if def.grammar.is_some() {
                            existing.grammar = def.grammar.clone();
                        }
                    })
                    .or_insert(def);
            }
        }
        let mut warnings = Vec::new();
        // a def with no command can only refine a registry server; a
        // command-less def for an unknown name can never spawn
        let unspawnable: Vec<String> = servers
            .iter()
            .filter(|(name, def)| def.command.is_none() && !crate::registry::is_embedded(name))
            .map(|(name, _)| name.clone())
            .collect();
        for name in &unspawnable {
            servers.remove(name);
            warnings.push(format!("language-server.{name}: no command — ignored"));
        }
        // typo guard: names that resolve to nothing (config nor registry)
        for (lang, def) in &languages {
            for name in &def.language_servers {
                if !servers.contains_key(name) && !crate::registry::is_embedded(name) {
                    warnings.push(format!("language.{lang}: unknown server {name}"));
                }
            }
        }
        Self {
            servers,
            languages,
            project_root: None,
            project_commands,
            project_formatters,
            project_grammars,
            warnings,
            layer_diagnostics: Vec::new(),
        }
    }

    /// Optional per-language `gq` reflow width configured in `languages.toml` (#1184).
    pub fn textwidth(&self, language: &str) -> Option<usize> {
        self.languages.get(language)?.textwidth.filter(|&w| w > 0)
    }

    /// Optional per-language external formatter configured in `languages.toml` (#1106).
    pub fn formatter(&self, language: &str) -> Option<ResolvedFormatter> {
        let def = self.languages.get(language)?.formatter.as_ref()?;
        let command = def.command.trim();
        if command.is_empty() {
            return None;
        }
        Some(ResolvedFormatter {
            command: command.to_owned(),
            args: def.args.clone(),
            project_root: self.project_root.clone(),
            from_project: self.project_formatters.contains(language),
        })
    }

    /// Optional per-language sandboxed Wasm grammar path configured in `languages.toml` (#1182).
    pub fn grammar(&self, language: &str) -> Option<ResolvedGrammar> {
        let path = self.languages.get(language)?.grammar.as_ref()?;
        if path.as_os_str().is_empty() {
            return None;
        }
        Some(ResolvedGrammar {
            path: path.clone(),
            project_root: self.project_root.clone(),
            from_project: self.project_grammars.contains(language),
        })
    }
}

fn parse_local_layer(
    layer: LayerText<'_>,
    diagnostics: &mut Vec<LayerDiagnostic>,
) -> Option<LanguagesToml> {
    match layer.content {
        Ok(Some(text)) => parse_layer(layer.path, text, diagnostics, LayerDiagnostic::new),
        Ok(None) => None,
        Err(error) => {
            diagnostics.push(LayerDiagnostic::new(
                layer.path,
                format!("{error} — layer ignored"),
            ));
            None
        }
    }
}

/// Parse one layer's text; malformed TOML is a typed diagnostic naming
/// the exact file, and the caller's constructor tags local vs remote.
fn parse_layer(
    path: &Path,
    text: &str,
    diagnostics: &mut Vec<LayerDiagnostic>,
    diagnostic: impl Fn(&Path, String) -> LayerDiagnostic,
) -> Option<LanguagesToml> {
    match toml::from_str::<LanguagesToml>(text) {
        Ok(f) => Some(f),
        Err(e) => {
            diagnostics.push(diagnostic(path, format!("{e} — layer ignored")));
            None
        }
    }
}

#[cfg(test)]
mod mutation_tests;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry;

    /// The helix-book pyright pattern: an extraPaths config table on a
    /// registry server, a config-defined server, and a language override.
    const HELIX_STYLE: &str = r#"
[language-server.mypy-lsp]
command = "mypy-langserver"
args = ["--stdio"]

[language-server.pyright.config.python.analysis]
extraPaths = ["lib", "tools"]

[language.python]
language-servers = ["pyright", "mypy-lsp"]
"#;

    fn file(text: &str) -> LanguagesToml {
        toml::from_str(text).unwrap()
    }

    #[test]
    fn parses_helix_style_fixture() {
        let f = file(HELIX_STYLE);
        let pyright = f.language_server.get("pyright").unwrap();
        assert_eq!(pyright.command, None); // inherits the embedded command
        let extra = &pyright.config.as_ref().unwrap()["python"]["analysis"]["extraPaths"];
        assert_eq!(extra, &serde_json::json!(["lib", "tools"]));
        let mypy = f.language_server.get("mypy-lsp").unwrap();
        assert_eq!(mypy.command.as_deref(), Some("mypy-langserver"));
        assert_eq!(
            mypy.args.as_deref(),
            Some(["--stdio".to_string()].as_slice())
        );
        assert_eq!(
            f.language["python"].language_servers,
            ["pyright", "mypy-lsp"]
        );
    }

    #[test]
    fn resolution_project_over_xdg_over_embedded() {
        let xdg = file(
            r#"
[language-server.pyright.config.python.analysis]
extraPaths = ["xdg"]
"#,
        );
        let project = file(
            r#"
[language-server.pyright.config.python.analysis]
extraPaths = ["project"]
"#,
        );
        let merged = Languages::merge(Some(xdg), Some(project));

        // project def replaces the XDG def for the same name; command
        // and args inherit from the embedded spec
        let spec = registry::for_extension(".py", &merged).unwrap();
        let extra = &spec.init_options.unwrap()["python"]["analysis"]["extraPaths"];
        assert_eq!(extra, &serde_json::json!(["project"]));
        assert_eq!(spec.command, "pyright-langserver");
        assert_eq!(spec.args.first().map(String::as_str), Some("--stdio"));

        // embedded fallback: untouched languages resolve unmodified
        let go = registry::for_extension(".go", &merged).unwrap();
        assert_eq!(go.name, "gopls");
        assert!(go.init_options.is_none());

        // XDG alone (no project layer) still overrides
        let only_xdg = Languages::merge(
            Some(file(
                r#"
[language-server.pyright.config.python.analysis]
extraPaths = ["xdg"]
"#,
            )),
            None,
        );
        let spec = registry::for_extension(".py", &only_xdg).unwrap();
        let extra = &spec.init_options.unwrap()["python"]["analysis"]["extraPaths"];
        assert_eq!(extra, &serde_json::json!(["xdg"]));
    }

    #[test]
    fn language_override_picks_the_config_defined_server() {
        let merged = Languages::merge(None, Some(file(HELIX_STYLE)));
        // first resolvable list entry wins (one server per workspace)
        let spec = registry::for_extension(".py", &merged).unwrap();
        assert_eq!(spec.name, "pyright");

        let swapped = Languages::merge(
            None,
            Some(file(
                r#"
[language-server.mypy-lsp]
command = "mypy-langserver"
args = ["--stdio"]

[language.python]
language-servers = ["mypy-lsp"]
"#,
            )),
        );
        let spec = registry::for_extension(".py", &swapped).unwrap();
        assert_eq!(spec.command, "mypy-langserver");
    }

    #[test]
    fn absolute_commands_skip_the_path_scan() {
        let merged = Languages::merge(
            None,
            Some(file(
                r#"
[language-server.custom]
command = "/opt/lsp/custom-lsp"

[language.python]
language-servers = ["custom"]
"#,
            )),
        );
        let spec = registry::for_extension(".py", &merged).unwrap();
        assert!(spec.absolute_command());
        // embedded commands are bare names — found via the PATH scan
        assert!(!registry::for_extension(".rs", &merged)
            .unwrap()
            .absolute_command());
    }

    #[test]
    fn per_language_granularity_of_the_merge() {
        let merged = Languages::merge(
            Some(file(
                r#"
[language.rust]
language-servers = ["rust-analyzer"]
"#,
            )),
            Some(file(
                r#"
[language.python]
language-servers = ["pyright"]
"#,
            )),
        );
        // XDG's rust entry survives a project layer that only touches
        // python; both resolve to their embedded servers
        assert_eq!(
            registry::for_extension(".rs", &merged).unwrap().name,
            "rust-analyzer"
        );
        assert_eq!(
            registry::for_extension(".py", &merged).unwrap().name,
            "pyright"
        );
    }

    #[test]
    fn project_root_is_the_project_layers_dir() {
        let dir = Path::new("/tmp/strop-lsp-languages");
        let layer_path = dir.join(".strop/languages.toml");
        let loaded = Languages::load_layers(
            None,
            Some(LayerText {
                path: &layer_path,
                content: Ok(Some(HELIX_STYLE)),
            }),
        );
        assert_eq!(loaded.project_root.as_deref(), Some(dir));
        assert!(loaded.warnings().is_empty());
        assert!(loaded.layer_diagnostics().is_empty());
    }

    #[test]
    fn broken_layer_diagnoses_with_its_exact_path_and_never_bricks() {
        let bad = Path::new("/tmp/strop-lsp-languages-broken/languages.toml");
        let loaded = Languages::load_layers(
            Some(LayerText {
                path: bad,
                content: Ok(Some("language-server = 3")),
            }),
            None,
        );
        let diagnostics = loaded.layer_diagnostics();
        assert_eq!(diagnostics.len(), 1);
        assert_eq!(diagnostics[0].path, bad);
        assert!(diagnostics[0]
            .display()
            .starts_with(bad.display().to_string().as_str()));
        assert!(diagnostics[0].display().contains("layer ignored"));
        // the embedded registry still resolves
        assert!(registry::for_extension(".rs", &loaded).is_some());
    }

    /// 0033 §2: a malformed global layer beside a healthy project
    /// layer — the valid layering and its initializationOptions
    /// survive, and the diagnostic names the exact broken file.
    #[test]
    fn malformed_layer_keeps_valid_layering_and_config() {
        let bad_xdg = Path::new("/tmp/strop-lsp-languages-mixed/xdg/languages.toml");
        let project = Path::new("/tmp/strop-lsp-languages-mixed/proj/.strop/languages.toml");
        let loaded = Languages::load_layers(
            Some(LayerText {
                path: bad_xdg,
                content: Ok(Some("[language-server.pyright\ncommand =")),
            }),
            Some(LayerText {
                path: project,
                content: Ok(Some(
                    r#"
[language-server.pyright.config.python.analysis]
extraPaths = ["proj"]

[language.python]
language-servers = ["pyright"]
"#,
                )),
            }),
        );
        let diagnostics = loaded.layer_diagnostics();
        assert_eq!(diagnostics.len(), 1, "only the broken layer reports");
        assert_eq!(diagnostics[0].path, bad_xdg);
        assert_eq!(
            loaded.project_root.as_deref(),
            Some(Path::new("/tmp/strop-lsp-languages-mixed/proj"))
        );
        // the valid project layer still applies: its config reaches the
        // initialize payload untouched
        let spec = registry::for_extension(".py", &loaded).unwrap();
        assert_eq!(spec.command, "pyright-langserver");
        let extra = &spec.init_options.unwrap()["python"]["analysis"]["extraPaths"];
        assert_eq!(extra, &serde_json::json!(["proj"]));
    }

    #[test]
    fn every_broken_layer_reports_its_own_path() {
        let bad_xdg = Path::new("/tmp/strop-lsp-languages-both-broken/xdg/languages.toml");
        let bad_project = Path::new("/tmp/strop-lsp-languages-both-broken/.strop/languages.toml");
        let loaded = Languages::load_layers(
            Some(LayerText {
                path: bad_xdg,
                content: Ok(Some("= no")),
            }),
            Some(LayerText {
                path: bad_project,
                content: Ok(Some("language-server = 3")),
            }),
        );
        let paths: Vec<_> = loaded
            .layer_diagnostics()
            .iter()
            .map(|d| d.path.as_path())
            .collect();
        // layer order: XDG then project
        assert_eq!(paths, [bad_xdg, bad_project]);
        // embedded fallback still resolves for both layers' languages
        assert!(registry::for_extension(".rs", &loaded).is_some());
        assert!(registry::for_extension(".py", &loaded).is_some());
    }

    #[test]
    fn unspawnable_and_unknown_names_warn() {
        let merged = Languages::merge(
            None,
            Some(file(
                r#"
[language-server.ghost]
args = ["x"]

[language.python]
language-servers = ["nope"]
"#,
            )),
        );
        assert!(merged.warnings().iter().any(|w| w.contains("ghost")));
        assert!(merged.warnings().iter().any(|w| w.contains("nope")));
        // an override that resolves to nothing falls back to the
        // embedded server — losing LSP over a typo would be worse
        let spec = registry::for_extension(".py", &merged).unwrap();
        assert_eq!(spec.name, "pyright");
    }

    #[test]
    fn helix_extra_keys_are_ignored() {
        // a pasted helix entry carrying keys we don't speak must still
        // parse and apply the parts we do (0012 §3)
        let merged = Languages::merge(
            None,
            Some(file(
                r#"
[language-server.pyright]
scope = "source.python"

[language.python]
file-types = ["py"]
roots = ["pyproject.toml"]
language-servers = ["pyright"]
"#,
            )),
        );
        assert!(merged.warnings().is_empty());
        assert_eq!(
            registry::for_extension(".py", &merged).unwrap().name,
            "pyright"
        );
    }

    #[test]
    fn remote_layers_merge_xdg_with_fetched_project_only() {
        let xdg_file = Path::new("/xdg/languages.toml");
        let xdg_text = r#"
[language-server.remote-helper]
command = "remote-helper"
"#;
        let remote_project = Path::new("/srv/proj/.strop/languages.toml");
        let bytes = br#"
[language.rust]
language-servers = ["remote-helper"]
"#
        .to_vec();
        let merged = Languages::load_remote_layers(
            Some(LayerText {
                path: xdg_file,
                content: Ok(Some(xdg_text)),
            }),
            Some(RemoteLayer {
                endpoint: &strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example")
                    .unwrap(),
                path: remote_project,
                bytes: &bytes,
            }),
        );
        assert_eq!(merged.project_root.as_deref(), Some(Path::new("/srv/proj")));
        let spec = registry::for_extension(".rs", &merged).unwrap();
        assert_eq!(spec.command, "remote-helper");
        assert!(!spec.project_executable);
        assert!(merged.layer_diagnostics().is_empty());
    }

    #[test]
    fn malformed_remote_layer_diagnoses_the_endpoint_not_a_local_path() {
        let merged = Languages::load_remote_layers(
            None,
            Some(RemoteLayer {
                endpoint: &strop_core::workspace::RemoteEndpoint::parse("ssh://builder.example")
                    .unwrap(),
                path: Path::new("/srv/proj/.strop/languages.toml"),
                bytes: b"not toml at all [[".to_vec().as_slice(),
            }),
        );
        let diagnostics = merged.layer_diagnostics();
        assert_eq!(diagnostics.len(), 1);
        let text = diagnostics[0].display();
        assert!(
            text.starts_with("ssh://builder.example/srv/proj/.strop/languages.toml"),
            "{text}"
        );
    }

    #[test]
    fn textwidth_layers_project_over_xdg() {
        let merged = Languages::load_layers(
            Some(LayerText {
                path: Path::new("/xdg/languages.toml"),
                content: Ok(Some("[language.rust]\ntextwidth = 100\n")),
            }),
            Some(LayerText {
                path: Path::new("/proj/.strop/languages.toml"),
                content: Ok(Some("[language.rust]\ntextwidth = 72\n")),
            }),
        );
        assert_eq!(merged.textwidth("rust"), Some(72));
        assert_eq!(merged.textwidth("markdown"), None);
    }

    #[test]
    fn formatter_layers_project_over_xdg_and_tracks_trust_provenance() {
        let merged = Languages::load_layers(
            Some(LayerText {
                path: Path::new("/xdg/languages.toml"),
                content: Ok(Some(
                    "[language.python]\nformatter = { command = \"black\", args = [\"-\"] }\n\n\
                     [language.sh]\nformatter = { command = \"shfmt\", args = [\"-\"] }\n",
                )),
            }),
            Some(LayerText {
                path: Path::new("/proj/.strop/languages.toml"),
                content: Ok(Some(
                    "[language.python]\nformatter = { command = \"ruff\", args = [\"format\", \"--stdin-filename\", \"{file}\", \"-\"] }\n\n\
                     [language.sh]\ntextwidth = 72\n",
                )),
            }),
        );
        let py = merged.formatter("python").expect("python formatter");
        assert_eq!(py.command, "ruff");
        assert_eq!(py.args, vec!["format", "--stdin-filename", "{file}", "-"]);
        assert!(py.from_project);
        assert_eq!(py.project_root.as_deref(), Some(Path::new("/proj")));

        // Project layer set only textwidth on sh, so XDG formatter survives untainted.
        let sh = merged.formatter("sh").expect("sh formatter");
        assert_eq!(sh.command, "shfmt");
        assert!(!sh.from_project);
    }

    #[test]
    fn grammar_layers_track_trust_provenance() {
        let merged = Languages::load_layers(
            Some(LayerText {
                path: Path::new("/xdg/languages.toml"),
                content: Ok(Some("[language.nix]\ngrammar = \"grammars/nix.wasm\"\n")),
            }),
            Some(LayerText {
                path: Path::new("/proj/.strop/languages.toml"),
                content: Ok(Some("[language.zig]\ngrammar = \"zig.wasm\"\n")),
            }),
        );
        let nix = merged.grammar("nix").expect("nix grammar");
        assert_eq!(nix.path, Path::new("grammars/nix.wasm"));
        assert!(!nix.from_project);
        let zig = merged.grammar("zig").expect("zig grammar");
        assert_eq!(zig.path, Path::new("zig.wasm"));
        assert!(zig.from_project);
    }
}
