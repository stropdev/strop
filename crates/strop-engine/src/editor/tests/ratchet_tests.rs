//! The integration tests see only the public facade. The ratchets on the
//! `Editor` god object (fields and `impl Editor` blocks) and on the module
//! cycle live in `.github/scripts/engine-ratchets.py`: tests don't test
//! source text, and a count of source text is a script's job.

/// `tests/` is the public-facade oracle: a test there that reaches in with
/// `#[path]` or a `pub(crate)` re-export no longer proves anything about the
/// facade (#488).
fn leaks_inside_access(source: &str) -> Vec<&str> {
    without_line_comments_lines(source)
        .into_iter()
        .filter(|line| line.contains("#[path") || line.contains("pub(crate)"))
        .collect()
}

fn without_line_comments_lines(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect()
}

fn rust_files(directory: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn the_integration_tests_see_only_the_public_facade() {
    let mut files = Vec::new();
    rust_files(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests"),
        &mut files,
    );
    assert!(!files.is_empty(), "no integration tests found");
    for file in files {
        let source = std::fs::read_to_string(&file).unwrap();
        let leaks = leaks_inside_access(&source);
        assert!(
            leaks.is_empty(),
            "{} reaches past the public facade: {leaks:?}",
            file.display()
        );
    }
}

#[test]
fn the_facade_check_finds_path_attributes_and_crate_visibility() {
    assert_eq!(
        leaks_inside_access("#[path = \"../src/x.rs\"]\nmod x;\n"),
        ["#[path = \"../src/x.rs\"]"]
    );
    assert_eq!(
        leaks_inside_access("pub(crate) use a::B;\n"),
        ["pub(crate) use a::B;"]
    );
    assert!(leaks_inside_access("// pub(crate) in a comment\npub fn f() {}\n").is_empty());
}
