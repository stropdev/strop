//! Readers over a finished trace file: the privacy-preserving metadata
//! export and the forensic node extractor. Both enforce the same physical
//! contract the writer guarantees — schema, contiguous sequence, a single
//! terminal marker — and never trust a truncated file.
use std::io::{self, BufRead, Read, Write};

use serde::Deserialize;
use serde_json::Value;

use crate::{EventKind, MAX_CAPTURE_BYTES, MAX_RECORD_BYTES, SCHEMA_VERSION};

/// One physical trace line as written by the writer.
#[derive(Deserialize)]
pub struct Row {
    pub schema_version: u32,
    pub seq: u64,
    pub event: EventKind,
    pub fields: Value,
}

/// Bounded line size for the reader: a physical line may never exceed the
/// writer's per-record cap plus the envelope the writer adds around it.
const LINE_LIMIT: usize = MAX_RECORD_BYTES + 1024;
/// Reader total: the writer's hard capture bound. A bigger "trace file"
/// is not a trace this crate ever produced.
const TOTAL_LIMIT: usize = MAX_CAPTURE_BYTES;

/// Stream the rows of a trace. Verifies schema, sequence continuity, a
/// single terminal `TraceEnd` and bounded size. Returns whether the file
/// ended complete (`TraceEnd` present with `complete: true`).
///
/// Every row must use the current schema. Chunk carriers are
/// reassembled before delivery: visitors see logical
/// records only, an assembled record keeps its first chunk's sequence, and
/// every corruption of a chunk run is an explicit error. A run abandoned
/// by the stream makes the trace incomplete — an error when the terminal
/// marker claims otherwise — and its partial bytes are never delivered.
pub fn scan(
    mut input: impl BufRead,
    mut visit: impl FnMut(Row) -> io::Result<()>,
) -> io::Result<bool> {
    let (mut total, mut seq, mut ended, mut complete) = (0usize, 1u64, false, false);
    let mut chunks = crate::chunk::Assembler::new();
    loop {
        let mut bytes = Vec::new();
        let read = Read::by_ref(&mut input)
            .take(LINE_LIMIT as u64 + 1)
            .read_until(b'\n', &mut bytes)?;
        if read == 0 {
            break;
        }
        total = total
            .checked_add(read)
            .ok_or_else(|| io::Error::other("input limit"))?;
        if read > LINE_LIMIT || total > TOTAL_LIMIT || bytes.last() != Some(&b'\n') {
            return Err(io::Error::other("trace truncated or exceeds input limit"));
        }
        if ended {
            return Err(io::Error::other("records after trace terminal"));
        }
        let row: Row = serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::other(format!("invalid trace record: {error}")))?;
        if row.schema_version != SCHEMA_VERSION || row.seq != seq {
            return Err(io::Error::other("unsupported schema or missing sequence"));
        }
        seq = seq
            .checked_add(1)
            .ok_or_else(|| io::Error::other("sequence overflow"))?;
        if row.event == EventKind::ReplayChunk {
            if let Some((first, event, fields)) = chunks.accept(row.seq, row.fields)? {
                visit(Row {
                    schema_version: row.schema_version,
                    seq: first,
                    event,
                    fields,
                })?;
            }
            continue;
        }
        if row.event == EventKind::TraceEnd {
            ended = true;
            complete = row.fields["complete"] == true;
            if complete && chunks.is_open() {
                return Err(io::Error::other(
                    "complete trace cannot abandon a chunk run",
                ));
            }
        }
        visit(row)?;
    }
    Ok(ended && complete)
}

/// Metadata export: a POSITIVE projection of the trace. Only the sequence
/// number and the closed `EventKind` category survive — no keys, paste or
/// file text, paths or native byte arrays, argv, command strings, messages,
/// errors, backtraces, protocol packets, identities, content hashes or
/// arbitrary nested fields. It records that categories occurred, nothing
/// else, and is explicitly not replayable.
pub fn metadata(input: impl BufRead, mut out: impl Write) -> io::Result<()> {
    writeln!(
        out,
        "{{\"schema\":\"strop-metadata-export-v1\",\"replayable\":false}}"
    )?;
    let complete = scan(input, |row| {
        serde_json::to_writer(
            &mut out,
            &serde_json::json!({"seq": row.seq, "category": row.event}),
        )?;
        out.write_all(b"\n")
    })?;
    serde_json::to_writer(
        &mut out,
        &serde_json::json!({"export_end":true,"source_complete":complete,"replayable":false}),
    )?;
    out.write_all(b"\n")
}

