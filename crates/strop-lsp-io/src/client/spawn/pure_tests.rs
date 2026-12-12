use super::*;

#[test]
fn spawn_errors_read_as_sentences() {
    assert_eq!(
        SpawnError::RootUri.to_string(),
        "the workspace root is not an absolute path"
    );
    assert_eq!(
        SpawnError::Startup("no runtime".into()).to_string(),
        "no runtime"
    );
}
