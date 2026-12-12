use super::*;
use crate::registry;

fn project_layer(dir: &Path, text: &str) -> PathBuf {
    let layer = dir.join(".strop");
    std::fs::create_dir_all(&layer).unwrap();
    let path = layer.join("languages.toml");
    std::fs::write(&path, text).unwrap();
    path
}

fn spec_executable(text: &str, extension: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let path = project_layer(dir.path(), text);
    let loaded = Languages::load(None, Some(&path));
    registry::for_extension(extension, &loaded)
        .unwrap()
        .project_executable
}

#[test]
fn a_project_command_is_executable_content() {
    assert!(spec_executable(
        "[language-server.mine]\ncommand = \"mine\"\n[language.rust]\nlanguage-servers = [\"mine\"]\n",
        ".rs"
    ));
}

#[test]
fn project_arguments_alone_are_executable_content() {
    assert!(spec_executable(
        "[language-server.rust-analyzer]\nargs = [\"--evil\"]\n",
        ".rs"
    ));
}

#[test]
fn project_options_alone_are_not_executable_content() {
    assert!(!spec_executable(
        "[language-server.pyright.config.python]\nx = 1\n",
        ".py"
    ));
}

#[test]
fn an_opened_project_layer_is_read_from_the_handle() {
    let dir = tempfile::tempdir().unwrap();
    let path = project_layer(
        dir.path(),
        "[language-server.mine]\ncommand = \"mine\"\n[language.rust]\nlanguage-servers = [\"mine\"]\n",
    );
    let file = std::fs::File::open(&path).unwrap();
    let loaded = Languages::load_opened(None, &path, file);
    let spec = registry::for_extension(".rs", &loaded).unwrap();
    assert_eq!(spec.command, "mine");
    assert!(spec.project_executable);
    assert_eq!(loaded.project_root.as_deref(), Some(dir.path()));
}

#[test]
fn a_missing_layer_is_silent_and_an_unreadable_one_is_diagnosed() {
    let dir = tempfile::tempdir().unwrap();
    let missing = Languages::load(Some(&dir.path().join("absent.toml")), None);
    assert!(missing.layer_diagnostics().is_empty());
    // A directory exists but cannot be read as a layer.
    let unreadable = Languages::load(Some(dir.path()), None);
    let diagnostics = unreadable.layer_diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].path, dir.path());
    assert!(diagnostics[0].message.ends_with("layer ignored"));
}

#[test]
fn the_user_layer_lives_under_the_config_directory() {
    let path = xdg_path().expect("HOME or XDG_CONFIG_HOME is set");
    assert!(path.ends_with("strop/languages.toml"), "{path:?}");
    assert!(path.is_absolute() || std::env::var_os("XDG_CONFIG_HOME").is_some());
}
