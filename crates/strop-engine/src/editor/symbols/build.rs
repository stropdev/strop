//! Building a document's symbol list: the server request or the outline
//! job, their replies, and the one place a result lands ([`settle`]).

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use strop_core::id::{BufferRevision, DocumentId};
use strop_core::worker::{Completion, Failure, FailureKind, Outcome, Ticket};
use strop_lsp::{ProtoSymbol, ReplyContext, RequestKind};
use strop_syntax::languages::LanguageId;

use super::outline::{OutlineKey, Work};
use super::store::{self, Build, BuildId, Current, Delivery, Producer, SymbolList};
use super::{current_of, display_root, matches_document, outline_language};
use crate::editor::{trace, Editor};

fn record_start(editor: &Editor, build: &Build) {
    editor.trace_record(strop_core::trace::EventKind::JobStarted, || {
        serde_json::json!({
            "service": "symbols",
            "request": match build.producer {
                Producer::Outline => "outline",
                Producer::Server(_) => "server",
            },
            "document": {"slot": build.document.index(), "generation": build.document.generation()},
            "revision": build.revision.get(),
            "open": build.open,
        })
    });
}

pub(super) fn record_finish(editor: &Editor, result: &'static str, symbols: usize) {
    editor.trace_record(
        strop_core::trace::EventKind::JobFinished,
        || serde_json::json!({"service": "symbols", "result": result, "symbols": symbols}),
    );
}

/// Ask the current document's server. A background build is silent: a
/// refusal changes no message.
pub(super) fn start_server(editor: &mut Editor, open: bool) {
    let silent = (!open).then(|| editor.world.message.clone());
    let prepared = editor.lsp_prepare(RequestKind::DocumentSymbols, None);
    if let Some(message) = silent.clone() {
        editor.world.message = message;
    }
    let Some((server, prepared)) = prepared else {
        return;
    };
    let stamp = prepared.stamp;
    let build = Build {
        id: BuildId::Server(stamp),
        document: stamp.document,
        revision: stamp.revision,
        producer: Producer::Server(server),
        workspace: display_root(editor, stamp.document).1,
        open,
    };
    // Own the reply before the request leaves: a replayed reply is
    // validated against exactly this build.
    editor.analysis.symbols.store.begin(build);
    record_start(editor, &build);
    if let Err(error) = editor.lsp_launch(server, prepared) {
        editor.analysis.symbols.store.abandon();
        if silent.is_none() {
            editor.world.message = error;
        }
    }
}

