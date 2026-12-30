use super::*;
use crate::editor::io::OpenDestination;

#[test]
fn external_header_keeps_the_originating_server() {
    // 0049 §4: gd out of the working tree retains the replying server;
    // the second gd resolves through the carried binding.
    let mut e = cpp_editor();
    let context = arm_cpp(&mut e, 0, 7, "/proj");
    let target = insert_target(&mut e, "/usr/include/vector.hpp", "// vector\n");
    e.finish_lsp_jump(target, at_origin(), context, OpenDestination::Current);
    let carried = e
        .lsp_state
        .jump_contexts
        .get(&target)
        .expect("the jump carried the originating server's context");
    assert_eq!(carried.server, ServerId::new(7));
    assert_eq!(carried.root, PathBuf::from("/proj"));
    assert_eq!(carried.language, "cpp");
    assert!(
        !e.lsp_state.bindings.contains_key(&target),
        "a carried context is a routing hint, not open state — didOpen follows"
    );
    let resolved = e.lsp_server_for(
        target,
        Path::new("/usr/include/vector.hpp"),
        "cpp",
        &strop_core::workspace::Filesystem::Local,
    );
    assert_eq!(resolved, Some((ServerId::new(7), PathBuf::from("/proj"))));
    assert!(
        e.world.docs.get(target).unwrap().buf().readonly,
        "outside-root content stays read-only"
    );
}

#[test]
fn extensionless_header_inherits_the_navigation_language() {
    let mut e = cpp_editor();
    let context = arm_cpp(&mut e, 0, 7, "/proj");
    let target = insert_target(&mut e, "/usr/include/vector", "// no extension\n");
    e.finish_lsp_jump(target, at_origin(), context, OpenDestination::Current);
    assert_eq!(
        e.lsp_state
            .jump_contexts
            .get(&target)
            .map(|c| c.language.as_str()),
        Some("cpp"),
        "extensionless inherits the jump's language (0049 §4.4)"
    );
    assert_eq!(
        e.lsp_doc_language(target, Path::new("/usr/include/vector"))
            .as_deref(),
        Some("cpp")
    );
}

#[test]
fn ambiguous_c_header_inherits_cpp_context() {
    let mut e = cpp_editor();
    let context = arm_cpp(&mut e, 0, 7, "/proj");
    let target = insert_target(&mut e, "/usr/include/legacy.h", "// c header\n");
    e.finish_lsp_jump(target, at_origin(), context, OpenDestination::Current);
    assert_eq!(
        e.lsp_state
            .jump_contexts
            .get(&target)
            .map(|c| c.language.as_str()),
        Some("cpp"),
        "an ambiguous .h keeps the cpp navigation context (0049 §4.4)"
    );
}

#[test]
fn a_second_project_never_switches_an_existing_binding() {
    // 0049 §4.5: the shared header reached from project B keeps the
    // context project A established — no silent switch.
    let mut e = cpp_editor();
    let first = insert_target(&mut e, "/usr/include/vector.hpp", "// shared\n");
    e.lsp_state.bindings.insert(
        first,
        state::Binding {
            server: ServerId::new(9),
            revision: e.world.docs.get(first).unwrap().buf().revision(),
            path: PathBuf::from("/usr/include/vector.hpp"),
            root: PathBuf::from("/proj-a"),
            language: "cpp".into(),
            target: strop_core::workspace::Filesystem::Local,
        },
    );
    e.switch_to(e.current()); // no-op clarity: current is the target
    let origin = e.current();
    // jump from the /proj (server 7) document into the shared header
    e.switch_to(origin);
    let context = arm_cpp(&mut e, 0, 7, "/proj");
    e.finish_lsp_jump(first, at_origin(), context, OpenDestination::Current);
    assert_eq!(
        e.lsp_state.bindings.get(&first).map(|b| b.server),
        Some(ServerId::new(9)),
        "the first project's context stands"
    );
    assert!(
        !e.lsp_state.jump_contexts.contains_key(&first),
        "and no second context queues behind it"
    );
}

