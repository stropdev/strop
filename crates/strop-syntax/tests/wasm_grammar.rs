//! Contract tests for the static-musl pure-Rust Wasm grammar host
//! (`#1182`, `docs/specs/wasm-grammars.md`, invariant `WASM-1`).

use std::path::Path;

use strop_syntax::wasm::{
    WasmGrammarError, WasmGrammarHost, WasmGrammarRegistry, WasmGrammarSpec,
    WASM_MEMORY_LIMIT_BYTES,
};
use strop_syntax::Class;

/// WASM-1: valid sandboxed Wasm grammar reads input via `strop::read_source`
/// and emits typed highlight spans via `strop::emit_span`.
#[test]
fn valid_wasm_grammar_highlights_keywords_and_comments() {
    // Minimal grammar: scans input in memory starting at offset 0.
    // Highlights lines starting with `#` as Comment (class 6) and the prefix
    // `let` at offset 0..3 as Keyword (class 0).
    let wasm = wat::parse_str(
        r#"
        (module
          (import "strop" "read_source" (func $read (param i32 i32 i32) (result i32)))
          (import "strop" "emit_span" (func $emit (param i32 i32 i32)))
          (memory (export "memory") 1 4)
          (func (export "strop_highlight") (param $len i32) (result i32)
            (local $n i32)
            (local.set $n (call $read (i32.const 0) (i32.const 0) (local.get $len)))
            ;; If first byte is '#' (35), emit entire buffer as Comment (6).
            (if (i32.and (i32.gt_u (local.get $n) (i32.const 0))
                         (i32.eq (i32.load8_u (i32.const 0)) (i32.const 35)))
              (then
                (call $emit (i32.const 0) (local.get $n) (i32.const 6))
                (return (i32.const 0))
              )
            )
            ;; Otherwise if len >= 3 and bytes are "let", emit 0..3 as Keyword (0).
            (if (i32.ge_u (local.get $n) (i32.const 3))
              (then
                (if (i32.and
                      (i32.eq (i32.load8_u (i32.const 0)) (i32.const 108))
                      (i32.and
                        (i32.eq (i32.load8_u (i32.const 1)) (i32.const 101))
                        (i32.eq (i32.load8_u (i32.const 2)) (i32.const 116))))
                  (then
                    (call $emit (i32.const 0) (i32.const 3) (i32.const 0))
                  )
                )
              )
            )
            (i32.const 0)
          )
        )
        "#,
    )
    .unwrap();

    let mut registry = WasmGrammarRegistry::new();
    registry
        .register(&WasmGrammarSpec {
            language: "nix".into(),
            wasm_bytes: wasm,
            highlights_query: Some("(comment) @comment".into()),
            textobjects_query: None,
            indents_query: None,
        })
        .unwrap();

    let host = registry.get("nix").unwrap();
    assert_eq!(host.highlights_query(), Some("(comment) @comment"));

    let spans = host.highlight("let x = 1;").unwrap();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].start, 0);
    assert_eq!(spans[0].end, 3);
    assert_eq!(spans[0].class, Class::Keyword);

    let comment_spans = host.highlight("# nix comment").unwrap();
    assert_eq!(comment_spans.len(), 1);
    assert_eq!(comment_spans[0].start, 0);
    assert_eq!(comment_spans[0].end, 13);
    assert_eq!(comment_spans[0].class, Class::Comment);
}

/// WASM-1: infinite-loop `.wasm` module traps deterministically at the fuel
/// bound without hanging, and `highlight_or_plain` degrades cleanly to plain text.
#[test]
fn infinite_loop_wasm_traps_at_fuel_cap_and_degrades_to_plain_text() {
    let wasm = wat::parse_str(
        r#"
        (module
          (memory (export "memory") 1)
          (func (export "strop_highlight") (param i32) (result i32)
            (loop $forever
              (br $forever)
            )
            (i32.const 0)
          )
        )
        "#,
    )
    .unwrap();

    let host = WasmGrammarHost::compile_with_fuel(&wasm, 10_000).unwrap();
    let err = host.highlight("anything").unwrap_err();
    assert_eq!(err, WasmGrammarError::OutOfFuel);
    assert!(host.highlight_or_plain("anything").is_empty());
}