/// Extract the forensic node stream. Requires a complete full-content
/// capture — a capped, failed or metadata trace is never replayed as a
/// valid prefix — and the nodes must run `Seed`…`End`.
pub fn replay_nodes(input: impl BufRead) -> io::Result<Vec<crate::replay::Node>> {
    let mut nodes = Vec::new();
    let mut full = false;
    let complete =
        scan(input, |row| {
            if row.seq == 1 {
                full = row.event == EventKind::SessionStart && row.fields["full_content"] == true;
            }
            if row.event == EventKind::Replay {
                nodes.push(serde_json::from_value(row.fields).map_err(|error| {
                    io::Error::other(format!("invalid forensic record: {error}"))
                })?);
            }
            Ok(())
        })?;
    if nodes
        .iter()
        .any(|node| matches!(node, crate::replay::Node::Opaque { .. }))
    {
        return Err(io::Error::other(
            "terminal-content replay unavailable: private content was omitted; re-record with explicit private terminal capture",
        ));
    }
    if !full || !complete {
        return Err(io::Error::other(
            "full replay requires complete full-content capture",
        ));
    }
    if !matches!(nodes.first(), Some(crate::replay::Node::Seed { .. }))
        || !matches!(nodes.last(), Some(crate::replay::Node::End))
    {
        return Err(io::Error::other("missing forensic seed or end"));
    }
    Ok(nodes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(seq: u64, event: &str, fields: &str) -> String {
        format!(
            "{{\"schema_version\":{SCHEMA_VERSION},\"seq\":{seq},\"elapsed_us\":0,\"event\":\"{event}\",\"fields\":{fields}}}\n"
        )
    }

    fn end(seq: u64, complete: bool) -> String {
        row(seq, "trace_end", &format!("{{\"complete\":{complete}}}"))
    }

    fn scanned(text: &str) -> io::Result<bool> {
        scan(text.as_bytes(), |_| Ok(()))
    }

    #[test]
    fn a_line_of_exactly_the_limit_is_read_and_one_byte_more_is_refused() {
        let padded = |extra: usize| {
            let bare = row(1, "input", "{\"p\":\"\"}").len();
            // A full writer record plus a 1 KiB envelope, including the newline.
            let pad = "x".repeat(MAX_RECORD_BYTES + 1024 - bare + extra);
            format!(
                "{}{}",
                row(1, "input", &format!("{{\"p\":\"{pad}\"}}")),
                end(2, true)
            )
        };
        assert!(scanned(&padded(0)).unwrap());
        let error = scanned(&padded(1)).unwrap_err();
        assert!(
            error.to_string().contains("truncated or exceeds"),
            "{error}"
        );
    }

    #[test]
    fn every_row_must_have_the_current_schema_and_the_next_sequence() {
        let first = row(1, "input", "{}");
        let wrong_schema = end(2, true).replace(
            &format!("\"schema_version\":{SCHEMA_VERSION}"),
            "\"schema_version\":0",
        );
        for last in [wrong_schema, end(1, true), end(3, true)] {
            assert!(scanned(&format!("{first}{last}")).is_err());
        }
    }

    #[test]
    fn metadata_exports_only_categories_and_reports_incomplete_input() {
        let first = row(
            1,
            "input",
            r#"{"key":"private","nested":{"path":"private"}}"#,
        );
        for complete in [false, true] {
            let source = format!("{first}{}", end(2, complete));
            let mut out = Vec::new();
            metadata(source.as_bytes(), &mut out).unwrap();
            let rows: Vec<Value> = serde_json::Deserializer::from_slice(&out)
                .into_iter()
                .collect::<Result<_, _>>()
                .unwrap();
            assert_eq!(
                rows,
                [
                    serde_json::json!({"schema":"strop-metadata-export-v1", "replayable":false}),
                    serde_json::json!({"seq":1, "category":"input"}),
                    serde_json::json!({"seq":2, "category":"trace_end"}),
                    serde_json::json!({"export_end":true,"source_complete":complete,"replayable":false}),
                ]
            );
        }
    }

    #[test]
    fn a_trace_missing_its_final_newline_or_continuing_past_its_end_is_refused() {
        let text = format!("{}{}", row(1, "input", "{}"), end(2, true));
        assert!(scanned(&text).unwrap());
        assert!(scanned(text.trim_end()).is_err());
        let after = format!("{text}{}", row(3, "input", "{}"));
        assert!(scanned(&after)
            .unwrap_err()
            .to_string()
            .contains("after trace terminal"));
        assert!(!scanned(&format!("{}{}", row(1, "input", "{}"), end(2, false))).unwrap());
    }

    fn forensic(first: &str, complete: bool) -> String {
        let seed = row(2, "replay", "{\"kind\":\"seed\",\"value\":{}}");
        let stop = row(3, "replay", "{\"kind\":\"end\"}");
        format!("{first}{seed}{stop}{}", end(4, complete))
    }

    #[test]
    fn replay_needs_a_full_content_session_start_and_a_complete_end() {
        let start = |full: bool| row(1, "session_start", &format!("{{\"full_content\":{full}}}"));
        let nodes = replay_nodes(forensic(&start(true), true).as_bytes()).unwrap();
        assert_eq!(nodes.len(), 2);
        // not full, or not complete, each refuses on its own
        for (first, complete) in [(start(false), true), (start(true), false)] {
            let error = replay_nodes(forensic(&first, complete).as_bytes()).unwrap_err();
            assert!(
                error.to_string().contains("full replay requires"),
                "{error}"
            );
        }
        // a stream must run seed .. end, each side checked alone
        let start_row = start(true);
        let end_only = format!(
            "{start_row}{}{}",
            row(2, "replay", "{\"kind\":\"end\"}"),
            end(3, true)
        );
        let seed_only = format!(
            "{start_row}{}{}",
            row(2, "replay", "{\"kind\":\"seed\",\"value\":{}}"),
            end(3, true)
        );
        for text in [end_only, seed_only] {
            let error = replay_nodes(text.as_bytes()).unwrap_err();
            assert!(
                error.to_string().contains("missing forensic seed or end"),
                "{error}"
            );
        }
        // only a session start can claim full content
        let imposter = row(1, "input", "{\"full_content\":true}");
        let error = replay_nodes(forensic(&imposter, true).as_bytes()).unwrap_err();
        assert!(
            error.to_string().contains("full replay requires"),
            "{error}"
        );
    }
}
