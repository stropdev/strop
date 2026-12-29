//! Drive the real input, admission and mailbox paths with provider timing
//! controlled by the test. No native server or completion worker runs.
use super::{events, language, Editor, Key};
use crate::editor::completion::acceptance;
use crate::editor::completion::model::{
    CandidateKey, CompletionDelivery, CompletionPayload, DeliveryScope, LanguageSuggestions,
};
use crate::editor::completion::session::{Acceptance, Selection, Session};
use crate::editor::completion::words::{IndexCoverage, WordCandidate, WordSuggestions};
use serde_json::json;
use std::sync::Arc;
use strop_core::worker::Outcome;
use strop_lsp::completion::{CompletionEntry, CompletionList, CompletionTrigger};
use strop_lsp::{PositionEncoding, ReplyContext, RequestKind, ServerId};

fn trigger() -> (tempfile::TempDir, Editor, events::EventReceiver) {
    let (directory, mut editor, document, events) = language::editing();
    let server = ServerId::new(7);
    editor.lsp_state.bindings.insert(
        document,
        crate::editor::lsp::state::Binding {
            server,
            path: editor.buf().path.clone().unwrap(),
            root: editor.world.cwd.clone(),
            language: "rust".into(),
            target: strop_core::workspace::Filesystem::Local,
            revision: editor.buf().revision(),
        },
    );
    editor.world.tape = std::rc::Rc::new(strop_core::trace::replay::Tape::fixture(
        move |operation, args| {
            Ok(match operation {
                "completion.trigger" => json!(args[1] == "."),
                "lsp.change" => json!(true),
                "completion.prepare" => json!({"Ok": {
                    "stamp": {"request": args[0], "server": server, "document": document, "revision": args[2]},
                    "resolve_required": false,
                }}),
                "analysis.start"
                | "completion.source"
                | "completion.edits"
                | "completion.query"
                | "completion.launch"
                | "completion.documentation"
                | "completion.accept.prepare" => json!({"Ok": null}),
                _ => panic!("unexpected native observation: {operation}"),
            })
        },
    ));
    editor.feed(Key::Char('.'));
    assert_eq!(session(&editor).trigger, CompletionTrigger::Character('.'));
    (directory, editor, events)
}

fn session(editor: &Editor) -> &Session {
    editor.completion.session.as_ref().expect("live query")
}

fn publish(editor: &Editor, payload: CompletionPayload) {
    let mailbox = editor.completion.worker.mailbox().unwrap();
    assert!(mailbox.publish(CompletionDelivery {
        query: session(editor).query.clone(),
        scope: DeliveryScope::Query,
        payload,
    }));
}

fn server_rows(editor: &Editor, incomplete: bool) {
    let session = session(editor);
    let stamp = session.request.unwrap();
    let owner = editor
        .completion
        .source
        .as_ref()
        .unwrap()
        .language_context
        .clone()
        .unwrap();
    let items = [
        (9, json!({"label": "push(…)", "kind": 2, "detail": "fn push(&mut self, value: T)", "commitCharacters": ["("]})),
        (3, json!({"label": "push(…)", "kind": 2, "detail": "fn push(&mut self, other: U)"})),
        (7, json!({"label": "pop", "filterText": "pump"})),
    ]
    .into_iter()
    .map(|(ordinal, value)| CompletionEntry {
        ordinal,
        item: Arc::new(serde_json::from_value(value).unwrap()),
    })
    .collect();
    publish(
        editor,
        CompletionPayload::Language(Outcome::Success(LanguageSuggestions {
            origin: ReplyContext {
                stamp,
                encoding: PositionEncoding::Utf8,
                kind: RequestKind::Completion,
            },
            owner,
            items: CompletionList {
                items,
                server_incomplete: incomplete,
                client_truncated: false,
                omitted_oversized: 0,
            },
            resolve_required: false,
            prefix: Arc::from(editor.completion_menu().unwrap().prefix().to_string()),
            suffix: Arc::from(""),
        })),
    );
}

