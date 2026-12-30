//! Symbols through the editor (0099 §6): what a press shows, what an edit
//! makes of a kept list, and what a build in flight may hold up — nothing.

use super::store::{Build, BuildId, Producer};
use super::{open, warm, SymbolState};
use crate::editor::events::Request;
use crate::editor::lsp::state::Binding;
use crate::editor::lsp::LspServer;
use crate::editor::trace::drive::Action;
use crate::editor::Editor;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc;
use strop_core::frontend_input::Key;
use strop_core::id::LineIndex;
use strop_core::Buffer;
use strop_lsp::{
    LspEvent, PositionEncoding, ProtoSymbol, ReplyContext, RequestId, RequestKind, RequestStamp,
    ServerColumn, ServerId, ServerLocation, ServerPosition,
};
use strop_picker::Kind;

mod scope;

const SOURCE: &str = "fn alpha() {}\nfn beta() {}\n";

fn editor(name: &str, text: &str) -> Editor {
    let mut buffer = Buffer::from_text(text);
    buffer.path = Some(PathBuf::from("/workspace").join(name));
    Editor::new_in(buffer, PathBuf::from("/workspace"))
}

/// One turn of the event loop, as the terminal and the headless driver
/// run it: the event, then the after-event work.
fn turn(editor: &mut Editor, key: Key) {
    editor
        .apply_recorded(Action::Event(Request::key(key).into()))
        .unwrap();
}

fn type_keys(editor: &mut Editor, keys: &str) {
    for key in keys.chars() {
        turn(editor, Key::Char(key));
    }
}

/// The picker's rows, or `None` when no symbols picker is open.
fn rows(editor: &Editor) -> Option<Vec<String>> {
    let glue = editor.picker.active.as_ref()?;
    (glue.picker.kind == Kind::Symbols).then(|| {
        glue.picker
            .items
            .iter()
            .map(|item| item.text.clone())
            .collect()
    })
}

fn row_of<'a>(rows: &'a [String], name: &str) -> &'a str {
    rows.iter()
        .find(|row| row.starts_with(name))
        .unwrap_or_else(|| panic!("no row for {name} in {rows:?}"))
}

#[test]
fn the_outline_is_built_ahead_of_the_key_and_a_press_starts_nothing() {
    let mut e = editor("lib.rs", SOURCE);
    turn(&mut e, Key::Esc);
    assert!(
        e.analysis.symbols.pending(),
        "the first event starts the build"
    );
    e.wait_analysis();
    open(&mut e);
    assert!(
        !e.analysis.symbols.pending(),
        "a kept list opens without a build"
    );
    let rows = rows(&e).expect("the picker opened in the same turn");
    assert!(row_of(&rows, "alpha").contains(":1"));
    assert!(row_of(&rows, "beta").contains(":2"));
}

#[test]
fn repeated_presses_share_the_worker_prepared_listing() {
    let mut e = editor("lib.rs", SOURCE);
    warm(&mut e);
    e.wait_analysis();
    open(&mut e);
    let prepared = |editor: &Editor| {
        let picker = &editor.picker.active.as_ref().unwrap().picker;
        let strop_picker::Rows::Prepared(list) = &picker.rows else {
            panic!("not prepared")
        };
        std::sync::Arc::clone(list)
    };
    let first = prepared(&e);
    assert!(e.picker.active.as_ref().unwrap().ranker.ticket().is_none());
    e.close_picker();
    open(&mut e);
    assert!(std::sync::Arc::ptr_eq(&first, &prepared(&e)));
}

#[test]
fn same_name_workspace_rebind_retires_prepared_document_rows() {
    let mut e = editor("lib.rs", SOURCE);
    warm(&mut e);
    e.wait_analysis();
    let root = strop_core::workspace::ResourceLocation::local(e.world.cwd.clone());
    e.world.workspaces.retire_root(root.clone());
    e.select_root(root).unwrap();
    open(&mut e);
    assert!(
        rows(&e).is_none(),
        "the old root's catalog was not installed"
    );
    e.wait_analysis();
    assert!(row_of(&rows(&e).unwrap(), "alpha").contains(":1"));
}

