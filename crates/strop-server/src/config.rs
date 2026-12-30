//! Load the user's config at startup. The engine receives the settings,
//! not access to the environment or the file.

pub use strop_core::theme::{Rgb, ThemeId};
use strop_engine::config::Config;
use strop_host::cap::{HostCaps, LocalFs, ProcessEnv};

/// Load the user config; errors are returned as a message for the
/// statusline — the editor always starts with defaults (0005 §2).
pub fn load(caps: &HostCaps) -> (Config, Option<String>) {
    let Some(path) = config_path(&caps.env) else {
        return (Config::default(), None);
    };
    load_from(caps.files, &path)
}

/// Load the user config file; absent is defaults, malformed is
/// defaults plus the message.
fn load_from(files: LocalFs, path: &std::path::Path) -> (Config, Option<String>) {
    let text = match files.read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return (Config::default(), None);
        }
        Err(error) => {
            return (
                Config::default(),
                Some(format!(
                    "config {}: {error} — using defaults",
                    path.display()
                )),
            );
        }
    };
    match parse(&text) {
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
            Config::default(),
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
    Ok((
        validate_user_keys(accepts(&kept)?, &mut rejected),
        rejected,
        migration,
    ))
}

fn validate_user_keys(mut config: Config, rejected: &mut Vec<(String, String)>) -> Config {
    rejected.extend(strop_engine::editor::user_keys::sanitize_config(
        &mut config.keys,
    ));
    config
}

/// One parsed file: the config, and the keys it named but could not use,
/// each with the reason, and a notice for a migrated theme.
type ParsedConfig = (Config, Vec<(String, String)>, Option<String>);

fn config_path(env: &ProcessEnv) -> Option<std::path::PathBuf> {
    Some(env.config_dir()?.join("config.toml"))
}

/// The location shown by `strop config`, including when the file is absent.
pub fn path_display(env: &ProcessEnv) -> String {
    config_path(env)
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| "no config dir".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tab_size() {
        let (config, rejected, _) = parse("tab_size = 2").unwrap();
        assert!(rejected.is_empty());
        assert_eq!(config.tab_size, 2);
        assert_eq!(config.indent(), "  ");
    }

    #[test]
    fn a_key_an_earlier_version_had_is_named_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let source = "tab_size = 8\nindent_detect = false\ncursor_fade = false\n\
                      [language.go]\ntab_size = 8\n[completion]\nenabled = false\nauto_popup = false\n";
        std::fs::write(&path, source).unwrap();
        let (config, error) = load_from(strop_host::cap::mint_host_caps().files, &path);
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
            let (config, rejected, _) = parse(source).unwrap();
            assert_eq!(config.tab_size, Config::default().tab_size, "{source}");
            assert_eq!(rejected.len(), 1, "{source}");
            assert_eq!(rejected[0].0, "tab_size", "{source}");
        }
        assert!(
            parse("tab_size = ").is_err(),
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
            let (config, message) = load_from(strop_host::cap::mint_host_caps().files, &path);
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
        let (config, error) = load_from(strop_host::cap::mint_host_caps().files, &path);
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
        let (config, error) = load_from(strop_host::cap::mint_host_caps().files, &path);
        assert!(error.is_none());
        assert_eq!(config.tab_size, Config::default().tab_size);
    }

    #[test]
    fn non_not_found_config_read_reports_error() {
        let dir = tempfile::tempdir().unwrap();
        let (config, error) = load_from(strop_host::cap::mint_host_caps().files, dir.path());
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
        let (config, error) = load_from(strop_host::cap::mint_host_caps().files, &path);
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
            let (config, error) = load_from(strop_host::cap::mint_host_caps().files, &path);
            let error =
                error.unwrap_or_else(|| panic!("unknown key {unknown_key:?} must be reported"));
            assert!(error.contains(unknown_key), "{error}");
            assert!(error.contains("the default is used"), "{error}");
            assert_eq!(config.tab_size, Config::default().tab_size);
            assert!(config.completion.auto_popup);
        }
    }
}
