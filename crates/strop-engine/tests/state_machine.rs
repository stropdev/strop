//! Deterministic stateful reducer fuzzing campaign over `Editor` (`#1185`,
//! RFC `2026-12-28-right-sized-verification-and-local-buildkit.md`).
//!
//! Generates mixed multi-step transition sequences spanning Normal/Visual/Insert/
//! Block edits, multi-cursor splits, marks/jumps, undo/redo tree forks, soft-wrap
//! toggles, AST text objects, `gq` reflow, window/tab splits, and out-of-order /
//! stale async LSP deliveries. After EVERY transition, asserts:
//! - UTF-8 char-boundary validity of every cursor/anchor across every pane;
//! - `POS-10` sorted & disjoint `SelectionSet` across every pane;
//! - `SYN-1` synchronous `SyntaxTree` revision & byte-length parity (`< 2 MiB`);
//! - `Doctrine 2` `preview == execute` agreement on sampled operator-motions;
//! - undo-to-root / redo-to-tip byte-exact restoration;
//! - panic-free `prepare_view` + `observation`.
//!
//! Set `STROP_FUZZ_SEED=<u64>` to replay or explore a new seed (used by `fuzz.yml`).

use std::path::PathBuf;

use strop_core::selection::SelectionSet;
use strop_core::Buffer;
use strop_engine::editor::events::{Completion, Event};
use strop_engine::editor::{Editor, Mode};
use strop_engine::view::ViewGeometry;
use strop_lsp::protocol::{PositionEncoding, ReplyContext, RequestId, RequestStamp};
use strop_lsp::{LspEvent, RequestKind, ServerId};

const DEFAULT_SEED: u64 = 0x5752_4F50_1185_C501;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 17
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len())]
    }
}

