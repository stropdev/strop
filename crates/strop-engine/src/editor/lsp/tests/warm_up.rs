use super::super::attach::{AttachDecision, AttachKey, Attachment};
use super::*;
use strop_core::workspace::Filesystem;
use strop_picker::{WarmHint, WarmProject};

fn warm_editor(dir: &std::path::Path) -> Editor {
    let mut editor = Editor::new_in(Buffer::from_text(""), dir.to_path_buf());
    editor.lsp_state.attach.enabled = true;
    editor.open_picker(strop_picker::Listing::WorkspaceSymbols);
    editor
}

fn rust_key(root: &std::path::Path) -> AttachKey {
    AttachKey {
        target: Filesystem::Local,
        language: "rust".into(),
        path: root.to_path_buf(),
    }
}

fn candidate(root: PathBuf, language: &str) -> WarmProject {
    WarmProject {
        root,
        hint: WarmHint::Language(language.into()),
    }
}

fn ambiguous(root: PathBuf) -> WarmProject {
    WarmProject {
        root,
        hint: WarmHint::AmbiguousPackage,
    }
}

#[test]
fn unavailable_hint_cannot_launch_or_hide_a_supported_binding() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = warm_editor(dir.path());
    let root = dir.path().join("multilingual");
    let key = rust_key(&root);
    editor
        .lsp_state
        .attach
        .pending
        .insert(key.clone(), WorkerId::new(77));
    editor.lsp_warm_scope_projects(vec![
        candidate(root.clone(), "unknown"),
        candidate(root, "rust"),
    ]);
    assert_eq!(editor.lsp_state.attach.pending.len(), 1);
    assert!(editor.lsp_state.attach.pending.contains_key(&key));
    let glue = editor.picker.active.as_ref().unwrap();
    assert_eq!(glue.picker.pinned_tail, 1);
    assert!(glue
        .picker
        .items
        .iter()
        .last()
        .unwrap()
        .text
        .contains("no language server for unknown"));
}

#[test]
fn warm_up_requires_services_and_the_symbols_picker() {
    let dir = tempfile::tempdir().unwrap();
    // Services never started: nothing queues, nothing spawns.
    let mut cold = Editor::new_in(Buffer::from_text(""), dir.path().to_path_buf());
    cold.open_picker(strop_picker::Listing::WorkspaceSymbols);
    cold.lsp_warm_scope_projects(vec![candidate(dir.path().join("p"), "rust")]);
    assert!(cold.lsp_state.attach.warm_queue.is_empty());
    let mut warm = warm_editor(dir.path());
    // An ambiguous marker queues but maps to no language: the
    // queue drains past it with nothing in flight.
    warm.lsp_warm_scope_projects(vec![ambiguous(dir.path().join("web"))]);
    assert!(warm.lsp_state.attach.warm_queue.is_empty());
    assert!(warm.lsp_state.attach.pending.is_empty());
    // A project already pending discovery is not rediscovered:
    // the candidate drains, the pending key stays exactly one.
    let root = dir.path().join("p");
    let key = rust_key(&root);
    let ticket = WorkerId::new(77);
    warm.lsp_state.attach.pending.insert(key.clone(), ticket);
    warm.lsp_warm_scope_projects(vec![candidate(root, "rust")]);
    assert!(warm.lsp_state.attach.warm_queue.is_empty());
    assert_eq!(
        warm.lsp_state.attach.pending.get(&key),
        Some(&ticket),
        "the live attempt is neither duplicated nor superseded"
    );
    // Installing another surface ends warm-up entirely.
    warm.lsp_state
        .attach
        .warm_queue
        .push_back(candidate(dir.path().join("q"), "rust"));
    warm.open_picker(strop_picker::Listing::Files);
    assert!(
        warm.lsp_state.attach.warm_queue.is_empty(),
        "installing another surface ends warm-up"
    );
}