fn words(editor: &Editor, names: &[&str]) {
    publish(
        editor,
        CompletionPayload::Words {
            outcome: Outcome::Success(WordSuggestions {
                revision: editor.buf().revision(),
                items: names
                    .iter()
                    .map(|&name| WordCandidate {
                        text: Arc::from(name),
                        occurrences: 1,
                    })
                    .collect(),
                coverage: IndexCoverage::Complete,
                truncated: true,
            }),
            work: Default::default(),
        },
    );
}

#[test]
fn cold_trigger_growth_is_local_to_the_live_prefix() {
    let (_directory, mut editor, _events) = trigger();
    assert!(editor.completion_menu().unwrap().is_empty());
    server_rows(&editor, false); // Published, not delivered before the next key.
    editor.feed(Key::Char('p'));
    editor.handle_completion();
    let menu = editor.completion_menu().unwrap();
    assert_eq!(menu.prefix(), "p");
    assert!(menu.is_empty());
    assert_eq!(session(&editor).trigger, CompletionTrigger::Invoked);
    assert_eq!(
        session(&editor).request.unwrap().revision,
        editor.buf().revision()
    );
    editor.feed(Key::Backspace);
    assert!(editor.completion.session.is_none());
    editor.feed(Key::Char('.'));
    server_rows(&editor, false);
    editor.feed(Key::CtrlE);
    editor.handle_completion();
    assert!(editor.completion.session.is_none());
    editor.feed(Key::Char('é'));
    assert!(
        editor.completion.session.is_none(),
        "one character, not two bytes"
    );
    editor.feed(Key::Char('x'));
    assert!(session(&editor).request.is_some());
    assert!(
        editor.completion_menu().is_none(),
        "ordinary cold automatic query"
    );
}

#[test]
fn incomplete_trigger_requeries_through_pending_growth() {
    let (_directory, mut editor, _events) = trigger();
    server_rows(&editor, true);
    editor.handle_completion();
    assert!(editor.completion_menu().unwrap().incomplete());
    editor.feed(Key::CtrlN);
    assert_eq!(editor.completion_menu().unwrap().selected(), Some(0));
    for ch in ['p', 'u'] {
        let old = session(&editor).query.request;
        editor.feed(Key::Char(ch));
        let current = session(&editor);
        assert_ne!(current.query.request, old);
        assert_eq!(current.trigger, CompletionTrigger::Incomplete);
        assert_eq!(current.request.unwrap().revision, editor.buf().revision());
        assert!(current.selected().is_none());
        assert!(editor.completion_menu().unwrap().is_empty());
    }
    server_rows(&editor, false);
    editor.handle_completion();
    let menu = editor.completion_menu().unwrap();
    assert_eq!(menu.prefix(), "pu");
    assert_eq!(menu.len(), 3);
    assert!(!menu.incomplete());
}

#[test]
fn both_delivery_orders_keep_overloads_and_distinct_words() {
    for server_first in [true, false] {
        let (_directory, mut editor, _events) = trigger();
        for language in [server_first, !server_first] {
            if language {
                server_rows(&editor, false);
            } else {
                words(&editor, &["push", "push_str", "pop", "Push", "pump"]);
            }
            editor.handle_completion();
            if server_first && language {
                editor.feed(Key::CtrlN);
                editor.feed(Key::CtrlN);
            }
        }
        let menu = editor.completion_menu().unwrap();
        assert_eq!(menu.len(), 6);
        assert!(menu.limited());
        assert!(menu.row(menu.len()).is_none());
        assert_eq!(
            (0..menu.len())
                .map(|i| menu.row(i).unwrap().label)
                .collect::<Vec<_>>(),
            ["push(…)", "push(…)", "pop", "push_str", "Push", "pump"]
        );
        if !server_first {
            editor.feed(Key::CtrlN);
            editor.feed(Key::CtrlN);
        }
        let (index, row) = session(&editor).selected().unwrap();
        assert_eq!(index, 1);
        assert!(matches!(
            row.key(),
            CandidateKey::Language { ordinal: 3, .. }
        ));
        for expected in [2, 3, 4, 5, 0] {
            editor.feed(Key::CtrlN);
            assert_eq!(editor.completion_menu().unwrap().selected(), Some(expected));
        }
        editor.feed(Key::CtrlP);
        assert_eq!(editor.completion_menu().unwrap().selected(), Some(5));
    }
}

