use super::*;
use crate::registry;

fn spec_executable(text: &str, extension: &str) -> bool {
    let path = Path::new("/proj/.strop/languages.toml");
    let loaded = Languages::load_layers(
        None,
        Some(LayerText {
            path,
            content: Ok(Some(text)),
        }),
    );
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
fn a_missing_layer_is_silent_and_an_unreadable_one_is_diagnosed() {
    let missing = Languages::load_layers(
        Some(LayerText {
            path: Path::new("/tmp/absent.toml"),
            content: Ok(None),
        }),
        None,
    );
    assert!(missing.layer_diagnostics().is_empty());
    let unreadable = Languages::load_layers(
        Some(LayerText {
            path: Path::new("/tmp/dir"),
            content: Err("is a directory".into()),
        }),
        None,
    );
    let diagnostics = unreadable.layer_diagnostics();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].path, Path::new("/tmp/dir"));
    assert!(diagnostics[0].message.ends_with("layer ignored"));
}
