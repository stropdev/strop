//! End-to-end declarative `[keys.{normal,visual,insert}]` remapping tests
//! (`#80`, `docs/specs/user-keys.md`, invariant `KEYS-1`).

use strop_core::trace::replay::Tick;
use strop_core::Buffer;
use strop_engine::config::Config;
use strop_engine::editor::{Editor, Mode};
use strop_engine::view::ViewGeometry;

fn editor_with_keys(text: &str, configure: impl FnOnce(&mut Config)) -> Editor {
    let mut editor = Editor::new_in(
        Buffer::from_text(text),
        std::path::PathBuf::from("/workspace"),
    );
    editor
        .tape()
        .set_tick(Tick {
            monotonic_ms: 1000,
            unix_seconds: 0,
        })
        .unwrap();
    let mut cfg = Config::default();
    configure(&mut cfg);
    editor.set_config(cfg);
    editor
}

#[test]
fn keys_1_normal_remaps_noremap_unbind_and_absorber_safety() {
    let mut editor = editor_with_keys("alpha; beta\ngamma\n", |cfg| {
        cfg.keys.normal.insert(";".into(), ":".into());
        cfg.keys
            .normal
            .insert("Space w".into(), "goto_line_end".into());
        // Non-recursive noremap test: `L -> $` and `$ -> 0`; pressing `L` must go to `$`, NOT `0`!
        cfg.keys.normal.insert("L".into(), "$".into());
        cfg.keys.normal.insert("$".into(), "0".into());
        // Unbind `x`.
        cfg.keys.normal.insert("x".into(), "none".into());
    });

    // `;` opens Ex command line (`:`).
    editor.feed_text(";set wrap<cr>");
    assert!(editor.config().wrap, "`;` must remap to `:`");

    // `f;` must STILL find literal `;` (absorber not hijacked!).
    editor.feed_text("0f;");
    assert_eq!(editor.head(), 5, "`f;` must land on `;`, not open `:`");

    // Strict `noremap`: `L` runs built-in `$`, never chaining into `$ -> 0`.
    editor.feed_text("0L");
    assert_eq!(
        editor.head(),
        10,
        "`L` must jump to end of line (`noremap`)"
    );

    // `"Space w"` executes canonical command `goto_line_end`.
    editor.feed_text("0 w");
    assert_eq!(editor.head(), 10, "`Space w` must run `goto_line_end`");

    // `"none"` unbinds `x`.
    let before = editor.buf().text().to_string();
    editor.feed_text("0x");
    assert_eq!(editor.buf().text().to_string(), before);
    assert_eq!(editor.message(), "key unbound");
}

#[test]
fn keys_1_insert_chord_completes_within_150ms_and_flushes_on_mismatch_or_timeout() {
    let mut editor = editor_with_keys("hello\n", |cfg| {
        cfg.keys.insert.insert("j k".into(), "<Esc>".into());
    });

    // 1. Typing `j` then `k` within 150ms exits Insert without inserting `j`.
    editor.feed_text("i");
    assert_eq!(editor.mode(), Mode::Insert);
    editor.feed_text("j");
    assert_eq!(editor.buf().text().to_string(), "hello\n", "`j` buffered");
    editor
        .tape()
        .set_tick(Tick {
            monotonic_ms: 1050,
            unix_seconds: 0,
        })
        .unwrap();
    editor.feed_text("k");
    assert_eq!(
        editor.mode(),
        Mode::Normal,
        "`j k` within 150ms leaves Insert"
    );
    assert_eq!(editor.buf().text().to_string(), "hello\n");

    // 2. Typing `j` then `x` flushes literal `jx`.
    editor.feed_text("i");
    editor.feed_text("jx");
    assert_eq!(editor.mode(), Mode::Insert);
    assert_eq!(editor.buf().text().to_string(), "jxhello\n");

    // 3. Typing `j` and letting >= 150ms elapse flushes literal `j`.
    editor.feed_text("j");
    assert_eq!(editor.buf().text().to_string(), "jxhello\n");
    editor
        .tape()
        .set_tick(Tick {
            monotonic_ms: 1210,
            unix_seconds: 0,
        })
        .unwrap();
    editor.flush_pending_chords();
    assert_eq!(editor.buf().text().to_string(), "jxjhello\n");
}

#[test]
fn keys_1_active_bindings_reflect_in_pending_cards_and_help() {
    let mut editor = editor_with_keys("hello\n", |cfg| {
        cfg.keys.normal.insert("Space w".into(), ":w<CR>".into());
        cfg.keys.normal.insert("Space f".into(), "none".into());
        cfg.keys.insert.insert("j k".into(), "<Esc>".into());
        // Invalid entry surfaces a notice while valid entries still work.
        cfg.keys
            .normal
            .insert("Z".into(), "not_a_real_command".into());
    });
    assert!(
        editor.message().contains("unknown command"),
        "expected startup notice for invalid key binding, got {:?}",
        editor.message()
    );

    // Press Space: pending-key card includes `w` (`:w<CR>`) and omits unbound `f`.
    editor.feed_text(" ");
    editor.prepare_view(ViewGeometry {
        columns: 100,
        rows: 30,
    });
    let card = editor.pending_card().expect("Space pending-key card");
    assert!(
        card.rows
            .iter()
            .any(|r| r.key == "w" && r.label.contains(":w<CR>")),
        "expected `w` on Space card: {:?}",
        card.rows
    );
    assert!(
        !card.rows.iter().any(|r| r.key == "f"),
        "unbound `Space f` must be hidden from Space card"
    );

    // Open `:help`: custom bindings appear in `?` help.
    editor.feed_text("<esc>:help<cr>");
    let help_text = editor.buf().text().to_string();
    assert!(
        help_text.contains("space w [normal]") && help_text.contains(":w<CR>"),
        "expected `space w` in help buffer"
    );
    assert!(
        help_text.contains("j k [insert]") && help_text.contains("<Esc>"),
        "expected `j k` in help buffer"
    );
}