#[test]
fn late_language_preserves_or_clears_the_exact_word_choice() {
    for displaced in [false, true] {
        let (_directory, mut editor, _events) = trigger();
        words(&editor, &["push", "push_str"]);
        editor.handle_completion();
        editor.feed(if displaced { Key::Tab } else { Key::CtrlP });
        let current = session(&editor);
        let key = current.selected().unwrap().1.key();
        if displaced {
            // A Tab plan and a server result arrive in the very same drain.
            // The obsolete plan must never reach completion.accept.take.
            publish_tab(&editor);
        }
        server_rows(&editor, false);
        editor.handle_completion();
        assert_eq!(editor.buf().text().to_string(), "// import slot\nres.\n");
        let selected = session(&editor).selected();
        if displaced {
            assert!(selected.is_none());
            let current = session(&editor);
            assert!(matches!(current.acceptance, Acceptance::Idle));
            // The first server row owns a new documentation ticket, not
            // the old word's queued edit. Enter must remain a newline.
            assert!(current.documentation_pending());
            assert!(!editor.completion_commit_character('('));
            editor.feed(Key::Enter);
            assert_eq!(editor.buf().text().to_string(), "// import slot\nres.\n\n");
        } else {
            let (index, row) = selected.unwrap();
            assert_eq!(index, 3);
            assert!(row.matches(&key));
        }
    }
}

fn documentation(editor: &Editor, text: &str) -> CompletionDelivery {
    let current = session(editor);
    let (key, selection) = current.selection.owner().unwrap();
    CompletionDelivery {
        query: current.query.clone(),
        scope: DeliveryScope::Preparation {
            selection,
            work: current.preparation.unwrap(),
        },
        payload: CompletionPayload::Documentation {
            candidate: key.clone(),
            outcome: Outcome::Success(crate::editor::completion::model::PreparedDocumentation {
                text: text.into(),
                spans: vec![],
                truncated: false,
            }),
        },
    }
}

#[test]
fn language_focus_owns_details_but_only_a_choice_can_commit() {
    let (_directory, mut editor, _events) = trigger();
    server_rows(&editor, false);
    editor.handle_completion();
    let first = documentation(&editor, "first overload");
    assert!(editor.completion_owns_delivery(&first));
    assert_eq!(editor.completion_menu().unwrap().selected(), None);
    assert!(!editor.completion_commit_character('('));
    let menu = crate::editor::paint_view::completion_view(&editor).unwrap();
    assert_eq!(menu.rows[0].label, "push");
    assert_eq!(menu.rows[0].detail, "(value: T)");
    editor.feed(Key::Tab);
    assert!(editor.completion_commit_character('('));
    assert!(editor.completion_owns_delivery(&first));
    editor.feed(Key::Tab);
    assert_eq!(editor.completion_menu().unwrap().selected(), Some(1));
    let second = documentation(&editor, "second overload");
    let mailbox = editor.completion.worker.mailbox().unwrap().clone();
    assert!(!editor.completion_owns_delivery(&first));
    assert!(!mailbox.publish(first));
    assert!(mailbox.publish(second));
    editor.handle_completion();
    let menu = editor.completion_menu().unwrap();
    assert_eq!(menu.documentation().unwrap().text, "second overload");
    let late = documentation(&editor, "too late");
    editor.feed(Key::CtrlE);
    assert!(!editor.completion_owns_delivery(&late));
    assert!(!mailbox.publish(late));
    assert!(editor.completion_menu().is_none());
    assert_eq!(editor.buf().text().to_string(), "// import slot\nres.\n");
}

