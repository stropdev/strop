//! Trace consumers. `write_script` is the honest INPUT extractor: it
//! turns a full-content trace into an inspectable headless script and
//! never executes anything. `run_full` is the R11 forensic replay: a
//! complete full-content capture is reconstructed deterministically from
//! its seed and injected service results.
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::path::Path;
use strop_core::frontend_input::Key;

/// The schema the input extractor understands (`strop_trace::SCHEMA_VERSION`).
/// It has chunked oversize carriers, which input extraction skips — a
/// chunked seed still refuses loudly as "no initial document snapshot".
const EXTRACT_SCHEMA: u32 = strop_trace::SCHEMA_VERSION;

pub fn write_script(path: &Path, out: &mut dyn Write) -> io::Result<()> {
    let source = io::BufReader::new(std::fs::File::open(path)?);
    let mut initial = false;
    // metadata-only: the original file's path is still to be named
    let mut unnamed = false;
    let mut complete = false;
    let mut ended = false;
    writeln!(
        out,
        "# Extracted input only: inspect before executing; commands may write files or run shells."
    )?;
    writeln!(out, "# External services and filesystem state are not replayed. Initial content is a scratch buffer.")?;
    for (expected_sequence, line) in (1..).zip(source.lines()) {
        let line = line?;
        let mut event: Value = serde_json::from_str(&line).map_err(io::Error::other)?;
        if !event["schema_version"]
            .as_u64()
            .and_then(|version| u32::try_from(version).ok())
            .is_some_and(|version| version == EXTRACT_SCHEMA)
            || event["seq"] != expected_sequence
        {
            return Err(io::Error::other(
                "unsupported schema or incomplete trace sequence",
            ));
        }
        if ended {
            return Err(io::Error::other("records after trace terminal"));
        }
        let fields = &event["fields"];
        match event["event"].as_str() {
            Some("replay") if fields["kind"] == "opaque" => {
                return Err(io::Error::other(
                    "input extraction unavailable: private terminal content was omitted",
                ));
            }
            Some("replay")
                if fields["kind"] == "action"
                    && fields["value"]["Event"].get("TerminalUpdate").is_some() =>
            {
                return Err(io::Error::other(
                    "terminal captures require `strop replay TRACE`; input-only extraction cannot reproduce PTY state",
                ));
            }
            Some("replay") if !initial && fields["kind"] == "seed" => {
                let seed: crate::editor::trace::seed::Seed =
                    serde_json::from_value(event["fields"]["value"].take())
                        .map_err(io::Error::other)?;
                writeln!(out, "buffer {}", serde_json::to_string(seed.input_text()?)?)?;
                initial = true;
            }
            Some("document") if !initial => {
                match fields["text"].as_str() {
                    Some(text) => writeln!(out, "buffer {}", serde_json::to_string(text)?)?,
                    None => metadata_only(out, document_path(fields))?,
                }
                initial = true;
            }
            Some("document") if unnamed => {
                if let Some(path) = document_path(fields) {
                    writeln!(out, "# Original file: {}", path.display())?;
                    unnamed = false;
                }
            }
            Some("input") if fields["source"] == "external" => {
                if !initial {
                    // A metadata-only capture (no --log-content) records
                    // keys but never document text, and its diagnostic
                    // snapshot follows the first key (B11).
                    metadata_only(out, None)?;
                    initial = true;
                    unnamed = true;
                }
                if fields["action"] == "quit_intent" {
                    writeln!(out, "quit-intent")?;
                } else if fields["action"] == "mouse" {
                    let input = serde_json::json!({ "Mouse": fields["mouse"] });
                    writeln!(out, "input {input}")?;
                } else {
                    let key: Key =
                        serde_json::from_value(fields["key"].clone()).map_err(io::Error::other)?;
                    writeln!(out, "key {}", serde_json::to_string(&key)?)?;
                }
            }
            Some("paste") => {
                let text = fields["text"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("paste contents were not captured"))?;
                writeln!(out, "paste {}", serde_json::to_string(text)?)?;
            }
            Some("resize") => {
                let columns = fields["columns"]
                    .as_u64()
                    .ok_or_else(|| io::Error::other("missing resize columns"))?;
                let rows = fields["rows"]
                    .as_u64()
                    .ok_or_else(|| io::Error::other("missing resize rows"))?;
                writeln!(out, "resize {columns} {rows}")?;
            }
            Some("session_end") => complete = fields["success"] == true,
            Some("trace_end") => {
                ended = true;
                if fields["complete"] != true {
                    return Err(io::Error::other("trace reports a capped or failed capture"));
                }
            }
            Some("error") if fields["incomplete"] == true => {
                return Err(io::Error::other("trace reports lost events"))
            }
            _ => {}
        }
    }
    if !initial {
        return Err(io::Error::other("trace has no initial document snapshot"));
    }
    if !ended {
        writeln!(out, "# Trace has no terminal marker: it was truncated.")?;
    }
    if !complete {
        writeln!(
            out,
            "# Trace has no successful session end (crash/error or truncated capture)."
        )?;
    }
    writeln!(out, "frame\nstate")
}

/// The path a `document` record names, when it names one.
fn document_path(fields: &Value) -> Option<std::path::PathBuf> {
    strop_core::path_serde::deserialize(fields.get("path")?.clone()).ok()
}

/// No document text was captured: the script carries the keys and says
/// how to run them against the original file instead of a `buffer`.
fn metadata_only(out: &mut dyn Write, path: Option<std::path::PathBuf>) -> io::Result<()> {
    writeln!(
        out,
        "# Metadata-only trace (no --log-content): the initial document was not captured."
    )?;
    match path {
        Some(path) => writeln!(
            out,
            "# Run against the original file: strop headless THIS-SCRIPT {}",
            path.display()
        ),
        None => writeln!(
            out,
            "# Run against the original file: strop headless THIS-SCRIPT FILE"
        ),
    }
}

/// Full forensic replay (`strop replay TRACE`): reconstruct the seeded editor
/// and re-run every recorded action with native launches suppressed. The
/// final logical state is printed; divergence is an error, not a diff.
pub fn run_full(path: &Path, out: &mut dyn Write) -> io::Result<()> {
    let source = io::BufReader::new(std::fs::File::open(path)?);
    let nodes = strop_trace::export::replay_nodes(source)?;
    let editor = replay_nodes(nodes)?;
    writeln!(out, "{}", crate::editor::state_json(&editor))
}

/// The replay driver: every recorded action runs through the engine's shared
/// body, and each recorded frame through the same frame step a live session
/// paints with, which checks the recorded cells.
pub(crate) fn replay_nodes(
    nodes: Vec<strop_trace::replay::Node>,
) -> io::Result<crate::editor::Editor> {
    use crate::editor::trace::drive::Replayed;
    let mut editor = crate::editor::Editor::replaying(nodes)?;
    let mut painter = strop_view::Painter::new();
    while let Some(step) = editor.replay_step()? {
        if let Replayed::Frame {
            columns,
            rows,
            paint: true,
        } = step
        {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(columns, rows))?;
            crate::frame_capture::paint(&mut terminal, |frame| {
                crate::frame_capture::observe_frame(&mut editor, &mut painter, frame, false)
            })?;
        }
        if matches!(step, Replayed::Frame { .. }) {
            editor.frame_replayed()?;
        }
    }
    Ok(editor)
}