/// WASM-1: linear memory cap (16 MiB = 256 pages) refuses both statically
/// oversized modules AND runtime `memory.grow` past 16 MiB.
#[test]
fn memory_cap_refuses_static_and_dynamic_allocation_above_16_mib() {
    // 257 pages = 16 MiB + 64 KiB -> refused at compile time.
    let static_oversized = wat::parse_str(
        r#"
        (module
          (memory (export "memory") 257)
          (func (export "strop_highlight") (param i32) (result i32)
            (i32.const 0)
          )
        )
        "#,
    )
    .unwrap();
    let err = WasmGrammarHost::compile(&static_oversized).unwrap_err();
    assert!(matches!(
        err,
        WasmGrammarError::MemoryLimitExceeded { requested_bytes }
            if requested_bytes > WASM_MEMORY_LIMIT_BYTES
    ));

    // Starts at 1 page, tries to grow by 300 pages (> 16 MiB) -> memory.grow returns -1.
    let dynamic_grow = wat::parse_str(
        r#"
        (module
          (memory (export "memory") 1)
          (func (export "strop_highlight") (param i32) (result i32)
            (if (i32.eq (memory.grow (i32.const 300)) (i32.const -1))
              (then (return (i32.const 42)))
            )
            (i32.const 0)
          )
        )
        "#,
    )
    .unwrap();
    let host = WasmGrammarHost::compile(&dynamic_grow).unwrap();
    assert_eq!(
        host.highlight("input").unwrap_err(),
        WasmGrammarError::GuestError(42)
    );
    assert!(host.highlight_or_plain("input").is_empty());
}

/// WASM-1: zero ambient authority — any WASI or host I/O import is refused at
/// compile time.
#[test]
fn wasi_and_host_io_imports_are_refused() {
    let wasi_module = wat::parse_str(
        r#"
        (module
          (import "wasi_snapshot_preview1" "fd_write"
            (func $fd_write (param i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (func (export "strop_highlight") (param i32) (result i32)
            (i32.const 0)
          )
        )
        "#,
    )
    .unwrap();
    assert_eq!(
        WasmGrammarHost::compile(&wasi_module).unwrap_err(),
        WasmGrammarError::ForbiddenImport {
            module: "wasi_snapshot_preview1".into(),
            name: "fd_write".into(),
        }
    );
}

/// WASM-1: malformed bytecode and guest `unreachable` traps never panic and
/// degrade cleanly to plain text.
#[test]
fn malformed_bytes_and_traps_degrade_cleanly() {
    assert!(matches!(
        WasmGrammarHost::compile(b"not valid wasm bytes"),
        Err(WasmGrammarError::InvalidModule(_))
    ));

    let trapping = wat::parse_str(
        r#"
        (module
          (memory (export "memory") 1)
          (func (export "strop_highlight") (param i32) (result i32)
            (unreachable)
          )
        )
        "#,
    )
    .unwrap();
    let host = WasmGrammarHost::compile(&trapping).unwrap();
    assert!(matches!(
        host.highlight("code"),
        Err(WasmGrammarError::Trap(_))
    ));
    assert!(host.highlight_or_plain("code").is_empty());

    let paths = WasmGrammarHost::expected_paths(Path::new("/home/u/.config/strop"), "zig");
    assert_eq!(
        paths.grammar,
        Path::new("/home/u/.config/strop/grammars/zig.wasm")
    );
    assert_eq!(
        paths.highlights_query,
        Path::new("/home/u/.config/strop/queries/zig/highlights.scm")
    );
}