pub(super) fn start_outline(editor: &mut Editor, document: DocumentId, open: bool) {
    let (Some(language), Some(location), Some(doc)) = (
        outline_language(editor, document),
        editor.lsp_document_location(document),
        editor.world.docs.get(document),
    ) else {
        return;
    };
    let revision = doc.buf().revision();
    let rope = doc.buf().snapshot();
    let issued = match editor
        .scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
    {
        Ok(issued) => issued,
        Err(error) => {
            if open {
                editor.world.message = error.message;
            }
            return;
        }
    };
    let request = issued.id;
    let workspace = display_root(editor, document).1;
    let ticket = Ticket {
        request,
        key: OutlineKey {
            document,
            revision,
            language,
            workspace,
        },
    };
    let build = Build {
        id: BuildId::Outline(request),
        document,
        revision,
        producer: Producer::Outline,
        workspace,
        open,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    editor.analysis.symbols.store.begin(build);
    editor.analysis.symbols.cancel = Some(cancel.clone());
    record_start(editor, &build);
    let shard = location.local_path().and_then(|path| {
        let port = editor.scheduler.port();
        let root = port.inventory_root(&editor.world.cwd)?;
        port.disk_shard(&root, path)
    });
    let root = display_root(editor, document).0.to_owned();
    let work = Work {
        ticket,
        rope,
        root,
        shard,
        location,
        cancel,
    };
    let events = editor.analysis.tx.clone();
    let worker = outline_worker(editor);
    let key = work.ticket.key.clone();
    let job = crate::effect::EngineJob::new("symbols.outline", &key, move |failure| {
        let ticket = work.ticket.clone();
        let failure = match (failure, worker) {
            (Some(failure), _) => Some(failure),
            (None, Ok(worker)) => worker
                .submit(work)
                .err()
                .map(|()| Failure::new(FailureKind::Disconnected, "the outline thread stopped")),
            (None, Err(message)) => Some(Failure::new(FailureKind::Disconnected, message)),
        };
        if let Some(failure) = failure {
            events.deliver(crate::editor::analysis::AnalysisEvent::Outlined(Box::new(
                Completion {
                    ticket,
                    outcome: Outcome::failed(failure.kind, failure.message),
                },
            )));
        }
    });
    let effect = crate::effect::Effect::Launch {
        ticket: issued,
        job: crate::effect::Job::Engine(job),
    };
    editor.scheduler.launch(effect, &editor.world.tape);
}

/// An outline job ended.
pub(crate) fn outline_done(editor: &mut Editor, completion: Completion<OutlineKey, SymbolList>) {
    if !editor.end_engine_ticket(completion.ticket.request, &completion.outcome) {
        return;
    }
    let id = BuildId::Outline(completion.ticket.request);
    use strop_kernel::admission as a;
    let key = &completion.ticket.key;
    // Native display root and frozen live document. Syntax extraction
    // has no child binding, project declaration or scan generation.
    let stamp = |workspace: store::Workspace,
                 document: DocumentId,
                 revision: BufferRevision,
                 language: LanguageId,
                 query| {
        let (root, root_incarnation) = workspace.map_or((0, 0), |(id, incarnation)| {
            (
                ((id.index() as u64) << 32) | u64::from(id.generation()),
                incarnation,
            )
        });
        a::AnswerStamp {
            resource: a::Resource {
                root,
                root_incarnation,
                path: document.index() as u64,
                path_incarnation: document.generation().into(),
            },
            content: revision.get(),
            language: language as u64,
            schema: 2, // DeclarationSchema::ByteRangesV2, converted to UTF-8 positions
            query,
            child: 0,
            declaration: 0,
            scan: 0,
        }
    };
    let answer = a::Answer {
        stamp: stamp(
            key.workspace,
            key.document,
            key.revision,
            key.language,
            completion.ticket.request.get(),
        ),
        origin: a::Origin::Buffer,
        producer: a::Producer::Syntax(key.language as u64),
    };
    let current = current_of(editor, key.document).filter(|current| {
        let Some(build) = editor.analysis.symbols.store.building() else {
            return false;
        };
        let BuildId::Outline(request) = build.id else {
            return false;
        };
        let Some(language) = outline_language(editor, current.document) else {
            return false;
        };
        let target = a::Target {
            stamp: stamp(
                current.workspace,
                build.document,
                current.revision,
                language,
                request.get(),
            ),
            surface: a::Surface::BufferPending,
            designated: a::Designation::Syntax(language as u64),
        };
        key.workspace == current.workspace
            && current.producer == Some(Producer::Outline)
            && a::admit(Some(&target), &answer)
    });
    let (symbols, failure) = match completion.outcome {
        Outcome::Success(symbols) => (Some(symbols), None),
        Outcome::Failed { failure, .. } => (None, Some(failure.message)),
        Outcome::Cancelled(_) => (None, None),
    };
    settle(editor, id, current, symbols, failure);
}

/// A server answered a `documentSymbol` request, with symbols or with a
/// note (an error, or "no symbols").
pub(crate) fn server_reply(
    editor: &mut Editor,
    context: &ReplyContext,
    symbols: Option<Vec<ProtoSymbol>>,
    note: Option<String>,
) {
    let stamp = context.stamp;
    let id = BuildId::Server(stamp);
    let current = current_of(editor, stamp.document);
    let Some(rows) = symbols else {
        settle(editor, id, current, None, note);
        return;
    };
    if context.kind != RequestKind::DocumentSymbols
        || editor.analysis.symbols.store.building().map(|b| b.id) != Some(id)
    {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "symbols",
            "unowned server reply",
        );
        return;
    }
    if !current.is_some_and(|c| {
        c.document == stamp.document
            && c.revision == stamp.revision
            && c.producer == Some(Producer::Server(stamp.server))
    }) {
        settle(editor, id, current, None, None);
        return;
    }
    let Some(binding) = editor.lsp_state.bindings.get(&stamp.document) else {
        return;
    };
    let root = binding.root.clone();
    let location = strop_core::workspace::ResourceLocation {
        filesystem: binding.target.clone(),
        path: binding.path.clone(),
    };
    let issued = match editor
        .scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
    {
        Ok(issued) => issued,
        Err(error) => return settle(editor, id, current, None, Some(error.message)),
    };
    let worker = outline_worker(editor);
    // The launch is synchronous: a start that failed leaves its reason here.
    let failed = Arc::new(parking_lot::Mutex::new(None::<String>));
    let reason = failed.clone();
    let owned = *context;
    let job = crate::effect::EngineJob::new("symbols.prepare_server", context, move |failure| {
        let error = match (failure, worker) {
            (Some(failure), _) => Some(failure.message),
            (None, Ok(worker)) => worker
                .prepare_server(owned, root, location, rows)
                .err()
                .map(|()| "the symbol worker stopped".to_string()),
            (None, Err(message)) => Some(message),
        };
        *reason.lock() = error;
    })
    .key_only();
    editor
        .analysis
        .symbols
        .server_tickets
        .push((stamp, issued.id));
    let effect = crate::effect::Effect::Launch {
        ticket: issued,
        job: crate::effect::Job::Engine(job),
    };
    editor.scheduler.launch(effect, &editor.world.tape);
    let error = failed.lock().take();
    if let Some(error) = error {
        editor
            .analysis
            .symbols
            .server_tickets
            .retain(|(held, _)| *held != stamp);
        let outcome: Outcome<()> = Outcome::failed(FailureKind::Disconnected, error.clone());
        editor.end_engine_ticket(issued.id, &outcome);
        settle(editor, id, current, None, Some(error));
    }
}