#[test]
fn an_outline_queued_before_a_server_becomes_ready_cannot_open() {
    let (release, gate) = mpsc::channel();
    let mut e = editor("lib.rs", SOURCE);
    let mut extractors = HashMap::new();
    e.analysis.symbols = SymbolState::with_extract(Box::new(move |work| {
        gate.recv().unwrap();
        super::outline::extract(&mut extractors, work)
    }));
    open(&mut e);
    serve(&mut e);
    release.send(()).unwrap();
    e.wait_analysis();
    assert_eq!(rows(&e), None);
    assert!(!e
        .analysis
        .symbols
        .store
        .has(e.current(), Producer::Outline, e.buf().revision()));
}

#[test]
fn a_retained_shard_requires_the_frozen_ropes_exact_bytes_and_grammar() {
    use super::outline::{extract, OutlineKey, Work};
    use strop_core::worker::{Ticket, WorkerId};
    use strop_syntax::languages::LanguageId;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.rs");
    let source = "fn\n  alpha() {}\n";
    std::fs::write(&path, source).unwrap();
    let mut e = Editor::new_in(Buffer::from_text(""), dir.path().to_owned());
    e.open_picker(strop_picker::Listing::WorkspaceSymbols);
    e.wait_picker();
    let shard = e
        .picker
        .active
        .as_ref()
        .unwrap()
        .inventory
        .workspace_witness("lib.rs".as_ref())
        .unwrap();
    let mut work = Work {
        ticket: Ticket {
            request: WorkerId::new(1),
            key: OutlineKey {
                document: e.current(),
                revision: e.buf().revision(),
                language: LanguageId::Rust,
                workspace: super::display_root(&e, e.current()).1,
            },
        },
        root: dir.path().to_owned(),
        shard: Some(shard),
        location: strop_core::workspace::ResourceLocation::local(path),
        rope: ropey::Rope::from_str(source),
        cancel: Default::default(),
    };
    let mut extractors = HashMap::new();
    let rows = extract(&mut extractors, &work).unwrap();
    assert!(extractors.is_empty(), "identical V2 bytes need no parser");
    let ranges = rows[0].span.ranges.unwrap();
    assert_eq!(ranges.selection, [(1, 2), (1, 7)]);
    assert_eq!(ranges.enclosing, [(0, 0), (1, 12)]);
    work.rope = ropey::Rope::from_str("fn\n  omega() {}\n");
    let rows = extract(&mut extractors, &work).unwrap();
    assert_eq!(rows[0].name, "omega", "same-size dirty rename must parse");
    work.rope = ropey::Rope::from_str(source);
    work.ticket.key.language = LanguageId::Python;
    extract(&mut extractors, &work).unwrap();
    assert!(extractors.contains_key(&LanguageId::Python));
}

#[test]
fn a_stale_list_is_never_served_after_an_edit() {
    let mut e = editor("lib.rs", SOURCE);
    turn(&mut e, Key::Esc);
    e.wait_analysis();
    open(&mut e);
    assert!(row_of(&rows(&e).unwrap(), "beta").contains(":2"));
    e.close_picker();

    // A line above `beta`: every kept row below it now names the wrong line.
    type_keys(&mut e, "O// moved");
    assert!(
        !e.analysis.symbols.pending(),
        "typing in Insert mode starts no build"
    );
    turn(&mut e, Key::Esc);
    assert!(e.analysis.symbols.pending(), "the finished edit starts one");

    // Pressed before the new build lands: the old rows must not appear.
    open(&mut e);
    assert_eq!(rows(&e), None, "nothing is shown from the old revision");
    e.wait_analysis();
    let rows = rows(&e).expect("the picker opens when the build lands");
    assert!(row_of(&rows, "alpha").contains(":2"), "{rows:?}");
    assert!(row_of(&rows, "beta").contains(":3"), "{rows:?}");
}

#[test]
fn an_edit_made_with_no_turn_in_between_still_misses() {
    // `feed` alone runs no after-event work: the kept list is one
    // revision behind and nothing has noticed yet.
    let mut e = editor("lib.rs", SOURCE);
    turn(&mut e, Key::Esc);
    e.wait_analysis();
    e.feed_text("O// moved");
    e.feed(Key::Esc);
    open(&mut e);
    assert_eq!(rows(&e), None);
    e.wait_analysis();
    assert!(row_of(&rows(&e).unwrap(), "beta").contains(":3"));
}