#[test]
fn manual_external_open_names_the_context_route() {
    // 0049 §4.6 as amended by 0092 §2.3: with two project servers for
    // the language there is no single context — the message says so
    // and names the way in, no install red herring, no arbitrary pick.
    let mut e = Editor::new_in(Buffer::from_text("int main() {}\n"), PathBuf::from("/proj"));
    e.fixture_path(Some(PathBuf::from("/usr/include/lonely.hpp")));
    for (server, root) in [(7, "/proj/a"), (8, "/proj/b")] {
        e.lsp_state.attach.attached.push(super::attach::Attachment {
            language: "cpp".into(),
            root: PathBuf::from(root),
            server: ServerId::new(server),
            target: strop_core::workspace::Filesystem::Local,
        });
    }
    e.lsp_request(RequestKind::Goto);
    assert!(
        e.world.message.contains("no language context"),
        "truthful context route, got: {}",
        e.world.message
    );
    // And with no server at all, the install advice is the honest one.
    let mut e = Editor::new_in(Buffer::from_text("int main() {}\n"), PathBuf::from("/proj"));
    e.fixture_path(Some(PathBuf::from("/usr/include/lonely.hpp")));
    e.lsp_request(RequestKind::Goto);
    assert!(
        e.world.message.contains("no language server"),
        "install advice only when nothing serves the language: {}",
        e.world.message
    );
}

/// 0063 §3 fixtures: one `documentSymbol` reply becomes the retained
/// candidate tree the picker narrows locally — the wire carries no
/// query, so every Boolean/`kind:` change re-filters these.
fn doc_symbol(
    name: &str,
    container: &str,
    kind: &str,
    line: usize,
) -> strop_lsp::protocol::ProtoSymbol {
    strop_lsp::protocol::ProtoSymbol {
        name: name.into(),
        container: container.into(),
        kind: crate::editor::symbols::lsp_kind(kind),
        location: strop_lsp::ServerLocation {
            doc: strop_core::workspace::ResourceLocation::local(PathBuf::from(
                "/workspace/origin.txt",
            )),
            position: ServerPosition {
                line: LineIndex::new(line),
                column: ServerColumn::new(3),
            },
        },
        span: strop_lsp::LineSpan::line(LineIndex::new(line)),
    }
}

fn symbols_picker(e: &mut Editor, symbols: Vec<strop_lsp::protocol::ProtoSymbol>) {
    let context = arm(e, 0, RequestKind::DocumentSymbols, PositionEncoding::Utf8);
    e.lsp_state.servers.push(LspServer {
        id: context.stamp.server,
        name: "fixture".into(),
        language: "rust".into(),
        root: PathBuf::from("/workspace"),
        target: strop_core::workspace::Filesystem::Local,
        client: None,
        ready: true,
    });
    // a symbols request is a build owned by the symbols component (0099)
    e.lsp_state.navigation = None;
    let workspace = crate::editor::symbols::current_of(e, context.stamp.document)
        .unwrap()
        .workspace;
    e.analysis
        .symbols
        .store
        .begin(crate::editor::symbols::store::Build {
            id: crate::editor::symbols::store::BuildId::Server(context.stamp),
            document: context.stamp.document,
            revision: context.stamp.revision,
            producer: crate::editor::symbols::store::Producer::Server(context.stamp.server),
            workspace,
            open: true,
        });
    e.handle_lsp_event(LspEvent::Symbols { context, symbols });
    e.wait_analysis();
    e.wait_picker();
}

#[test]
fn split_document_symbol_lands_only_in_the_new_view() {
    let mut e = editor("// source\nfn alpha() {}\n");
    symbols_picker(&mut e, vec![doc_symbol("alpha", "", "Function", 1)]);
    e.feed(Key::Alt('v'));
    assert_eq!(e.panes().len(), 2, "{}", e.message());
    assert_eq!(e.head(), e.buf().line_start(1) + 3);
    assert_eq!(e.panes()[0].sels.primary().head, 0);
    e.feed(Key::CtrlO);
    assert_eq!(e.head(), 0);
}