#[test]
fn live_placements_and_sticky_refusals_are_never_rediscovered() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("engine");
    let mut editor = warm_editor(dir.path());
    // An attachment already serves this (language, root): warm-up
    // must not rediscover or supersede it.
    editor.lsp_state.attach.attached.push(Attachment {
        language: "rust".into(),
        root: root.clone(),
        server: ServerId::new(31),
        target: Filesystem::Local,
    });
    editor.lsp_warm_scope_projects(vec![candidate(root.clone(), "rust")]);
    assert!(editor.lsp_state.attach.warm_queue.is_empty());
    assert!(editor.lsp_state.attach.pending.is_empty());
    // A sticky refusal for another project is respected — no spawn,
    // the queue drains past it.
    let other = dir.path().join("tools");
    editor.lsp_state.attach.refused.insert(
        AttachKey {
            target: Filesystem::Local,
            language: "rust".into(),
            path: other.clone(),
        },
        AttachDecision::NoServer,
    );
    editor.lsp_warm_scope_projects(vec![candidate(other, "rust")]);
    assert!(editor.lsp_state.attach.pending.is_empty());
}

#[test]
fn ambiguous_marker_records_a_cold_status_row() {
    use crate::editor::picker::status::{ProjectStatus, ProjectStatusKind};
    let dir = tempfile::tempdir().unwrap();
    let mut editor = warm_editor(dir.path());
    let web = dir.path().join("web");
    editor.lsp_warm_scope_projects(vec![ambiguous(web.clone())]);
    let glue = editor.picker.active.as_ref().unwrap();
    assert_eq!(
        glue.workspace.project_statuses(),
        vec![(
            web.clone(),
            ProjectStatus {
                kind: ProjectStatusKind::Ambiguous,
                language: None,
                reason: glue.workspace.project_statuses()[0].1.reason.clone(),
            }
        )],
        "the ambiguous project records exactly one cold status"
    );
    assert!(
        glue.workspace.project_statuses()[0]
            .1
            .reason
            .contains("package.json"),
        "the reason names the ambiguous marker"
    );
    // The row is the pinned tail: chip + `name  path · reason`,
    // never filtered, never a symbol candidate.
    assert_eq!(glue.picker.pinned_tail, 1);
    let row = glue.picker.items.iter().last().unwrap();
    assert_eq!(row.badge.as_deref(), Some("cold"));
    assert!(row.text.starts_with("web  "), "{row:?}");
    assert!(row.text.contains("· "), "{row:?}");
    assert!(
        matches!(row.payload, strop_picker::Payload::ProjectStatus(_)),
        "status rows are never symbol locations"
    );
}

#[test]
fn sticky_refusal_records_its_status_row() {
    use crate::editor::picker::status::ProjectStatusKind;
    let dir = tempfile::tempdir().unwrap();
    let mut editor = warm_editor(dir.path());
    let root = dir.path().join("tools");
    editor.lsp_state.attach.refused.insert(
        AttachKey {
            target: Filesystem::Local,
            language: "rust".into(),
            path: root.clone(),
        },
        AttachDecision::NoServer,
    );
    editor.lsp_warm_scope_projects(vec![candidate(root.clone(), "rust")]);
    let glue = editor.picker.active.as_ref().unwrap();
    assert_eq!(glue.workspace.project_statuses().len(), 1);
    assert_eq!(glue.workspace.project_statuses()[0].0, root);
    assert_eq!(
        glue.workspace.project_statuses()[0].1.kind,
        ProjectStatusKind::NoServer
    );
    assert!(
        glue.workspace.project_statuses()[0]
            .1
            .reason
            .contains("rust"),
        "the refusal reason is actionable"
    );
    assert!(
        editor.lsp_state.attach.pending.is_empty(),
        "sticky refusals are not rediscovered"
    );
}

#[test]
fn surface_change_clears_project_statuses() {
    let dir = tempfile::tempdir().unwrap();
    let mut editor = warm_editor(dir.path());
    editor.lsp_warm_scope_projects(vec![ambiguous(dir.path().join("web"))]);
    assert_eq!(
        editor
            .picker
            .active
            .as_ref()
            .unwrap()
            .workspace
            .project_statuses()
            .len(),
        1
    );
    // An in-flight warm attempt's tracking dies with the surface too.
    let key = AttachKey {
        target: Filesystem::Local,
        language: "rust".into(),
        path: dir.path().join("api"),
    };
    editor
        .lsp_state
        .attach
        .pending
        .insert(key.clone(), WorkerId::new(9));
    editor.lsp_state.attach.warm_attempts.insert(key);
    editor.open_picker(strop_picker::Listing::Files);
    assert!(editor.lsp_state.attach.warm_queue.is_empty());
    assert!(editor.lsp_state.attach.warm_attempts.is_empty());
    let glue = editor.picker.active.as_ref().unwrap();
    assert!(glue.workspace.project_statuses().is_empty());
    assert!(glue
        .picker
        .items
        .iter()
        .all(|item| !matches!(item.payload, strop_picker::Payload::ProjectStatus(_))));
}