#[test]
fn a_build_overtaken_by_an_edit_is_dropped() {
    let (release, gate) = mpsc::channel::<()>();
    let mut e = editor("lib.rs", SOURCE);
    let mut extractors = HashMap::new();
    e.analysis.symbols = SymbolState::with_extract(Box::new(move |work| {
        gate.recv().ok();
        super::outline::extract(&mut extractors, work)
    }));
    turn(&mut e, Key::Esc);
    let first = *e.analysis.symbols.store.building().unwrap();
    type_keys(&mut e, "O// moved");
    turn(&mut e, Key::Esc);
    release.send(()).unwrap();
    release.send(()).unwrap();
    e.wait_analysis();
    assert!(
        !e.analysis
            .symbols
            .store
            .has(first.document, Producer::Outline, first.revision),
        "the overtaken build's list was not kept"
    );
    // the next turn builds for the text as it is
    turn(&mut e, Key::Esc);
    e.wait_analysis();
    open(&mut e);
    assert!(row_of(&rows(&e).unwrap(), "beta").contains(":3"));
}

#[test]
fn nothing_waits_for_a_build_that_is_stuck() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("lib.rs"), SOURCE).unwrap();
    std::fs::write(directory.path().join("other.rs"), "fn gamma() {}\n").unwrap();
    let (release, gate) = mpsc::channel::<()>();
    let mut buffer = Buffer::from_text(SOURCE);
    buffer.path = Some(PathBuf::from("lib.rs"));
    let mut e = Editor::new_in(buffer, directory.path().to_path_buf());
    let mut extractors = HashMap::new();
    e.analysis.symbols = SymbolState::with_extract(Box::new(move |work| {
        gate.recv().ok();
        super::outline::extract(&mut extractors, work)
    }));
    turn(&mut e, Key::Esc);
    assert!(
        e.analysis.symbols.pending(),
        "a build is in flight, and held"
    );

    // input and motion
    type_keys(&mut e, "ofn delta() {}");
    turn(&mut e, Key::Esc);
    type_keys(&mut e, "ggj");
    assert_eq!(e.buf().line_of(e.head()), 1);
    assert!(e.buf().text().to_string().contains("fn delta() {}"));

    // the finder lists
    e.open_picker(strop_picker::Listing::Files);
    e.wait_picker();
    let listed: Vec<String> = e
        .picker
        .active
        .as_ref()
        .unwrap()
        .picker
        .items
        .iter()
        .map(|item| item.text.clone())
        .collect();
    assert!(listed.iter().any(|path| path == "other.rs"), "{listed:?}");
    e.close_picker();

    // a save completes
    e.feed_text(":w!\r");
    e.wait_io().unwrap();
    assert!(std::fs::read_to_string(directory.path().join("lib.rs"))
        .unwrap()
        .contains("fn delta() {}"));

    assert!(
        e.analysis.symbols.pending(),
        "all of that happened with the build still held"
    );
    assert_eq!(rows(&e), None);

    // Released at last, its list is for text that no longer exists.
    release.send(()).unwrap();
    drop(release);
    e.wait_analysis();
    let revision = e.buf().revision();
    assert!(!e
        .analysis
        .symbols
        .store
        .has(e.current(), Producer::Outline, revision));
}

#[test]
fn a_file_with_no_grammar_and_no_server_says_so() {
    let mut e = editor("notes.txt", "alpha\n");
    turn(&mut e, Key::Esc);
    assert!(!e.analysis.symbols.pending(), "nothing to build");
    open(&mut e);
    assert_eq!(rows(&e), None);
    assert!(
        e.world.message.contains("document symbols"),
        "the refusal names the verb: {}",
        e.world.message
    );
}

// ---- the server's list ----------------------------------------------------

const SERVER: ServerId = ServerId::new(7);

/// The current document open on a ready server, as after `didOpen`.
fn serve(e: &mut Editor) {
    e.lsp_state.servers.push(LspServer {
        id: SERVER,
        name: "fake".into(),
        language: "rust".into(),
        root: PathBuf::from("/workspace"),
        target: strop_core::workspace::Filesystem::Local,
        client: None,
        ready: true,
    });
    let document = e.current();
    e.lsp_state.bindings.insert(
        document,
        Binding {
            server: SERVER,
            revision: e.buf().revision(),
            path: PathBuf::from("/workspace/lib.rs"),
            root: PathBuf::from("/workspace"),
            language: "rust".into(),
            target: strop_core::workspace::Filesystem::Local,
        },
    );
}