fn mixed_symbols() -> Vec<strop_lsp::protocol::ProtoSymbol> {
    vec![
        doc_symbol("Foo", "", "Struct", 0),
        doc_symbol("bar", "Foo", "Method", 1),
        doc_symbol("parse_config", "", "Function", 2),
        doc_symbol("wrap", "", "Function", 3),
        doc_symbol("LIMIT", "", "Constant", 4),
    ]
}

/// The rows the list shows, in order: the ranking pass applies the
/// query's filters to the kept rows (0109 §3.2d).
fn picker_texts(e: &Editor) -> Vec<String> {
    let picker = &e.picker.active.as_ref().unwrap().picker;
    picker
        .rows
        .iter()
        .map(|row| picker.items[row.item].text.clone())
        .collect()
}

#[test]
fn document_symbols_kind_narrows_the_retained_tree() {
    // 0063 §3, 0109: `kind:` filters the kept `documentSymbol` rows in
    // the ranking pass, from each row's own kind — `function` subsumes
    // methods; the kept list itself is never rebuilt.
    let mut e = editor(
        "struct Foo;\nimpl Foo { fn bar() {} }\nfn parse_config() {}\nfn wrap() {}\nconst LIMIT: u32 = 1;\n",
    );
    symbols_picker(&mut e, mixed_symbols());
    e.paste_bracketed("kind:function");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_none(), "{:?}", picker.error);
    let texts = picker_texts(&e);
    assert_eq!(
        texts,
        vec!["bar  Foo · :2", "parse_config  · :3", "wrap  · :4"],
        "struct and constant drop; the method is a function: {texts:?}"
    );
    assert_eq!(picker.items.len(), 5, "the kept list is untouched");
}

#[test]
fn document_symbols_boolean_content_and_kind_narrow() {
    // 0109: `kind:` keeps the methods and the word beside it stays a
    // fuzzy needle over the row, its container included.
    let mut e = editor(
        "struct Foo;\nimpl Foo { fn bar() {} }\nstruct Other;\nimpl Other { fn baz() {} }\n",
    );
    symbols_picker(
        &mut e,
        vec![
            doc_symbol("Foo", "", "Struct", 0),
            doc_symbol("bar", "Foo", "Method", 1),
            doc_symbol("Other", "", "Struct", 2),
            doc_symbol("baz", "Other", "Method", 3),
        ],
    );
    e.paste_bracketed("kind:method Foo");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_none(), "{:?}", picker.error);
    let texts = picker_texts(&e);
    assert_eq!(
        texts,
        vec!["bar  Foo · :2"],
        "only the method in Foo: {texts:?}"
    );
}

#[test]
fn document_symbols_flat_qualifiers_narrow_like_file_find() {
    // 0063 §3 consistency: a lone flat filter — no operators, no
    // content — narrows the kept rows exactly as file find narrows.
    let mut e = editor("struct Foo;\n");
    e.fixture_path(Some("/workspace/origin.rs".into()));
    let at = |path: &str, name: &str, kind: &str, line: usize| strop_lsp::protocol::ProtoSymbol {
        name: name.into(),
        container: String::new(),
        kind: crate::editor::symbols::lsp_kind(kind),
        location: strop_lsp::ServerLocation {
            doc: strop_core::workspace::ResourceLocation::local(PathBuf::from(path)),
            position: ServerPosition {
                line: LineIndex::new(line),
                column: ServerColumn::new(0),
            },
        },
        span: strop_lsp::LineSpan::line(LineIndex::new(line)),
    };
    symbols_picker(
        &mut e,
        vec![
            at("/workspace/origin.rs", "rust_struct", "Struct", 0),
            at("/workspace/origin.py", "py_class", "Class", 0),
        ],
    );
    assert_eq!(
        e.picker.active.as_ref().unwrap().picker.items.len(),
        1,
        "an unrelated URI in a flat documentSymbol response is not this document"
    );
    e.paste_bracketed("language:rust");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_none(), "{:?}", picker.error);
    let texts = picker_texts(&e);
    assert_eq!(
        texts,
        vec!["rust_struct  · :1"],
        "the python symbol is filtered out: {texts:?}"
    );
}

