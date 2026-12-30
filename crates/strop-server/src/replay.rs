//! Trace consumers. `write_script` is the honest INPUT extractor: it
//! turns a full-content trace into an inspectable headless script and
//! never executes anything. `run_full` is the R11 forensic replay: a
//! complete full-content capture is reconstructed deterministically from
//! its seed and injected service results.
use serde_json::Value;
use std::io::{self, BufRead, Write};
use std::path::Path;
use strop_core::frontend_input::Key;
use strop_host::cap::LocalFs;

/// The schema the input extractor understands (`strop_core::trace::SCHEMA_VERSION`).
/// It has chunked oversize carriers, which input extraction skips — a
/// chunked seed still refuses loudly as "no initial document snapshot".
const EXTRACT_SCHEMA: u32 = strop_core::trace::SCHEMA_VERSION;

pub fn write_script(files: LocalFs, path: &Path, out: &mut dyn Write) -> io::Result<()> {
    let source = io::BufReader::new(files.open(path)?);
    let mut script = Script::default();
    writeln!(
        out,
        "# Extracted input only: inspect before executing; commands may write files or run shells."
    )?;
    writeln!(out, "# External services and filesystem state are not replayed. Initial content is a scratch buffer.")?;
    for (expected_sequence, line) in (1..).zip(source.lines()) {
        let event: Value = serde_json::from_str(&line?).map_err(io::Error::other)?;
        if event["schema_version"].as_u64() != Some(EXTRACT_SCHEMA.into())
            || event["seq"] != expected_sequence
        {
            return Err(io::Error::other(
                "unsupported schema or incomplete trace sequence",
            ));
        }
        if script.ended {
            return Err(io::Error::other("records after trace terminal"));
        }
        script.record(event, out)?;
    }
    if !script.initial {
        return Err(io::Error::other("trace has no initial document snapshot"));
    }
    if !script.ended {
        writeln!(out, "# Trace has no terminal marker: it was truncated.")?;
    }
    if !script.complete {
        writeln!(
            out,
            "# Trace has no successful session end (crash/error or truncated capture)."
        )?;
    }
    writeln!(out, "frame\nstate")
}

/// What the records read so far have settled.
#[derive(Default)]
struct Script {
    /// The initial document, or the reason there is none, is written.
    initial: bool,
    /// metadata-only: the original file's path is still to be named
    unnamed: bool,
    complete: bool,
    ended: bool,
}

impl Script {
    fn record(&mut self, mut event: Value, out: &mut dyn Write) -> io::Result<()> {
        let fields = event["fields"].take();
        match event["event"].as_str() {
            Some("replay") if !self.initial && fields["kind"] == "seed" => {
                let seed: crate::editor::trace::seed::Seed =
                    serde_json::from_value(fields["value"].clone()).map_err(io::Error::other)?;
                writeln!(out, "buffer {}", serde_json::to_string(seed.input_text()?)?)?;
                self.initial = true;
            }
            Some("document") => self.document(&fields, out)?,
            Some("input") if fields["source"] == "external" => {
                if !self.initial {
                    // A metadata-only capture (no --log-content) records
                    // keys but never document text, and its diagnostic
                    // snapshot follows the first key (B11).
                    metadata_only(out, None)?;
                    self.initial = true;
                    self.unnamed = true;
                }
                input(&fields, out)?;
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
            Some("session_end") => self.complete = fields["success"] == true,
            Some("trace_end") => {
                self.ended = true;
                if fields["complete"] != true {
                    return Err(io::Error::other("trace reports a capped or failed capture"));
                }
            }
            Some("error") if fields["incomplete"] == true => {
                return Err(io::Error::other("trace reports lost events"))
            }
            _ => {}
        }
        Ok(())
    }

    /// The first document is the script's buffer; without its text, a later one names the file.
    fn document(&mut self, fields: &Value, out: &mut dyn Write) -> io::Result<()> {
        if !self.initial {
            self.initial = true;
            return match fields["text"].as_str() {
                Some(text) => writeln!(out, "buffer {}", serde_json::to_string(text)?),
                None => metadata_only(out, document_path(fields)),
            };
        }
        if let Some(path) = document_path(fields).filter(|_| self.unnamed) {
            writeln!(out, "# Original file: {}", path.display())?;
            self.unnamed = false;
        }
        Ok(())
    }
}

fn input(fields: &Value, out: &mut dyn Write) -> io::Result<()> {
    if fields["action"] == "quit_intent" {
        writeln!(out, "quit-intent")
    } else if fields["action"] == "mouse" {
        let input = serde_json::json!({ "Mouse": fields["mouse"] });
        writeln!(out, "input {input}")
    } else {
        let key: Key = serde_json::from_value(fields["key"].clone()).map_err(io::Error::other)?;
        writeln!(out, "key {}", serde_json::to_string(&key)?)
    }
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
pub fn run_full(files: LocalFs, path: &Path, out: &mut dyn Write) -> io::Result<()> {
    let source = io::BufReader::new(files.open(path)?);
    let nodes = strop_core::trace::export::replay_nodes(source)?;
    let editor = replay_nodes(nodes)?;
    writeln!(out, "{}", crate::editor::state_json(&editor))
}

/// The replay driver: every recorded action (including `Action::Viewport`)
/// runs purely through the engine reducer with zero painting or host I/O (#1173).
pub(crate) fn replay_nodes(
    nodes: Vec<strop_core::trace::replay::Node>,
) -> io::Result<crate::editor::Editor> {
    let mut editor = crate::editor::Editor::replaying(nodes)?;
    while editor.replay_step()? {}
    Ok(editor)
}