/// A `documentSymbol` request for the current document at its current
/// revision, owned as a build — what `start_server` registers before the
/// request leaves.
fn request(e: &mut Editor, id: u64, open: bool) -> ReplyContext {
    let stamp = RequestStamp {
        request: RequestId::new(id),
        server: SERVER,
        document: e.current(),
        revision: e.buf().revision(),
    };
    let workspace = super::display_root(e, stamp.document).1;
    e.analysis.symbols.store.begin(Build {
        id: BuildId::Server(stamp),
        document: stamp.document,
        revision: stamp.revision,
        producer: Producer::Server(SERVER),
        workspace,
        open,
    });
    ReplyContext {
        stamp,
        encoding: PositionEncoding::Utf8,
        kind: RequestKind::DocumentSymbols,
    }
}

fn symbol(name: &str, container: &str, kind: &str, line: usize, column: usize) -> ProtoSymbol {
    ProtoSymbol {
        name: name.into(),
        container: container.into(),
        kind: crate::editor::symbols::lsp_kind(kind),
        location: ServerLocation {
            doc: strop_core::workspace::ResourceLocation::local(PathBuf::from("/workspace/lib.rs")),
            position: ServerPosition {
                line: LineIndex::new(line),
                column: ServerColumn::new(column),
            },
        },
        span: strop_lsp::LineSpan::line(LineIndex::new(line)),
    }
}

fn reply(e: &mut Editor, context: ReplyContext, symbols: Vec<ProtoSymbol>) {
    e.handle_lsp_event(LspEvent::Symbols { context, symbols });
    e.wait_analysis();
}

#[test]
fn the_servers_reply_opens_the_picker_and_accepting_jumps() {
    // 0047 §1: the reply becomes picker rows; Enter lands on the
    // symbol and records a jumplist entry for ctrl-o.
    let mut e = editor(
        "lib.rs",
        "struct Foo;\nimpl Foo { fn bar() {} }\nfn main() {}\n",
    );
    serve(&mut e);
    e.feed_text("G");
    let origin = e.head();
    let context = request(&mut e, 0, true);
    reply(
        &mut e,
        context,
        vec![
            symbol("Foo", "", "Struct", 0, 7),
            symbol("bar", "Foo", "Method", 1, 14),
        ],
    );
    assert!(
        !e.scheduler.table.pending(),
        "the prepared list ended its ticket"
    );
    assert_eq!(e.scheduler.table.unknown_completions(), 0);
    let glue = e.picker.active.as_ref().expect("the symbols picker opened");
    assert_eq!(glue.picker.kind, Kind::Symbols);
    let items = &glue.picker.items;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].badge.as_deref(), Some("struct"), "kind chip");
    assert!(items[0].text.contains("Foo") && items[0].text.contains(":1"));
    assert_eq!(items[1].badge.as_deref(), Some("meth"));
    assert!(
        items[1].text.contains("bar")
            && items[1].text.contains("Foo")
            && items[1].text.contains(":2")
    );
    e.wait_picker();
    e.feed(Key::Enter);
    assert!(!e.picker_open());
    assert_eq!(e.head(), 7, "landed on the struct identifier");
    e.feed(Key::CtrlO);
    assert_eq!(e.head(), origin, "ctrl-o returns to the pre-jump spot");
}