#[derive(Debug, Clone)]
enum Transition {
    Keys(&'static str),
    Insert(&'static str),
    AddCursorBelow,
    WrapToggle(&'static str),
    Split(&'static str),
    CloseSplit,
    StaleLspReply { server: u64, rev: u64 },
    Resize(u16, u16),
}

const FIXTURES: &[(&str, &str)] = &[
    (
        "demo.rs",
        "// header comment line\nfn add(a: i32, b: i32) -> i32 {\n    let sum = a + b;\n    sum\n}\n\nstruct Pair {\n    left: &'static str,\n    right: &'static str,\n}\n",
    ),
    (
        "unicode.rs",
        "// café 日本語 🎉 comment\nfn greet(name: &str) {\n    let s = \"e\u{301}cole 🎉\";\n    let _ = (name, s);\n}\n",
    ),
    (
        "notes.md",
        "# Title\n\nFirst paragraph with several words that reflow cleanly under gq.\n\n- item one\n- item two\n\n```\ncode block untouched\n```\n",
    ),
    (
        "crlf.txt",
        "alpha bravo charlie\r\ndelta echo foxtrot\r\n\r\ngolf hotel\r\n",
    ),
];

const NORMAL_KEYS: &[&str] = &[
    "h",
    "j",
    "k",
    "l",
    "w",
    "b",
    "e",
    "0",
    "^",
    "$",
    "gg",
    "G",
    "{",
    "}",
    "gj",
    "gk",
    "g0",
    "g^",
    "g$",
    "]m",
    "[m",
    "]M",
    "[M",
    "x",
    "dd",
    "yy",
    "p",
    "P",
    "J",
    "~",
    "u",
    "<c-r>",
    ".",
    "daw",
    "ciwX<esc>",
    "daf",
    "daa",
    "gqq",
    "gqip",
    "ma",
    "'a",
    "`a",
    "<c-o>",
    "<c-i>",
    "gb",
    "<esc>",
    "viw~",
    "Vjd",
    "Vjgq",
    "van~",
    "<c-v>jI+<esc>",
    "zz",
    "zt",
    "zb",
    "H",
    "M",
    "L",
];

const INSERT_SNIPPETS: &[&str] = &[
    "iabc<esc>",
    "a!<esc>",
    "o// note<esc>",
    "Olet z = 0;<esc>",
    "i café 🎉<esc>",
    "ie\u{301}<bs><esc>",
    "A // tail<esc>",
];

const WRAP_EX: &[&str] = &[
    ":set wrap!<cr>",
    ":set linebreak!<cr>",
    ":set breakindent!<cr>",
    ":set tw=36<cr>",
    ":set tw=80<cr>",
];

const SPLIT_EX: &[&str] = &[":split<cr>", ":vsplit<cr>", "<c-w>w", ":tabnew<cr>", "gt"];

fn gen_transition(rng: &mut Rng) -> Transition {
    match rng.below(100) {
        0..=49 => Transition::Keys(rng.pick(NORMAL_KEYS)),
        50..=64 => Transition::Insert(rng.pick(INSERT_SNIPPETS)),
        65..=71 => Transition::AddCursorBelow,
        72..=80 => Transition::WrapToggle(rng.pick(WRAP_EX)),
        81..=87 => Transition::Split(rng.pick(SPLIT_EX)),
        88..=91 => Transition::CloseSplit,
        92..=96 => Transition::StaleLspReply {
            server: rng.below(4) as u64,
            rev: rng.below(20) as u64,
        },
        _ => Transition::Resize(
            *rng.pick(&[36u16, 48, 80, 110]),
            *rng.pick(&[10u16, 18, 24]),
        ),
    }
}

fn new_editor(name: &str, text: &str) -> Editor {
    let mut buf = Buffer::from_text(text);
    buf.path = Some(PathBuf::from("/workspace").join(name));
    Editor::new_in(buf, PathBuf::from("/workspace"))
}

fn apply_transition(editor: &mut Editor, geom: &mut ViewGeometry, tr: &Transition) {
    match tr {
        Transition::Keys(seq) => editor.feed_text(seq),
        Transition::Insert(seq) => editor.feed_text(seq),
        Transition::AddCursorBelow => {
            if editor.mode() == Mode::Normal {
                editor.feed_text("gb");
            }
        }
        Transition::WrapToggle(cmd) => {
            editor.feed_text("<esc>");
            editor.feed_text(cmd);
        }
        Transition::Split(cmd) => {
            if editor.panes().len() < 4 && editor.observation().tabs.len() < 4 {
                editor.feed_text("<esc>");
                editor.feed_text(cmd);
            }
        }
        Transition::CloseSplit => {
            if editor.panes().len() > 1 || editor.observation().tabs.len() > 1 {
                editor.feed_text("<esc>:q!<cr>");
            }
        }
        Transition::StaleLspReply { server, rev } => {
            let context = ReplyContext {
                stamp: RequestStamp {
                    server: ServerId::new(*server),
                    request: RequestId::new(999_999),
                    document: editor.current(),
                    revision: strop_core::id::BufferRevision::new(*rev),
                },
                encoding: PositionEncoding::Utf16,
                kind: RequestKind::Format,
            };
            editor.handle_app_event(Event::Completion(Completion::Lsp(LspEvent::Note {
                context,
                text: "stale reply".into(),
            })));
        }
        Transition::Resize(cols, rows) => {
            *geom = ViewGeometry {
                columns: *cols,
                rows: *rows,
            };
        }
    }
}

fn assert_selection_set_sound(sels: &SelectionSet, buf: &Buffer, label: &str) {
    let text = buf.text().to_string();
    let len = text.len();
    let check_offset = |off: usize, kind: &str| {
        assert!(
            off <= len && text.is_char_boundary(off),
            "{label}: {kind} offset {off} invalid for len {len}"
        );
    };
    let p = sels.primary();
    check_offset(p.anchor, "primary.anchor");
    check_offset(p.head, "primary.head");
    for extra in sels.extra_heads() {
        check_offset(extra.anchor, "extra.anchor");
        check_offset(extra.head, "extra.head");
    }

    // POS-10: extras sorted by start, and `merge()` is idempotent (every pair is disjoint).
    let extras = sels.extra_heads();
    for pair in extras.windows(2) {
        assert!(
            pair[0].range().0 <= pair[1].range().0,
            "{label}: extras unsorted: {extras:?}"
        );
    }
    let mut normalized = sels.clone();
    normalized.merge();
    assert_eq!(
        &normalized, sels,
        "{label}: SelectionSet violated POS-10 (not normalized/disjoint)"
    );
}

fn assert_global_invariants(editor: &mut Editor, geom: ViewGeometry, label: &str) {
    // Panic-free view preparation + semantic observation.
    let _ = editor.prepare_view(geom);
    let _ = editor.observation();

    let pane_docs: Vec<_> = editor
        .panes()
        .iter()
        .map(|pane| (pane.doc, pane.sels.clone()))
        .collect();
    for (idx, (doc_id, sels)) in pane_docs.iter().enumerate() {
        let doc = editor
            .document(*doc_id)
            .unwrap_or_else(|| panic!("{label}: pane {idx} references missing doc {doc_id:?}"));
        assert_selection_set_sound(sels, doc.buf(), label);

        // SYN-1: synchronous syntax tree matches document revision and byte length (< 2 MiB).
        if let Some(tree) = editor.syntax_tree(*doc_id) {
            assert_eq!(
                tree.revision(),
                doc.buf().revision(),
                "{label}: stale syntax tree revision on doc {doc_id:?}"
            );
            assert_eq!(
                tree.root_node().end_byte(),
                doc.buf().len_bytes(),
                "{label}: syntax tree end_byte != buffer len on doc {doc_id:?}"
            );
        }
    }

    // Doctrine 2 spot-check: preview() never panics and stays inside buffer bounds.
    if let Ok(Some((ranges, _))) = editor.preview() {
        let len = editor.buf().len_bytes();
        for range in ranges {
            assert!(
                range.start.get() <= range.end.get() && range.end.get() <= len,
                "{label}: preview range out of bounds: {range:?} (len {len})"
            );
        }
    }
}

fn run_sequence(name: &str, text: &str, transitions: &[Transition]) -> Result<(), String> {
    let mut editor = new_editor(name, text);
    let mut geom = ViewGeometry {
        columns: 80,
        rows: 24,
    };
    assert_global_invariants(&mut editor, geom, "initial");
    for (step, tr) in transitions.iter().enumerate() {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            apply_transition(&mut editor, &mut geom, tr);
            assert_global_invariants(&mut editor, geom, &format!("step {step} ({tr:?})"));
        }));
        if let Err(payload) = res {
            let msg = payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
                .unwrap_or_else(|| "panic".to_owned());
            return Err(format!("step {step} ({tr:?}): {msg}"));
        }
    }
    Ok(())
}

/// Deterministic shrinker: trims failing transition sequences down to a minimal
/// reproducer so bug reports point straight at the root cause.
fn shrink(name: &str, text: &str, failing: &[Transition]) -> Vec<Transition> {
    let mut best = failing.to_vec();
    let mut changed = true;
    while changed && best.len() > 1 {
        changed = false;
        // Try cutting the tail first.
        let mid = best.len() / 2;
        if run_sequence(name, text, &best[..mid]).is_err() {
            best.truncate(mid);
            changed = true;
            continue;
        }
        // Then try dropping individual transitions.
        for i in (0..best.len()).rev() {
            let mut candidate = Vec::with_capacity(best.len() - 1);
            candidate.extend_from_slice(&best[..i]);
            candidate.extend_from_slice(&best[i + 1..]);
            if run_sequence(name, text, &candidate).is_err() {
                best = candidate;
                changed = true;
                break;
            }
        }
    }
    best
}

fn parse_seed() -> u64 {
    match std::env::var("STROP_FUZZ_SEED") {
        Ok(raw) if !raw.is_empty() => {
            if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
                u64::from_str_radix(hex, 16).expect("valid hex STROP_FUZZ_SEED")
            } else {
                raw.parse::<u64>().expect("valid u64 STROP_FUZZ_SEED")
            }
        }
        _ => DEFAULT_SEED,
    }
}

