//! `KEYS-1` contract tests for `strop_grammar::user_keys` (`#80`,
//! `docs/specs/user-keys.md`, RFC
//! `2026-12-28-multifile-review-config-and-extensibility.md`).

use strop_grammar::user_keys::{
    parse_chord, parse_target, ChordMatch, CompiledUserKeys, KeyMode, KeyTarget, KeyToken,
    UserKeysConfig,
};

const KNOWN: &[&str] = &["save", "normal_mode", "goto_line_end", "find_files"];

#[test]
fn parses_chords_macros_commands_and_unbinds() {
    assert_eq!(
        parse_chord("Space w").unwrap(),
        vec![KeyToken::Space, KeyToken::Char('w')]
    );
    assert_eq!(parse_chord("C-s").unwrap(), vec![KeyToken::Ctrl('s')]);
    assert_eq!(
        parse_chord("j k").unwrap(),
        vec![KeyToken::Char('j'), KeyToken::Char('k')]
    );
    assert_eq!(parse_chord(";").unwrap(), vec![KeyToken::Char(';')]);

    assert_eq!(parse_target("none", KNOWN).unwrap(), KeyTarget::Unbind);
    assert_eq!(
        parse_target("save", KNOWN).unwrap(),
        KeyTarget::Command("save".into())
    );
    assert_eq!(
        parse_target(":w<CR>", KNOWN).unwrap(),
        KeyTarget::Macro(vec![
            KeyToken::Char(':'),
            KeyToken::Char('w'),
            KeyToken::Enter,
        ])
    );
    assert_eq!(
        parse_target("<Esc>", KNOWN).unwrap(),
        KeyTarget::Macro(vec![KeyToken::Esc])
    );
}

#[test]
fn keys_1_invalid_entries_refuse_individually_while_keeping_valid_bindings() {
    let mut cfg = UserKeysConfig::default();
    cfg.normal.insert(";".into(), ":".into());
    cfg.normal.insert("Space w".into(), ":w<CR>".into());
    cfg.normal.insert("C-s".into(), "save".into());
    cfg.normal.insert("Q".into(), "none".into());
    // Invalid entries: unknown command, malformed token, too long.
    cfg.normal.insert("x".into(), "bogus_command".into());
    cfg.normal.insert("<BadKey".into(), ":w<CR>".into());
    cfg.insert.insert("j k".into(), "<Esc>".into());
    cfg.insert.insert("a b c".into(), "<Esc>".into());

    let (compiled, warnings) = CompiledUserKeys::compile(&cfg, KNOWN);
    assert_eq!(warnings.len(), 3, "expected 3 warnings: {warnings:?}");
    assert!(
        warnings.iter().any(|w| w.contains("unknown command")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("malformed key token")),
        "{warnings:?}"
    );
    assert!(
        warnings.iter().any(|w| w.contains("at most 2 keys")),
        "{warnings:?}"
    );

    // Valid bindings survived cleanly.
    assert!(matches!(
        compiled.match_chord(KeyMode::Normal, &[KeyToken::Char(';')]),
        ChordMatch::Exact(_)
    ));
    assert!(matches!(
        compiled.match_chord(KeyMode::Normal, &[KeyToken::Space]),
        ChordMatch::Prefix
    ));
    assert!(matches!(
        compiled.match_chord(KeyMode::Normal, &[KeyToken::Space, KeyToken::Char('w')]),
        ChordMatch::Exact(_)
    ));
    assert!(compiled.is_unbound(KeyMode::Normal, &[KeyToken::Char('Q')]));
    assert!(matches!(
        compiled.match_chord(KeyMode::Insert, &[KeyToken::Char('j')]),
        ChordMatch::Prefix
    ));
    assert!(matches!(
        compiled.match_chord(KeyMode::Insert, &[KeyToken::Char('j'), KeyToken::Char('k')]),
        ChordMatch::Exact(_)
    ));

    // Pending-key card introspection sees Space children.
    let space_children = compiled.children_of(KeyMode::Normal, &[KeyToken::Space]);
    assert_eq!(space_children.len(), 1);
    assert_eq!(space_children[0].0, "w");
    assert_eq!(space_children[0].1.raw_rhs, ":w<CR>");
}
