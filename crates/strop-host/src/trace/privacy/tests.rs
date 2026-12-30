use crate::trace::*;

#[test]
fn metadata_scope_withholds_payload_and_restores_after_unwinding() {
    let _session = super::SESSION.lock();
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scoped.jsonl");
    let session = start(
        &path,
        TraceOptions {
            content: ContentPolicy::Full,
            ..TraceOptions::default()
        },
        crate::cap::mint_host_caps().clock,
    )
    .unwrap();
    let log = |secret: &'static str| {
        record(
            EventKind::Mutation,
            &serde_json::json!({"bytes":secret.len(),"text":capture_content().then_some(secret)}),
        )
    };
    without_content(|| {
        log("outer-private");
        without_content(|| log("nested-private"));
        log("still-private");
    });
    let panic = std::panic::catch_unwind(|| {
        without_content(|| {
            log("unwinding-private");
            panic!("exercise scope restoration");
        })
    });
    assert!(panic.is_err());
    log("public-after-scope");
    session.finish().unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    assert!(
        !text.contains("outer-private")
            && !text.contains("nested-private")
            && !text.contains("still-private")
            && !text.contains("unwinding-private")
    );
    assert!(text.contains("public-after-scope"));
    assert!(text.contains("\"bytes\":13"));
}