#[test]
fn enter_after_language_suggestion_still_types_a_newline() {
    let (_directory, mut editor, _events) = trigger();
    server_rows(&editor, false);
    editor.handle_completion();
    editor.feed(Key::Enter);
    assert!(editor.completion_menu().is_none());
    assert_eq!(editor.buf().text().to_string(), "// import slot\nres.\n\n");
}

fn publish_tab(editor: &Editor) {
    let current = session(editor);
    let Selection::Chosen { generation, key } = &current.selection else {
        panic!("Tab chose a word")
    };
    let mailbox = editor.completion.worker.mailbox().unwrap();
    assert!(mailbox.publish(CompletionDelivery {
        query: current.query.clone(),
        scope: DeliveryScope::Preparation {
            selection: *generation,
            work: current.preparation.unwrap(),
        },
        payload: CompletionPayload::Acceptance {
            candidate: key.clone(),
            prepared: Ok(()),
        },
    }));
}

#[test]
fn a_late_duplicate_cannot_disown_an_applied_word_preview() {
    let (_directory, mut editor, _events) = trigger();
    words(&editor, &["push"]);
    editor.handle_completion();
    editor.feed(Key::Tab);
    let current = session(&editor);
    let plan = acceptance::word(&current.query.context, "push", 0).unwrap();
    editor.world.tape = std::rc::Rc::new(strop_core::trace::replay::Tape::fixture(
        move |operation, _| {
            Ok(match operation {
                "completion.accept.take" => json!(Some(&plan)),
                "completion.edits" | "analysis.start" => json!({"Ok": null}),
                "lsp.change" => json!(true),
                _ => panic!("unexpected native observation: {operation}"),
            })
        },
    ));
    publish_tab(&editor);
    editor.handle_completion();
    editor.lsp_sync_changed(); // The session loop syncs after every event.
    server_rows(&editor, false);
    editor.handle_completion();
    assert_eq!(
        editor.buf().text().to_string(),
        "// import slot\nres.push\n"
    );
    let (_, row) = session(&editor).selected().unwrap();
    assert!(matches!(row.key(), CandidateKey::Word(word) if word.as_ref() == "push"));
    editor.feed(Key::CtrlE);
    assert!(editor.completion.session.is_none());
    assert_eq!(editor.buf().text().to_string(), "// import slot\nres.\n");
}

#[test]
fn a_safe_refilter_restores_the_chosen_ordinal_only_on_current_delivery() {
    let (_directory, mut editor, _events) = trigger();
    server_rows(&editor, false);
    editor.handle_completion();
    editor.feed(Key::CtrlN);
    editor.feed(Key::CtrlN);
    let key = session(&editor).selected().unwrap().1.key();
    let mut filtered = session(&editor).language().unwrap().clone();
    editor.feed(Key::Char('p'));
    editor.lsp_sync_changed();
    let current = session(&editor);
    assert!(current.request.is_none());
    assert!(current.selected().is_none());
    assert!(editor.completion_menu().unwrap().is_empty());
    filtered.prefix = Arc::from("p");
    publish(
        &editor,
        CompletionPayload::Language(Outcome::Success(filtered)),
    );
    editor.handle_completion();
    let (index, row) = session(&editor).selected().unwrap();
    assert_eq!(index, 1);
    assert!(row.matches(&key));
}

#[test]
fn mirrored_trigger_growth_asks_for_a_fresh_list() {
    let (_directory, mut editor, _events) = trigger();
    editor.feed(Key::CtrlE);
    editor.sels_mut().set_extras([2]);
    editor.feed(Key::Char('.'));
    server_rows(&editor, false);
    editor.handle_completion();
    editor.feed(Key::Char('p'));
    let current = session(&editor);
    assert_eq!(current.query.context.targets.len(), 2);
    assert_eq!(current.request.unwrap().revision, editor.buf().revision());
    assert_eq!(editor.completion_menu().unwrap().prefix(), "p");
}
