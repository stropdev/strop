use serde::Deserialize;
use std::{fs, io, path::Path};
#[derive(Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub distro: Option<String>,
    pub user: Option<String>,
    pub cwd: String,
    pub strop: String,
    pub font: String,
    pub font_size: f32,
    /// Name of a session server to attach to (`strop session attach`); `None` starts a
    /// fresh editor that ends with the window.
    pub session: Option<String>,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            distro: None,
            user: None,
            cwd: "~".into(),
            strop: "strop".into(),
            font: "Consolas".into(),
            font_size: 15.,
            session: None,
        }
    }
}
impl Settings {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("gui.toml: {e}")),
        };
        let config: Self = toml::from_str(&text).map_err(|e| format!("gui.toml: {e}"))?;
        if !(6.0..=96.0).contains(&config.font_size) {
            return Err("gui.toml: font_size must be between 6 and 96".into());
        }
        for (name, v) in [
            ("cwd", Some(&config.cwd)),
            ("strop", Some(&config.strop)),
            ("font", Some(&config.font)),
            ("distro", config.distro.as_ref()),
            ("user", config.user.as_ref()),
        ] {
            if v.is_some_and(|s| s.trim().is_empty() || s.contains('\0')) {
                return Err(format!("gui.toml: invalid {name}"));
            }
        }
        if let Some(name) = &config.session
            && let Err(why) = check_session_name(name)
        {
            return Err(format!("gui.toml: {why}"));
        }
        Ok(config)
    }
}
/// The names `strop session` accepts (`session_server/paths.rs`), checked here so a typo is
/// reported before WSL is started.
pub fn check_session_name(name: &str) -> Result<(), String> {
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    if name.is_empty() || name.len() > 64 || name.starts_with('.') || !name.chars().all(plain) {
        return Err(format!(
            "invalid session {name:?}: use up to 64 letters, digits, '.', '_' or '-', not starting with '.'"
        ));
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_names_follow_the_servers_rule() {
        for bad in ["", ".hidden", "a/b", "a b", "x\0y", &"n".repeat(65)] {
            assert!(check_session_name(bad).is_err(), "{bad:?}");
        }
        for good in ["default", "work-1", "a.b_c", &"n".repeat(64)] {
            assert!(check_session_name(good).is_ok(), "{good:?}");
        }
    }
    #[test]
    fn the_session_key_loads_and_a_bad_name_is_refused() {
        let dir = std::env::temp_dir().join(format!("strop-gui-settings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("gui.toml");
        std::fs::write(&file, "session = \"work\"\n").unwrap();
        assert_eq!(
            Settings::load(&file).unwrap().session.as_deref(),
            Some("work")
        );
        std::fs::write(&file, "session = \"a/b\"\n").unwrap();
        assert!(
            Settings::load(&file)
                .err()
                .unwrap()
                .contains("invalid session")
        );
        assert_eq!(
            Settings::load(&dir.join("none.toml")).unwrap().session,
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