#[test]
fn document_symbols_operator_free_keeps_static_list_fuzzy_narrowing() {
    // Plain words never rebuild the kept list: the fuzzy ranking
    // narrows it.
    let mut e = editor(
        "struct Foo;\nimpl Foo { fn bar() {} }\nfn parse_config() {}\nfn wrap() {}\nconst LIMIT: u32 = 1;\n",
    );
    symbols_picker(&mut e, mixed_symbols());
    e.paste_bracketed("wrap");
    e.wait_picker();
    let picker = &e.picker.active.as_ref().unwrap().picker;
    assert!(picker.error.is_none(), "{:?}", picker.error);
    assert_eq!(picker.items.len(), 5, "the static list is untouched");
    let visible: Vec<&str> = picker
        .rows
        .iter()
        .map(|row| picker.items.get(row.item).unwrap().text.as_str())
        .collect();
    assert_eq!(visible, vec!["wrap  · :4"], "{visible:?}");
}

#[test]
fn document_symbols_unknown_kind_is_an_error_and_the_list_stays() {
    // 0109 decision 3: an unknown value is a located error with a
    // correction, never a filter that silently keeps everything; the
    // list stays as it was until the query is fixed.
    let mut e = editor(
        "struct Foo;\nimpl Foo { fn bar() {} }\nfn parse_config() {}\nfn wrap() {}\nconst LIMIT: u32 = 1;\n",
    );
    symbols_picker(&mut e, mixed_symbols());
    e.paste_bracketed("kind:struct");
    e.wait_picker();
    assert_eq!(picker_texts(&e), vec!["Foo  · :1"]);
    for _ in 0.."struct".len() {
        e.feed(Key::Backspace);
    }
    e.paste_bracketed("bogus");
    e.wait_picker();
    {
        let glue = e.picker.active.as_ref().unwrap();
        let error = glue.picker.error.as_deref().unwrap_or_default();
        assert!(error.starts_with("unknown kind: bogus"), "{error}");
        assert!(glue.field_query.diagnosed());
        assert_eq!(picker_texts(&e), vec!["Foo  · :1"], "the list stays");
    }
    // a misspelt value is corrected to a word the table takes
    for _ in 0.."bogus".len() {
        e.feed(Key::Backspace);
    }
    e.paste_bracketed("fnc");
    e.wait_picker();
    let error = e
        .picker
        .active
        .as_ref()
        .unwrap()
        .picker
        .error
        .clone()
        .unwrap();
    assert!(error.contains("did you mean kind:fn?"), "{error}");
    // and fixing it filters
    e.feed(Key::Backspace);
    e.wait_picker();
    assert!(e.picker.active.as_ref().unwrap().picker.error.is_none());
    assert_eq!(
        picker_texts(&e),
        vec!["bar  Foo · :2", "parse_config  · :3", "wrap  · :4"]
    );
}

#[test]
fn document_symbols_path_atoms_decide_from_the_document_path() {
    // 0063 §3: path-family atoms decide against the document's
    // workspace-relative path — the one file this surface lists.
    let mut e = editor("struct Foo;\nfn wrap() {}\n");
    symbols_picker(
        &mut e,
        vec![
            doc_symbol("Foo", "", "Struct", 0),
            doc_symbol("wrap", "", "Function", 1),
        ],
    );
    e.paste_bracketed("kind:struct path:origin");
    e.wait_picker();
    assert_eq!(
        picker_texts(&e),
        vec!["Foo  · :1"],
        "origin.txt contains `origin`"
    );
    for _ in 0.."kind:struct path:origin".len() {
        e.feed(Key::Backspace);
    }
    e.paste_bracketed("kind:struct path:nope");
    e.wait_picker();
    assert!(
        picker_texts(&e).is_empty(),
        "path:nope decides No for origin.txt: {:?}",
        picker_texts(&e)
    );
}