#[test]
fn warm_completion_records_no_server_status_row() {
    use crate::editor::picker::status::ProjectStatusKind;
    let dir = tempfile::tempdir().unwrap();
    let mut editor = warm_editor(dir.path());
    let root = dir.path().join("api");
    // The NoServer fixture shape (attach.rs): local target, the
    // project root, no layer diagnostics.
    let key = AttachKey {
        target: Filesystem::Local,
        language: "nosuchlanguage".into(),
        path: root.clone(),
    };
    let ticket = issue_ticket(&mut editor);
    editor.lsp_state.attach.pending.insert(key.clone(), ticket);
    editor.lsp_state.attach.warm_attempts.insert(key);
    editor.handle_lsp_attach(AttachRecord {
        ticket,
        server: None,
        language: "nosuchlanguage".into(),
        name: "nosuchlanguage".into(),
        root: root.clone(),
        target: Filesystem::Local,
        outcome: AttachDecision::NoServer,
        layers: Vec::new(),
    });
    // The transient status line keeps its exact behavior.
    assert_eq!(
        editor.world.message,
        "no language server for nosuchlanguage"
    );
    let glue = editor.picker.active.as_ref().unwrap();
    assert_eq!(glue.workspace.project_statuses().len(), 1);
    assert_eq!(glue.workspace.project_statuses()[0].0, root);
    assert_eq!(
        glue.workspace.project_statuses()[0].1.kind,
        ProjectStatusKind::NoServer
    );
    let row = glue.picker.items.iter().last().unwrap();
    assert_eq!(row.badge.as_deref(), Some("no srv"));
    assert!(row.text.contains("api  "), "{row:?}");
    assert!(row.text.contains("no language server"), "{row:?}");
    // A document attach completion (no warm-attempt tracking)
    // never records a project status.
    let doc_key = AttachKey {
        target: Filesystem::Local,
        language: "rust".into(),
        path: dir.path().join("opened.rs"),
    };
    let doc_ticket = issue_ticket(&mut editor);
    editor.lsp_state.attach.pending.insert(doc_key, doc_ticket);
    editor.handle_lsp_attach(AttachRecord {
        ticket: doc_ticket,
        server: None,
        language: "rust".into(),
        name: "rust-analyzer".into(),
        root: dir.path().to_path_buf(),
        target: Filesystem::Local,
        outcome: AttachDecision::NoServer,
        layers: Vec::new(),
    });
    assert_eq!(
        editor
            .picker
            .active
            .as_ref()
            .unwrap()
            .workspace
            .project_statuses()
            .len(),
        1,
        "only warm-up completions record project statuses"
    );
}

#[test]
fn status_row_accepts_as_directory_never_a_symbol() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("web")).unwrap();
    let mut editor = warm_editor(dir.path());
    let web = dir.path().join("web");
    editor.lsp_warm_scope_projects(vec![ambiguous(web.clone())]);
    editor.wait_picker();
    {
        let glue = editor.picker.active.as_ref().unwrap();
        let row = glue
            .picker
            .current()
            .expect("the status row survives ranking");
        assert_eq!(row.badge.as_deref(), Some("cold"));
        assert!(row.text.contains("web"), "{row:?}");
        assert!(row.text.contains('·'), "{row:?}");
    }
    let jumps = editor.view().jumps.entries.len();
    editor.feed(strop_core::frontend_input::Key::Enter);
    editor.wait_io().unwrap();
    assert_eq!(
        editor.directory().unwrap().location.path,
        web,
        "Enter browses the project root"
    );
    assert_eq!(
        editor.view().jumps.entries.len(),
        jumps,
        "a status row never lands as a symbol jump"
    );
}