/// The tape records the reply context alone for the prepare call, as it did
/// before the call held a ticket.
#[test]
fn preparing_a_server_list_records_the_context_it_always_recorded() {
    use strop_core::trace::replay::{Node, Tape};
    let mut e = editor("lib.rs", SOURCE);
    serve(&mut e);
    let context = request(&mut e, 0, false);
    e.world.tape = std::rc::Rc::new(Tape::fixture(|operation, _| match operation {
        "analysis.start" => Ok(serde_json::json!({"Ok": null})),
        _ => Ok(serde_json::Value::Null),
    }));
    e.handle_lsp_event(LspEvent::Symbols {
        context,
        symbols: vec![symbol("alpha", "", "Function", 0, 3)],
    });
    let asked: Vec<_> = e
        .world
        .tape
        .fixture_nodes()
        .into_iter()
        .filter_map(|node| match node {
            Node::Request {
                operation,
                arguments,
            } if operation == "symbols.prepare_server" => Some(arguments),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [serde_json::to_value(context).unwrap()]);
    assert!(e.scheduler.table.pending(), "the call holds a ticket");
}

#[test]
fn a_second_press_at_the_same_revision_asks_nobody() {
    let mut e = editor("lib.rs", SOURCE);
    serve(&mut e);
    let context = request(&mut e, 0, false);
    reply(&mut e, context, vec![symbol("alpha", "", "Function", 0, 3)]);
    assert_eq!(rows(&e), None, "a background reply opens nothing");

    for _ in 0..2 {
        open(&mut e);
        assert!(
            !e.analysis.symbols.pending(),
            "the kept list answers: no request is owned"
        );
        assert_eq!(rows(&e).unwrap().len(), 1);
        e.close_picker();
    }

    // After an edit the kept list is for another revision: the press goes
    // to the server (this fixture has no connection, so it is refused in
    // words) and the old row is not shown.
    e.feed_text("Ofn first() {}");
    e.feed(Key::Esc);
    open(&mut e);
    assert_eq!(rows(&e), None);
    assert!(e.world.message.starts_with("lsp:"), "{}", e.world.message);
}

#[test]
fn a_reply_for_text_that_has_changed_is_dropped() {
    let mut e = editor("lib.rs", SOURCE);
    serve(&mut e);
    let context = request(&mut e, 0, true);
    let asked_at = e.buf().revision();
    e.feed_text("Ofn first() {}");
    e.feed(Key::Esc);
    reply(&mut e, context, vec![symbol("alpha", "", "Function", 0, 3)]);
    assert_eq!(rows(&e), None, "rows of the old text are not shown");
    assert!(!e
        .analysis
        .symbols
        .store
        .has(e.current(), Producer::Server(SERVER), asked_at));
    assert!(
        e.world.message.contains("the buffer changed"),
        "{}",
        e.world.message
    );
}

#[test]
fn a_restarted_servers_lists_are_gone() {
    let mut e = editor("lib.rs", SOURCE);
    serve(&mut e);
    let context = request(&mut e, 0, false);
    reply(&mut e, context, vec![symbol("alpha", "", "Function", 0, 3)]);
    let (document, revision) = (e.current(), e.buf().revision());
    assert!(e
        .analysis
        .symbols
        .store
        .has(document, Producer::Server(SERVER), revision));

    // a request in flight when the server dies: its reply is nobody's
    let late = request(&mut e, 1, true);
    e.lsp_failed(SERVER);
    assert!(!e
        .analysis
        .symbols
        .store
        .has(document, Producer::Server(SERVER), revision));
    reply(&mut e, late, vec![symbol("alpha", "", "Function", 0, 3)]);
    assert_eq!(rows(&e), None);
    assert!(!e
        .analysis
        .symbols
        .store
        .has(document, Producer::Server(SERVER), revision));

    // with no server the outline answers
    turn(&mut e, Key::Esc);
    e.wait_analysis();
    open(&mut e);
    assert_eq!(rows(&e).unwrap().len(), 2);
}

#[test]
fn an_empty_reply_names_the_document_and_is_kept() {
    let mut e = editor("lib.rs", SOURCE);
    serve(&mut e);
    let context = request(&mut e, 0, true);
    reply(&mut e, context, Vec::new());
    assert_eq!(rows(&e), None);
    assert_eq!(e.world.message, "no symbols in this document");
    e.world.message.clear();
    open(&mut e);
    assert!(!e.analysis.symbols.pending());
    assert_eq!(e.world.message, "no symbols in this document");
}

#[test]
fn closing_the_buffer_drops_its_lists() {
    let mut e = editor("lib.rs", SOURCE);
    turn(&mut e, Key::Esc);
    e.wait_analysis();
    let (document, revision) = (e.current(), e.buf().revision());
    assert!(e
        .analysis
        .symbols
        .store
        .has(document, Producer::Outline, revision));
    e.analysis
        .forget(crate::editor::analysis::AnalysisTarget::Document(document));
    assert!(!e
        .analysis
        .symbols
        .store
        .has(document, Producer::Outline, revision));
}

#[test]
fn the_warm_check_decides_once_per_state() {
    let mut e = editor("notes.txt", "alpha\n");
    warm(&mut e);
    let settled = e.analysis.symbols.settled;
    assert!(settled.is_some());
    warm(&mut e);
    assert_eq!(e.analysis.symbols.settled, settled);
}

#[test]
fn a_failed_background_build_of_a_huge_buffer_says_nothing_and_is_not_asked_again() {
    // An oversized reply costs one failed request, never the server (0101
    // §4.2), so a buffer of any length is fetched ahead of the key; the
    // binary journey `tests/symbols.rs` shows the ask on a live server.
    let mut e = editor("lib.rs", &"fn f() {}\n".repeat(6_000));
    serve(&mut e);
    e.world.message = "before".into();
    warm(&mut e);
    let decided = e.analysis.symbols.settled;
    assert_eq!(
        decided.map(|current| current.producer),
        Some(Some(Producer::Server(SERVER))),
        "the server is the source, whatever the length"
    );
    // the background request as `start_server` owns it, then its error
    let context = request(&mut e, 0, false);
    e.handle_lsp_event(LspEvent::Note {
        context,
        text: "document symbols failed: reply too large to decode: 2580006 tokens, \
               limit 1315860 (512 MiB) (jsonrpc error -32603)"
            .into(),
    });
    assert_eq!(
        e.world.message, "before",
        "a background failure says nothing"
    );
    assert!(!e.analysis.symbols.pending());
    let (document, revision) = (e.current(), e.buf().revision());
    assert!(!e
        .analysis
        .symbols
        .store
        .has(document, Producer::Server(SERVER), revision));
    warm(&mut e);
    assert_eq!(e.analysis.symbols.settled, decided);
    assert!(
        !e.analysis.symbols.pending(),
        "not asked again at this revision"
    );
}

#[test]
fn the_largest_kept_list_fits_the_decode_budget() {
    // rust-analyzer's shape: 43 structure tokens per symbol (0101 §4.1).
    // The budget and the store's bound cannot drift apart.
    let one = r#"{"name":"function_number_0","detail":"fn(&self, value: usize) -> usize","kind":12,"tags":[],"deprecated":false,"range":{"start":{"line":0,"character":0},"end":{"line":2,"character":1}},"selectionRange":{"start":{"line":0,"character":7},"end":{"line":0,"character":24}},"children":[]}"#;
    let list = format!("[{}]", vec![one; super::store::SYMBOL_LIMIT].join(","));
    let reply = format!(r#"{{"jsonrpc":"2.0","id":1,"result":{list}}}"#);
    assert!(
        strop_host::lsp::structure_tokens(reply.as_bytes()) <= strop_host::lsp::MAX_DECODE_TOKENS
    );
}

#[test]
fn pressing_again_while_waiting_asks_again() {
    let (release, gate) = mpsc::channel::<()>();
    let mut e = editor("lib.rs", SOURCE);
    let mut extractors = HashMap::new();
    e.analysis.symbols = SymbolState::with_extract(Box::new(move |work| {
        gate.recv().ok();
        super::outline::extract(&mut extractors, work)
    }));
    turn(&mut e, Key::Esc);
    let background = e.analysis.symbols.store.building().unwrap().id;
    open(&mut e);
    assert_eq!(
        e.analysis.symbols.store.building().unwrap().id,
        background,
        "the first press adopts the build already running"
    );
    open(&mut e);
    let asked = e.analysis.symbols.store.building().unwrap().id;
    assert_ne!(asked, background, "the second press is a new request");
    release.send(()).unwrap();
    release.send(()).unwrap();
    e.wait_analysis();
    assert_eq!(rows(&e).unwrap().len(), 2);
}

#[test]
fn the_outline_spans_a_python_class_and_its_method() {
    let mut e = editor(
        "shapes.py",
        "class Shape:\n    def area(self):\n        return 0\n\ndef free():\n    pass\n",
    );
    turn(&mut e, Key::Esc);
    e.wait_analysis();
    let (document, revision) = (e.current(), e.buf().revision());
    let list = e
        .analysis
        .symbols
        .store
        .lookup(document, Producer::Outline, revision)
        .expect("the outline was kept");
    let spans: Vec<(&str, usize, usize)> = list
        .rows
        .iter()
        .map(|symbol| {
            (
                symbol.name.as_str(),
                symbol.span.first.get(),
                symbol.span.last.get(),
            )
        })
        .collect();
    assert_eq!(
        spans,
        [("Shape", 0, 2), ("area", 1, 2), ("free", 4, 5)],
        "a declaration spans from its first line to its last"
    );
}

/// The outline thread starts as a launched job: its ticket ends at once, and
/// a second use finds the thread already up.
#[test]
fn the_outline_thread_starts_under_a_ticket_that_ends_with_the_start() {
    let mut e = Editor::new(strop_core::Buffer::from_text("a\n"));
    assert!(!e.async_pending());
    super::build::outline_worker(&mut e).expect("the thread starts");
    assert!(!e.async_pending(), "a running thread is not pending work");
    let ids = e.scheduler.table.len();
    super::build::outline_worker(&mut e).expect("the thread is reused");
    assert_eq!(e.scheduler.table.len(), ids, "no second start");
}