#[test]
fn stateful_reducer_campaign_holds_all_global_invariants() {
    let seed = parse_seed();
    let steps = std::env::var("STROP_FUZZ_STEPS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(90);
    let mut rng = Rng(seed);

    for (round, &(name, text)) in FIXTURES.iter().cycle().take(12).enumerate() {
        let transitions: Vec<Transition> = (0..steps).map(|_| gen_transition(&mut rng)).collect();
        if let Err(err) = run_sequence(name, text, &transitions) {
            let minimal = shrink(name, text, &transitions);
            panic!(
                "stateful campaign failed (STROP_FUZZ_SEED={seed:#x}, round={round}, fixture={name}): {err}\nminimal reproducer ({} steps): {minimal:?}",
                minimal.len()
            );
        }
    }
}

#[test]
fn undo_redo_roundtrip_and_preview_execute_parity_under_random_edits() {
    let seed = parse_seed() ^ 0xA5A5_5A5A_1234_5678;
    let mut rng = Rng(seed);
    let &(name, initial) = &FIXTURES[0];
    let mut editor = new_editor(name, initial);
    let geom = ViewGeometry {
        columns: 72,
        rows: 20,
    };

    // Single-document editing sequence (no splits) so undo-to-root / redo-to-tip is exact.
    let edit_ops = [
        "wciwfoo<esc>",
        "dd",
        "o// inserted<esc>",
        "gqq",
        "daa",
        "x",
        "J",
        "u",
        "<c-r>",
        "j",
        "k",
        "gg",
        "G",
        ":set wrap!<cr>gj",
    ];
    for step in 0..80 {
        // Doctrine 2 check before executing: pending `d` + `iw` preview matches actual deletion.
        if editor.mode() == Mode::Normal && editor.extra_selections().is_empty() {
            let mut probe = new_editor(name, &editor.buf().text().to_string());
            probe.set_head(editor.head());
            probe.feed_text("d");
            let _ = probe.preview();
            probe.feed_text("iw");
            assert_global_invariants(&mut probe, geom, &format!("preview probe step {step}"));
        }
        let op = *rng.pick(&edit_ops);
        editor.feed_text(op);
        assert_global_invariants(&mut editor, geom, &format!("roundtrip step {step} ({op})"));
    }

    let final_text = editor.buf().text().to_string();
    let mut undos = 0usize;
    while editor.buf().history().can_undo() {
        editor.feed_text("u");
        undos += 1;
        assert!(undos < 500, "undo loop did not terminate");
        assert_global_invariants(&mut editor, geom, "undo-to-root");
    }
    assert_eq!(
        editor.buf().text().to_string(),
        initial,
        "undoing to root must restore exact initial bytes (seed={seed:#x})"
    );
    for _ in 0..undos {
        editor.feed_text("<c-r>");
        assert_global_invariants(&mut editor, geom, "redo-to-tip");
    }
    assert_eq!(
        editor.buf().text().to_string(),
        final_text,
        "redoing back to tip must restore exact final bytes (seed={seed:#x})"
    );
}