#[test]
fn goto_completion_uses_target_encoding_and_records_original_jump() {
    let mut e = editor("origin text\n");
    e.feed_text("$");
    let origin = (e.current(), e.head());
    let context = arm(&mut e, 0, RequestKind::Goto, PositionEncoding::Utf8);
    let mut target = Buffer::from_text("a😀z\n");
    target.path = Some(PathBuf::from("/workspace/target.txt"));
    let target = e.world.docs.try_insert(Document::new(target)).unwrap();
    e.finish_lsp_jump(
        target,
        ServerPosition {
            line: LineIndex::new(0),
            column: ServerColumn::new(5),
        },
        context,
        OpenDestination::Current,
    );
    assert_eq!(e.current(), target);
    assert_eq!(e.head(), 5);
    e.jump_back();
    assert_eq!((e.current(), e.head()), origin);
}

#[test]
fn navigation_changed_during_load_does_not_switch_or_consume_new_request() {
    let mut e = editor("origin text\n");
    let old = arm(&mut e, 0, RequestKind::Goto, PositionEncoding::Utf8);
    let current = arm(&mut e, 1, RequestKind::Goto, PositionEncoding::Utf8);
    let target = e
        .world
        .docs
        .try_insert(Document::new(Buffer::from_text("target\n")))
        .unwrap();
    let before = (e.current(), e.head());
    for destination in [OpenDestination::Current, OpenDestination::Right] {
        e.finish_lsp_jump(
            target,
            ServerPosition {
                line: LineIndex::new(0),
                column: ServerColumn::new(2),
            },
            old,
            destination,
        );
        assert_eq!(e.panes().len(), 1);
        assert_eq!((e.current(), e.head()), before);
        assert!(e.lsp_reply_fresh(&current));
    }
}

