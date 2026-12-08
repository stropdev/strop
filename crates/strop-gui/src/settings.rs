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
        Ok(config)
    }
}
