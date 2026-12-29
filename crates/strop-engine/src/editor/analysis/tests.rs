//! Analysis ownership: interim frames, failures, syntax identity, and
//! the worker seam under interleavings (0066, 0111).
use super::*;
use std::path::PathBuf;
use strop_core::Buffer;
use strop_syntax::Span;

/// #1181: after an edit on a `< 2 MiB` syntax buffer, `document_analysis`
/// computes exact spans synchronously from `Document`'s resident incremental
/// tree with zero worker round-trip or interim shifted lag.
#[test]
fn an_edit_serves_edit_mapped_spans_instead_of_blanking() {
    let mut e = Editor::new(Buffer::from_text("fn main() {}\nfn other() {}\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    let doc = e.current();
    let warm = e.analysis_fixture().unwrap().spans.clone();
    assert!(!warm.is_empty(), "the rust grammar analyzes this source");
    // one space inserted at byte zero: every warm span shifts by one
    e.feed_text("i <esc>");
    let expected: Vec<Span> = warm
        .iter()
        .map(|span| Span {
            start: span.start + 1,
            end: span.end + 1,
            ..*span
        })
        .collect();
    let served = e
        .document_analysis(doc, 0, e.buf().len_bytes(), 0, 100)
        .expect("synchronous viewport analysis resolves immediately");
    assert_eq!(
        served.spans, expected,
        "spans follow the edit synchronously"
    );
    assert!(
        !e.analysis_pending_probe(),
        "< 2 MiB syntax highlighting needs no async worker round-trip"
    );
}

/// #1181: scrolling a `< 2 MiB` syntax buffer immediately returns exact
/// viewport spans without waiting for an async worker.
#[test]
fn a_scrolled_viewport_serves_the_covered_overlap() {
    let mut e = Editor::new(Buffer::from_text(
        "fn one() {}\nfn two() {}\nfn three() {}\n",
    ));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    let doc = e.current();
    let warm = e.analysis_fixture_width(80).unwrap().spans.clone();
    let len = e.buf().len_bytes();
    let line1 = e.buf().line_end(0);
    let served = e
        .document_analysis(doc, line1, len, 0, 100)
        .expect("scrolled viewport highlights synchronously");
    let expected: Vec<Span> = warm
        .iter()
        .filter(|span| span.start.max(line1) < span.end.min(len))
        .map(|span| Span {
            start: span.start.max(line1),
            end: span.end.min(len),
            ..*span
        })
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(served.spans, expected);
}

/// 0066 §3C: a real analysis failure invalidates the window's
/// provisional coverage instead of leaving it looking settled.
#[test]
fn a_failed_window_loses_its_provisional_coverage() {
    let mut e = Editor::new(Buffer::from_text("fn main() {}\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    let doc = e.current();
    e.analysis_fixture().unwrap();
    e.feed_text("i <esc>");
    let key = e
        .analysis_key(doc, 0, e.buf().len_bytes(), 0, 100)
        .expect("syntax surface");
    let target = key.target.clone();
    let issued = e
        .scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        .unwrap();
    e.analysis.pending.insert(
        target.clone(),
        crate::effect::Slot {
            ticket: Ticket {
                request: issued.id,
                key: key.clone(),
            },
            cancel: Arc::new(AtomicBool::new(false)),
        },
    );
    e.handle_analysis(AnalysisEvent::Completed(Box::new(Completion {
        ticket: Ticket {
            request: issued.id,
            key,
        },
        outcome: Outcome::failed(strop_core::worker::FailureKind::Io, "boom".to_string()),
    })));
    assert!(
        e.document_analysis_cached(doc, 0, e.buf().len_bytes(), 0, 100)
            .is_none(),
        "failed coverage must not keep serving projected colors"
    );
}

/// Deliver a completion for the pending ticket of `target`, as if the
/// worker had produced it.
fn complete_pending(e: &mut Editor, target: &AnalysisTarget, outcome: Outcome<FrameAnalysis>) {
    let ticket = e
        .analysis
        .pending
        .get(target)
        .expect("a pending request")
        .ticket
        .clone();
    e.handle_analysis(AnalysisEvent::Completed(Box::new(Completion {
        ticket,
        outcome,
    })));
}

/// 0111 decision 1: a failed window is decided. Asking again for the
/// same key neither requests new work nor leaves the pane loading.
#[test]
fn a_failed_analysis_is_remembered_not_requested_every_frame() {
    // Plain buffer (language: None) routes viewport guides/layouts through AnalysisWorker.
    let mut e = Editor::new(Buffer::from_text("    one\n    two\n"));
    let doc = e.current();
    let len = e.buf().len_bytes();
    let _ = e.document_analysis(doc, 0, len, 0, 80);
    let target = AnalysisTarget::Document(doc);
    complete_pending(
        &mut e,
        &target,
        Outcome::failed(strop_core::worker::FailureKind::Io, "boom".to_string()),
    );
    e.wait_analysis(); // the real worker's answer for the same ticket is dropped
    let admitted = e.scheduler.admitted.analysis;
    for _ in 0..3 {
        let _ = e.document_analysis(doc, 0, len, 0, 80);
    }
    assert_eq!(
        e.scheduler.admitted.analysis, admitted,
        "no re-request per frame"
    );
    assert!(!e.analysis.pending.contains_key(&target));
    assert!(!e.window_analysis_pending_for(doc, 0, len, 0, 80));
    // a new key (an edit) asks again
    e.feed_text("i <esc>");
    let _ = e.document_analysis(doc, 0, e.buf().len_bytes(), 0, 80);
    assert_eq!(e.scheduler.admitted.analysis, admitted + 1);
}

/// 0111 decision 7: an extensionless file's shebang is read when the
/// text meets the disk. Typed, it takes effect at `:w`.
#[test]
fn a_typed_shebang_takes_effect_at_write() {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("script");
    std::fs::write(&path, "echo \"hi\"\nif true; then exit 1; fi\n").expect("fixture");
    let mut e = Editor::new(Buffer::from_text(""));
    let doc = e.open_fixture(&path).expect("open");
    assert_eq!(e.doc(doc).syntax_language(), None);
    e.feed_text("ggO#!/bin/bash<esc>");
    assert_eq!(
        e.doc(doc).syntax_language(),
        None,
        "typing alone re-detects nothing"
    );
    e.feed_text(":w<cr>");
    e.wait_io().expect("save");
    assert_eq!(
        e.doc(doc).syntax_language(),
        Some(strop_syntax::languages::LanguageId::Bash)
    );
    let spans = e.analysis_fixture().unwrap().spans.clone();
    assert!(!spans.is_empty(), "bash colours land after the write");
    // the shebang deleted and written: back to no language
    e.feed_text("ggdd:w<cr>");
    e.wait_io().expect("save");
    assert_eq!(e.doc(doc).syntax_language(), None);
}

/// 0111 decision 8: retained spans belong to the syntax identity that
/// produced them; another language's interim frame never borrows them.
#[test]
fn the_interim_frame_never_serves_another_languages_spans() {
    let mut e = Editor::new(Buffer::from_text("fn one() {}\nfn two() {}\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    let doc = e.current();
    assert!(!e.analysis_fixture_width(80).unwrap().spans.is_empty());
    let len = e.buf().len_bytes();
    let line1 = e.buf().line_end(0);
    assert!(e
        .document_analysis(doc, line1, len, 0, 100)
        .is_some_and(|frame| !frame.spans.is_empty()));
    e.fixture_path(Some(PathBuf::from("/workspace/a.py")));
    assert!(e
        .document_analysis_cached(doc, line1, len, 0, 100)
        .is_none_or(|frame| frame.spans.is_empty()));
}

mod interleaving;

/// #672: a result lands for a window the view has since left. The view asked for its own window
/// while that one was out and was told to wait; when the result lands the next preparation must
/// ask again, or the window stays without its analysis (the search count never showed) until
/// the next input.
#[test]
fn a_result_for_an_older_window_has_the_next_preparation_ask_for_the_current_one() {
    // Active search routes viewport analysis through AnalysisWorker.
    let mut e = Editor::new(Buffer::from_text("fn main() {}\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    e.feed_text("/main<cr>");
    let doc = e.current();
    let len = e.buf().len_bytes();
    let target = AnalysisTarget::Document(doc);
    let _ = e.document_analysis(doc, 0, len, 0, 80);
    // The view moved to another window of the same revision: no second request while one is out.
    let admitted = e.scheduler.admitted.analysis;
    let _ = e.document_analysis(doc, 0, len, 0, 100);
    assert_eq!(e.scheduler.admitted.analysis, admitted);
    // A preparation that believed it had admitted everything.
    e.view.frame_stamp = Some(1);
    complete_pending(&mut e, &target, Outcome::Success(FrameAnalysis::default()));
    assert_eq!(
        e.view.frame_stamp, None,
        "the next preparation admits the window the view is on"
    );
    let _ = e.document_analysis(doc, 0, len, 0, 100);
    assert_eq!(
        e.scheduler.admitted.analysis,
        admitted + 1,
        "and asks for it"
    );
}

/// What the analysis families asked the tape before their events rode the
/// scheduler's channel: same operation names, same ticket bytes (`request`
/// and `key`, nothing else).
#[test]
fn analysis_requests_record_the_bytes_they_recorded_before_the_channel_moved() {
    use strop_core::trace::replay::{Node, Tape};
    let mut e = Editor::new(Buffer::from_text("fn main() { (a) }\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    // Active search exercises the async `analysis.viewport` request alongside match and outline.
    e.feed_text("/main<cr>");
    e.world.tape = std::rc::Rc::new(Tape::fixture(|operation, _| match operation {
        "analysis.start" => Ok(serde_json::json!({"Ok": null})),
        _ => Ok(serde_json::Value::Null),
    }));
    let doc = e.current();
    let len = e.buf().len_bytes();
    let _ = e.document_analysis(doc, 0, len, 0, 80);
    let caret = e.buf().text().to_string().find('(').unwrap();
    let _ = e.pair_highlight(doc, caret, false);
    e.apply_recorded(crate::editor::trace::drive::Action::Event(
        crate::editor::events::Completion::Notify.into(),
    ))
    .unwrap();
    let operations: Vec<(String, serde_json::Value)> = e
        .world
        .tape
        .fixture_nodes()
        .into_iter()
        .filter_map(|node| match node {
            Node::Request {
                operation,
                arguments,
            } => Some((operation, arguments)),
            _ => None,
        })
        .collect();
    let names: Vec<&str> = operations.iter().map(|(name, _)| name.as_str()).collect();
    for wanted in ["analysis.viewport", "analysis.match", "symbols.outline"] {
        let (_, arguments) = operations
            .iter()
            .find(|(name, _)| name == wanted)
            .unwrap_or_else(|| panic!("{wanted} was not asked: {names:?}"));
        assert!(e.scheduler.table.pending(), "{wanted} holds a ticket");
        let ticket = arguments.as_object().expect("the ticket itself");
        let mut keys: Vec<&str> = ticket.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["key", "request"], "{wanted}: {arguments}");
    }
}

/// The journal reaches the worker before any job submitted after it: an edit
/// followed at once by a `Match` pairs the delimiters of the edited text.
#[test]
fn an_edit_then_an_immediate_match_analyses_the_edited_text() {
    let mut e = Editor::new(Buffer::from_text("fn main() {}\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    let doc = e.current();
    e.analysis_fixture().unwrap();
    // the new `(` is the caret's delimiter only in the edited text
    e.feed_text("ggi(x) <esc>");
    let caret = 0;
    assert_eq!(e.buf().text().to_string().as_bytes()[caret], b'(');
    assert_eq!(e.pair_highlight(doc, caret, false), [None, None]);
    let mut pair = [None, None];
    for _ in 0..20 {
        let Some(delivery) = e
            .scheduler
            .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
                matches!(delivery, crate::effect::Delivery::Engine(_))
            })
        else {
            break;
        };
        e.handle_delivery(delivery);
        pair = e.pair_highlight(doc, caret, false);
        if pair != [None, None] {
            break;
        }
    }
    assert_eq!(pair, [Some(0), Some(2)], "the edited text was matched");
}

/// Every display-worker ticket ends exactly once, whatever happened to its
/// request: answered, superseded by an edit, or never started because the
/// worker is gone. The table is empty once the deliveries are handled.
mod engine_tickets {
    use super::*;

    fn drain(e: &mut Editor) {
        for _ in 0..50 {
            if !e.scheduler.table.pending() {
                return;
            }
            let Some(delivery) = e
                .scheduler
                .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
                    matches!(delivery, crate::effect::Delivery::Engine(_))
                })
            else {
                break;
            };
            e.handle_delivery(delivery);
        }
        assert!(!e.scheduler.table.pending(), "a ticket stayed open");
        assert_eq!(
            e.scheduler.table.unknown_completions(),
            0,
            "a ticket ended twice"
        );
    }

    fn rust(text: &str) -> Editor {
        let mut e = Editor::new(Buffer::from_text(text));
        e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
        e
    }

    #[test]
    fn an_answered_viewport_ends_its_ticket() {
        // Plain buffer exercises the async `analysis.viewport` ticket lifecycle.
        let mut e = Editor::new(Buffer::from_text("    one\n    two\n"));
        let doc = e.current();
        let len = e.buf().len_bytes();
        let _ = e.document_analysis(doc, 0, len, 0, 80);
        assert!(e.scheduler.table.pending(), "the request holds a ticket");
        drain(&mut e);
    }

    #[test]
    fn a_viewport_superseded_by_an_edit_ends_both_tickets() {
        let mut e = rust("fn main() {}\n");
        let doc = e.current();
        let len = e.buf().len_bytes();
        let _ = e.document_analysis(doc, 0, len, 0, 80);
        e.feed_text("ggix<esc>");
        let len = e.buf().len_bytes();
        let _ = e.document_analysis(doc, 0, len, 0, 80);
        drain(&mut e);
    }

    #[test]
    fn a_match_superseded_by_the_next_caret_ends_both_tickets() {
        let mut e = rust("fn main() { (a) }\n");
        let doc = e.current();
        let open = e.buf().text().to_string().find('(').unwrap();
        let _ = e.pair_highlight(doc, open, false);
        let _ = e.pair_highlight(doc, open + 4, false);
        drain(&mut e);
    }

    #[test]
    fn a_request_with_no_worker_fails_and_ends_its_ticket() {
        let mut e = rust("fn main() {}\n");
        let doc = e.current();
        let len = e.buf().len_bytes();
        e.analysis_fixture().unwrap();
        e.analysis.worker = None;
        e.feed_text("ggix<esc>");
        let len2 = e.buf().len_bytes().max(len);
        let _ = e.document_analysis(doc, 0, len2, 0, 80);
        drain(&mut e);
    }
}

/// `Tickets.tla` admission (`View`, `Prepare`, `Apply`): a seeded walk of the view moving between
/// windows of one target, preparations asked for when the stamp changed, and results landing, over
/// the real `Admission` slot and `Editor.frame_stamp`. `NoStrandedWant`: a target whose slot is
/// idle and whose wanted window has no answer always has a preparation owed (`frame_stamp` is
/// `None`). `AdmissionConverges`: once nothing is owed and nothing is pending, the wanted window is
/// answered. A result lands as the worker would post it (`Success`, or a decided `Failed`).
#[test]
fn a_seeded_walk_of_view_moves_never_strands_the_window_the_view_is_on() {
    let seeds: u64 = std::env::var("STROP_ADMISSION_SEEDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(300);
    // One editor, so one analysis worker, for every seed: an editor per seed starts a real
    // worker per seed, and the real jobs they run starve the other analysis tests of the
    // binary on a loaded runner. A seed owns three window widths no earlier seed asked for,
    // so what earlier seeds answered cannot answer for it.
    let mut e = Editor::new(Buffer::from_text("fn main() {}\n"));
    e.fixture_path(Some(PathBuf::from("/workspace/a.rs")));
    let doc = e.current();
    let len = e.buf().len_bytes();
    let target = AnalysisTarget::Document(doc);
    for seed in 1..=seeds {
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut roll = move |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let base = 80 + 3 * seed as usize;
        let windows = [base, base + 1, base + 2];
        e.view.frame_stamp = None;
        let mut want = windows[0];
        let answered = |e: &Editor, width: usize| {
            let key = e.analysis_key(doc, 0, len, 0, width).expect("a key");
            e.exact_entry(&key).is_some()
        };
        let prepare = |e: &mut Editor, want: usize| {
            if e.view.frame_stamp.is_none() {
                e.view.frame_stamp = Some(1);
                let _ = e.document_analysis(doc, 0, len, 0, want);
            }
        };
        let land = |e: &mut Editor, failed: bool| {
            if e.analysis.pending.get(&target).is_some() {
                let outcome = if failed {
                    Outcome::failed(strop_core::worker::FailureKind::Protocol, "no")
                } else {
                    Outcome::Success(FrameAnalysis::default())
                };
                complete_pending(e, &target, outcome);
            }
        };
        for _ in 0..40 {
            match roll(3) {
                0 => {
                    // the view moves: the stamp changes, a preparation is owed
                    want = windows[roll(windows.len())];
                    e.view.frame_stamp = None;
                }
                1 => prepare(&mut e, want),
                _ => land(&mut e, roll(4) == 0),
            }
            let idle = e.analysis.pending.get(&target).is_none();
            assert!(
                !(idle && !answered(&e, want) && e.view.frame_stamp.is_some()),
                "seed {seed}: NoStrandedWant, window {want} unanswered with the slot idle and no preparation owed"
            );
        }
        // fair preparation and results: the window the view is on is answered
        for _ in 0..8 {
            prepare(&mut e, want);
            land(&mut e, false);
        }
        assert!(
            answered(&e, want),
            "seed {seed}: AdmissionConverges, window {want} is never answered"
        );
    }
}

/// The actor starts as a launched job whose ticket ends with the start, and its stop holds a
/// ticket of its own until the actor says it has stopped (#499).
#[test]
fn a_stopping_analysis_actor_holds_a_ticket_until_it_has_stopped() {
    let mut e = Editor::new(Buffer::from_text("fn main() {}\n"));
    e.start_analysis().expect("the actor starts");
    assert!(!e.async_pending(), "a running actor is not pending work");
    e.stop_analysis();
    assert!(e.async_pending(), "the stop is pending until Stopped");
    let delivery = e
        .scheduler
        .recv_matching(crate::editor::test_support::PATIENCE, |delivery| {
            matches!(
                delivery,
                crate::effect::Delivery::Engine(crate::editor::events::EngineEvent::Analysis(
                    AnalysisEvent::Stopped
                ))
            )
        })
        .expect("the actor reports it stopped");
    e.handle_delivery(delivery);
    assert!(!e.async_pending());
}

/// A worker started under `start_worker` holds its ticket only until it is up (or has failed to
/// come up): neither outcome leaves the table pending (#499).
#[test]
fn a_worker_start_ticket_ends_with_the_start_whether_it_comes_up_or_not() {
    use super::Started;
    let mut e = Editor::new(Buffer::from_text("a\n"));
    let up = e
        .start_worker("test.start", || Ok(7_u32))
        .expect("a ticket");
    assert!(matches!(up, Started::Up(7)));
    assert!(!e.scheduler.table.pending());
    let failed = e
        .start_worker("test.start", || {
            Err::<u32, _>(strop_core::worker::Failure::new(
                strop_core::worker::FailureKind::ThreadStart,
                "no thread",
            ))
        })
        .expect("a ticket");
    assert!(matches!(failed, Started::Failed(failure) if failure.message == "no thread"));
    assert!(!e.scheduler.table.pending());
}