#[test]
fn external_navigation_crash_restarts_and_rebinds_the_library_document() {
    use std::time::{Duration, Instant};

    const SERVER: &str = r#"
import json
import pathlib
import sys

external = pathlib.Path(sys.argv[2]).as_uri()

def record(line):
    with open(sys.argv[1], "a", encoding="utf-8") as stream:
        stream.write(line + "\n")

def receive():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        name, value = line.decode("ascii").split(":", 1)
        headers[name.lower()] = value.strip()
    return json.loads(sys.stdin.buffer.read(int(headers["content-length"])))

def send(message):
    body = json.dumps(message).encode("utf-8")
    sys.stdout.buffer.write(
        f"Content-Length: {len(body)}\r\n\r\n".encode("ascii") + body
    )
    sys.stdout.buffer.flush()

record("start")
while True:
    message = receive()
    if message is None:
        sys.exit(1)
    method = message.get("method")
    ident = message.get("id")
    if method == "initialize":
        send({"jsonrpc": "2.0", "id": ident, "result": {
            "capabilities": {
                "definitionProvider": True,
                "positionEncoding": "utf-8",
            }
        }})
    elif method == "shutdown":
        send({"jsonrpc": "2.0", "id": ident, "result": None})
    elif method == "exit":
        sys.exit(0)
    elif method == "textDocument/didOpen":
        if message["params"]["textDocument"]["uri"] == external:
            record("external-open")
    elif method == "textDocument/definition":
        source = message["params"]["textDocument"]["uri"]
        result = None
        if source != external:
            result = {"uri": external, "range": {
                "start": {"line": 0, "character": 0},
                "end": {"line": 0, "character": 0},
            }}
        send({"jsonrpc": "2.0", "id": ident, "result": result})
        if source == external:
            record("external-request")
            sys.exit(0)
"#;

    fn pump_until(editor: &mut Editor, what: &str, done: impl Fn(&Editor) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            editor.drain_lsp();
            if done(editor) {
                return;
            }
            if editor.io_pending() {
                editor.wait_io().unwrap();
                continue;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("project");
    let external = directory.path().join("external.rs");
    let script = directory.path().join("server.py");
    let log = directory.path().join("server.log");
    let state = directory.path().join("state");
    std::fs::create_dir_all(root.join(".strop")).unwrap();
    std::fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(&external, "pub fn external() {}\n").unwrap();
    std::fs::write(&script, SERVER).unwrap();
    let quoted = |path: &Path| serde_json::to_string(&path.to_string_lossy()).unwrap();
    std::fs::write(
        root.join(".strop/languages.toml"),
        format!(
            "[language-server.rust-analyzer]\ncommand = \"python3\"\nargs = [{}, {}, {}]\n",
            quoted(&script),
            quoted(&log),
            quoted(&external)
        ),
    )
    .unwrap();
    let local = crate::editor::namespace::LocalFs::default();
    crate::session::trust(local.as_port(), Some(&state), &root).unwrap();

    let mut buffer = Buffer::from_text("fn main() {}\n");
    buffer.path = Some(root.join("main.rs"));
    let mut e = Editor::new_in(buffer, root.clone());
    // The fake server is a script found on PATH.
    e.set_host_env(crate::effect::HostEnv {
        path: std::env::var_os("PATH"),
        ..Default::default()
    });
    e.set_state_dir(Some(state));
    let origin = e.current();
    e.lsp_start_services();
    pump_until(&mut e, "the first fake server to become ready", |e| {
        e.lsp_state.servers.iter().any(|server| server.ready)
    });

    e.feed_text("gd");
    pump_until(&mut e, "the out-of-root definition", |e| {
        e.buf().path.as_deref() == Some(external.as_path())
    });
    let external_document = e.current();
    assert!(
        e.lsp_state.bindings.contains_key(&external_document),
        "external didOpen creates the request-admission binding"
    );

    // A request from the external document uses that same server. The fake
    // exits only after receiving it, so the regression crosses a real wire.
    e.feed_text("gd");
    pump_until(&mut e, "the fake server exit", |e| {
        !e.lsp_state.failures.is_empty()
    });
    assert!(e.lsp_state.servers.is_empty());
    assert!(!e.lsp_state.bindings.contains_key(&origin));
    assert!(!e.lsp_state.bindings.contains_key(&external_document));
    let retained = e
        .lsp_state
        .failures
        .iter()
        .find(|failure| failure.root == root)
        .unwrap();
    assert_eq!(retained.name, "rust-analyzer");
    assert!(
        retained.reason.contains("exit status: 0"),
        "{}",
        retained.reason
    );

    // An unrelated failed workspace must neither handle this request nor be
    // cleared by this workspace's replacement becoming ready.
    let unrelated_root = directory.path().join("unrelated");
    let unrelated = ServerId::new(900);
    e.lsp_state.servers.push(LspServer {
        id: unrelated,
        name: "other-server".into(),
        language: "rust".into(),
        root: unrelated_root.clone(),
        target: strop_core::workspace::Filesystem::Local,
        client: None,
        ready: true,
    });
    e.handle_lsp_event(LspEvent::Failed {
        server: unrelated,
        name: "other-server".into(),
        hint: "unrelated failure".into(),
    });

    // 0092 §2.4: the crash is visible AND the server restarts — once,
    // without the user switching buffers or repeating a request. The
    // unrelated, never-served workspace above restarts nothing.
    assert_eq!(e.current(), external_document);
    assert_eq!(e.lsp_state.attach.pending.len(), 1);
    assert_eq!(
        e.lsp_state
            .restarts
            .iter()
            .map(|restart| (restart.root.clone(), restart.attempts))
            .collect::<Vec<_>>(),
        vec![(root.clone(), 1)]
    );
    pump_until(&mut e, "the replacement attachment", |e| {
        e.lsp_state.servers.len() == 1
    });
    assert!(
        e.lsp_state
            .failures
            .iter()
            .any(|failure| failure.root == root),
        "spawning alone does not erase the retained failure"
    );
    pump_until(&mut e, "the replacement server to become ready", |e| {
        e.lsp_state.servers.iter().any(|server| server.ready)
    });
    let replacement = e.lsp_state.servers[0].id;
    assert_eq!(e.lsp_state.failures.len(), 1);
    assert_eq!(e.lsp_state.failures[0].root, unrelated_root);
    assert_eq!(e.lsp_state.failures[0].reason, "unrelated failure");
    // Both documents the dead server served are open on the replacement:
    // the project file and the library file outside the root.
    for document in [origin, external_document] {
        assert_eq!(
            e.lsp_state
                .bindings
                .get(&document)
                .map(|binding| (binding.server, binding.root.clone())),
            Some((replacement, root.clone()))
        );
    }
    assert!(
        e.lsp_state.attach.pending.is_empty(),
        "one restart, no background loop"
    );
    // Navigating back and forth keeps the client on both sides.
    e.feed(Key::CtrlO);
    assert_eq!(e.current(), origin);
    e.feed(Key::Tab);
    assert_eq!(e.current(), external_document);
    assert!(e.lsp_state.attach.pending.is_empty());
    assert_eq!(e.lsp_state.servers.len(), 1);

    // The server logs `external-open` when it handles the didOpen, which
    // may land after the editor's side is already settled: wait for the
    // server, not the editor.
    let count = |line: &str| {
        std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter(|logged| *logged == line)
            .count()
    };
    pump_until(&mut e, "the replacement to log the library open", |_| {
        count("external-open") >= 2
    });
    let log = std::fs::read_to_string(log).unwrap();
    assert_eq!(log.lines().filter(|line| *line == "start").count(), 2);
    assert_eq!(
        log.lines().filter(|line| *line == "external-open").count(),
        2,
        "the library file is reopened on the replacement"
    );
    assert_eq!(
        log.lines()
            .filter(|line| *line == "external-request")
            .count(),
        1
    );
}

#[test]
fn goto_definition_flashes_the_target_line_then_clears() {
    let mut e = editor("fn caller() { target(); }\n");
    let target = insert_target(&mut e, "/workspace/lib.rs", "// header\nfn target() {}\n");
    let context = arm(&mut e, 1, RequestKind::Goto, PositionEncoding::Utf8);
    assert_eq!(e.flash_range(), None);

    let landed = e.finish_lsp_jump(
        target,
        ServerPosition {
            line: LineIndex::new(1),
            column: ServerColumn::new(3),
        },
        context,
        OpenDestination::Current,
    );
    assert!(landed);
    let expected = strop_core::Range::charwise(e.buf().line_start(1), e.buf().line_end(1));
    assert!(!expected.is_empty());
    assert_eq!(e.flash_range(), Some(expected));

    let mut tick = e.tape().now();
    tick.monotonic_ms += u64::try_from(crate::editor::FLASH_FOR.as_millis()).unwrap() + 1;
    e.tape().set_tick(tick).unwrap();
    assert_eq!(e.flash_range(), None);

    // A stale jump is rejected without setting a flash.
    assert!(!e.finish_lsp_jump(target, at_origin(), context, OpenDestination::Current));
    assert_eq!(e.flash_range(), None);

    // Header switching jumps to the file top without flashing a symbol line.
    let switch = arm(&mut e, 2, RequestKind::SwitchHeader, PositionEncoding::Utf8);
    let header = insert_target(&mut e, "/workspace/lib.h", "void target(void);\n");
    assert!(e.finish_lsp_jump(header, at_origin(), switch, OpenDestination::Current));
    assert_eq!(e.flash_range(), None);
}