pub(crate) fn server_prepared(editor: &mut Editor, context: ReplyContext, list: SymbolList) {
    let ticket = {
        let tickets = &mut editor.analysis.symbols.server_tickets;
        tickets
            .iter()
            .position(|(held, _)| *held == context.stamp)
            .map(|at| tickets.remove(at).1)
    };
    let Some(ticket) = ticket else {
        trace::services::rejected(
            &*editor.scheduler.trace_sink,
            "symbols",
            "server list without a ticket",
        );
        return;
    };
    let ended: Outcome<()> = Outcome::Success(());
    if !editor.end_engine_ticket(ticket, &ended) {
        return;
    }
    let current = current_of(editor, context.stamp.document);
    settle(
        editor,
        BuildId::Server(context.stamp),
        current,
        Some(list),
        None,
    );
}

/// The one place a build's result lands (0099 §5.4).
fn settle(
    editor: &mut Editor,
    id: BuildId,
    current: Option<Current>,
    symbols: Option<SymbolList>,
    failure: Option<String>,
) {
    let outline = matches!(id, BuildId::Outline(_));
    let current = current.filter(|c| {
        symbols.as_ref().is_none_or(|list| {
            let (root, _) = display_root(editor, c.document);
            root == list.root.path && matches_document(editor, c.document, list)
        })
    });
    let delivery = editor.analysis.symbols.store.deliver(id, current, symbols);
    if outline && !matches!(delivery, Delivery::Unowned) {
        editor.analysis.symbols.cancel = None;
    }
    match delivery {
        Delivery::Unowned => {
            trace::services::rejected(&*editor.scheduler.trace_sink, "symbols", "build superseded")
        }
        Delivery::Stale(build) => {
            trace::services::rejected(
                &*editor.scheduler.trace_sink,
                "symbols",
                "document, revision or server changed",
            );
            record_finish(editor, "stale", 0);
            if build.open {
                editor.world.message = "document symbols: the buffer changed — press again".into();
            }
        }
        Delivery::Failed(build) => {
            record_finish(editor, "failed", 0);
            if build.open {
                editor.world.message =
                    failure.unwrap_or_else(|| "document symbols cancelled".into());
            }
        }
        Delivery::Fresh(build, symbols) => {
            record_finish(editor, "fresh", symbols.rows.len());
            if build.open && !editor.world.docs.is_empty() && editor.current() == build.document {
                show(editor, build.producer, symbols);
            }
        }
    }
}

/// Open the picker on one list.
pub(super) fn show(editor: &mut Editor, producer: Producer, symbols: SymbolList) {
    if symbols.rows.is_empty() {
        editor.world.message = "no symbols in this document".into();
        return;
    }
    let mut picker = strop_picker::Picker::new(strop_picker::Kind::Symbols, Vec::new(), false);
    picker.items = symbols.catalog;
    picker.rows = strop_picker::Rows::Prepared(symbols.listing);
    let mut glue = crate::editor::picker::PickerGlue::diagnostics(picker);
    glue.document_symbols = current_of(editor, editor.current());
    glue.ranked_query = Some(String::new());
    editor.set_picker(glue);
    if producer == Producer::Outline {
        editor.world.message =
            "symbols from the syntax tree: no language server serves this file".into();
    }
}

/// The outline thread, started on first use as a launched job: its ticket is
/// the start, and ends once the thread is up or has failed to come up. A
/// replay starts nothing (no job runs in one), so it has no thread to hand out.
pub(super) fn outline_worker(editor: &mut Editor) -> Result<super::outline::Worker, String> {
    if let Some(worker) = &editor.analysis.symbols.worker {
        return Ok(worker.clone());
    }
    let Some(extract) = editor.analysis.symbols.extract.take() else {
        return Err("the outline thread stopped".into());
    };
    let id = editor
        .scheduler
        .issue(crate::effect::Scope::Session, crate::effect::Class::Read)
        .map_err(|error| error.message)?
        .id;
    let events = editor.analysis.tx.clone();
    let runtime = editor.scheduler.runtime();
    let started = Arc::new(parking_lot::Mutex::new(
        None::<Result<(super::outline::Worker, strop_core::worker::CancelHandle), String>>,
    ));
    let state = started.clone();
    let job = crate::effect::EngineJob::new("symbols.start", &(), move |failure| {
        *state.lock() = Some(match failure {
            Some(failure) => Err(failure.message),
            None => super::outline::Worker::start(&*runtime, events, extract)
                .map_err(|failure| failure.message),
        });
    })
    .key_only();
    editor.launch_engine_job(id, job);
    let started = started.lock().take();
    let ended: Outcome<()> = match &started {
        Some(Err(message)) => Outcome::failed(FailureKind::Protocol, message.clone()),
        Some(Ok(_)) | None => Outcome::Success(()),
    };
    editor.end_engine_ticket(id, &ended);
    match started {
        Some(Ok((worker, handle))) => {
            editor.analysis.symbols.worker = Some(worker.clone());
            editor.analysis.symbols.actor = Some(handle);
            Ok(worker)
        }
        Some(Err(message)) => Err(message),
        None => Err("the outline thread did not start".into()),
    }
}
