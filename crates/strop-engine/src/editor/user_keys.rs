//! Runtime dispatch, 150 ms insert chord buffering, and card/help introspection
//! for declarative `[keys.{normal,visual,insert}]` bindings (`#80`,
//! `docs/specs/user-keys.md`, invariant `KEYS-1`).

use std::sync::OnceLock;

use strop_core::frontend_input::Key;
use strop_grammar::user_keys::{
    parse_chord, ChordMatch, CompiledBinding, CompiledUserKeys, KeyMode, KeyTarget, KeyToken,
};

use crate::view::{Card, CardRow};

use super::{Editor, Mode};

/// Bounded 150 ms timeout for 2-key Insert chords (e.g. `"j k" = "<Esc>"`),
/// evaluated against the deterministic tape clock (`self.world.tape.now()`).
pub(crate) const INSERT_CHORD_TIMEOUT_MS: u64 = 150;

/// Canonical friendly aliases accepted on the right-hand side of `[keys.*]`.
const CANONICAL_ALIASES: &[(&str, &str)] = &[
    ("save", ":w<CR>"),
    ("quit", ":q<CR>"),
    ("normal_mode", "<Esc>"),
    ("goto_line_start", "0"),
    ("goto_line_end", "$"),
    ("goto_first_non_blank", "^"),
    ("goto_file_start", "gg"),
    ("goto_file_end", "G"),
    ("undo", "u"),
    ("redo", "<C-r>"),
    ("find_files", "<Space>f"),
    ("search_project", "<Space>/"),
    ("buffers", "<Space>b"),
    ("help", "<Space>?"),
    ("format", ":format<CR>"),
];

/// Every valid named command accepted on the RHS of `[keys.*]` (`KEYS-1`):
/// canonical friendly aliases plus every built-in `Binding::id`.
pub fn known_command_names() -> &'static [&'static str] {
    static NAMES: OnceLock<Vec<&'static str>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<&'static str> = CANONICAL_ALIASES.iter().map(|(k, _)| *k).collect();
        for b in crate::keymap::BINDINGS {
            if !b.id.is_empty() && !names.contains(&b.id) {
                names.push(b.id);
            }
        }
        names
    })
}

/// Filter out invalid entries from `keys`, returning `(field_key, reason)` pairs
/// so startup config loading reports each bad binding individually while
/// keeping every valid binding and the default keymap working (`KEYS-1`).
pub fn sanitize_config(
    keys: &mut strop_grammar::user_keys::UserKeysConfig,
) -> Vec<(String, String)> {
    let mut rejected = Vec::new();
    if keys.is_empty() {
        return rejected;
    }
    let known = known_command_names();
    let mut filter_mode =
        |mode: KeyMode, table: &mut std::collections::BTreeMap<String, String>| {
            let mut valid = std::collections::BTreeMap::new();
            for (lhs, rhs) in std::mem::take(table) {
                let chord_res = parse_chord(&lhs).and_then(|c| {
                    if mode == KeyMode::Insert && c.len() > 2 {
                        Err("insert chords support at most 2 keys".into())
                    } else {
                        Ok(c)
                    }
                });
                let target_res = strop_grammar::user_keys::parse_target(&rhs, known);
                match (chord_res, target_res) {
                    (Ok(_), Ok(_)) => {
                        valid.insert(lhs, rhs);
                    }
                    (Err(err), _) | (_, Err(err)) => {
                        rejected.push((format!("keys.{}.{lhs:?}", mode.label()), err));
                    }
                }
            }
            *table = valid;
        };
    filter_mode(KeyMode::Normal, &mut keys.normal);
    filter_mode(KeyMode::Visual, &mut keys.visual);
    filter_mode(KeyMode::Insert, &mut keys.insert);
    rejected
}

/// Runtime state for user keymaps owned by `EditingState`.
#[derive(Debug, Default)]
pub(crate) struct UserKeyRuntime {
    pub(crate) compiled: CompiledUserKeys,
    /// True while replaying a user binding's RHS so user bindings can NEVER
    /// trigger other user bindings (`noremap` by construction, `KEYS-1`).
    pub(crate) in_remap: bool,
    /// Buffered Normal/Visual prefix keys matching a user chord.
    pub(crate) pending_chord: Vec<KeyToken>,
    /// Buffered first key of a 2-key Insert chord plus its tape timestamp (ms).
    pub(crate) pending_insert: Option<(KeyToken, u64)>,
}

/// Compile `editor.world.config.keys` into `editor.editing.user_keys` and
/// return any per-entry validation warnings.
pub(crate) fn recompile(editor: &mut Editor) -> Vec<String> {
    let (compiled, warnings) =
        CompiledUserKeys::compile(&editor.world.config.keys, known_command_names());
    editor.editing.user_keys.compiled = compiled;
    editor.editing.user_keys.pending_chord.clear();
    editor.editing.user_keys.pending_insert = None;
    warnings
}

fn current_key_mode(mode: Mode) -> KeyMode {
    match mode {
        Mode::Normal => KeyMode::Normal,
        Mode::Visual | Mode::VisualLine | Mode::VisualBlock => KeyMode::Visual,
        Mode::Insert => KeyMode::Insert,
    }
}

fn resolve_command_tokens(name: &str) -> Option<Vec<KeyToken>> {
    if let Some((_, macro_str)) = CANONICAL_ALIASES.iter().find(|(k, _)| *k == name) {
        return strop_grammar::user_keys::parse_macro(macro_str).ok();
    }
    let binding = crate::keymap::BINDINGS.iter().find(|b| b.id == name)?;
    // Use the first concrete sequence of the binding's keys notation.
    let first_seq = binding.keys.split(" / ").next()?.trim();
    if first_seq.starts_with("space ") || first_seq.starts_with("ctrl-w ") {
        parse_chord(first_seq).ok()
    } else {
        let first_tok = first_seq.split_whitespace().next()?;
        parse_chord(first_tok).ok()
    }
}

fn execute_target(editor: &mut Editor, target: &KeyTarget) {
    match target {
        KeyTarget::Unbind => {
            editor.world.message = "key unbound".into();
        }
        KeyTarget::Macro(tokens) => replay_builtin(editor, tokens),
        KeyTarget::Command(name) => {
            if let Some(tokens) = resolve_command_tokens(name) {
                replay_builtin(editor, &tokens);
            }
        }
    }
}

fn replay_builtin(editor: &mut Editor, tokens: &[KeyToken]) {
    let prev = editor.editing.user_keys.in_remap;
    editor.editing.user_keys.in_remap = true;
    for tok in tokens {
        if let Some(key) = tok.to_key() {
            editor.dispatch_owned(key);
        }
    }
    editor.editing.user_keys.in_remap = prev;
}

/// Flush an expired 2-key Insert chord (`>= 150 ms` on the tape clock).
pub(crate) fn flush_expired_insert_chord(editor: &mut Editor) {
    let Some((first, started_ms)) = editor.editing.user_keys.pending_insert else {
        return;
    };
    let now_ms = editor.world.tape.now().monotonic_ms;
    if now_ms.saturating_sub(started_ms) >= INSERT_CHORD_TIMEOUT_MS {
        editor.editing.user_keys.pending_insert = None;
        replay_builtin(editor, &[first]);
    }
}

fn is_builtin_shared_prefix(tok: KeyToken) -> bool {
    matches!(
        tok,
        KeyToken::Space
            | KeyToken::Char('g')
            | KeyToken::Char('[')
            | KeyToken::Char(']')
            | KeyToken::Ctrl('w')
    )
}

/// Intercept one document-owned key against `[keys.{normal,visual,insert}]`.
/// Returns `true` when the key was consumed (buffered, remapped, or unbound).
pub(crate) fn intercept(editor: &mut Editor, key: Key) -> bool {
    if editor.editing.user_keys.in_remap || editor.editing.user_keys.compiled.is_empty() {
        return false;
    }
    if editor.world.mode == Mode::Insert {
        return intercept_insert(editor, key);
    }
    // Never hijack mid-operator, register-pending, or char-absorber (`f;`, `r;`) keys.
    if editor.editing.walker.state.op.is_some()
        || editor.editing.walker.register_pending()
        || editor.editing.walker.absorb_pending()
    {
        return false;
    }
    intercept_modal(editor, key)
}

/// Convert `Walker::prefix_display()` (e.g. `" "`, `" g"`, `"g"`, `"ctrl-w"`)
/// into `KeyToken`s so user chords like `"Space w"` match built-in prefixes.
fn parse_walker_prefix(prefix: &str) -> Option<Vec<KeyToken>> {
    if prefix.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut rest = prefix;
    if let Some(after) = rest.strip_prefix(' ') {
        out.push(KeyToken::Space);
        rest = after;
    }
    if !rest.is_empty() {
        if let Ok(tok) = strop_grammar::user_keys::parse_key_token(rest) {
            out.push(tok);
        } else {
            for ch in rest.chars() {
                out.push(if ch == ' ' {
                    KeyToken::Space
                } else {
                    KeyToken::Char(ch)
                });
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

fn intercept_modal(editor: &mut Editor, key: Key) -> bool {
    let mode = current_key_mode(editor.world.mode);
    let Some(tok) = KeyToken::from_key(key) else {
        flush_normal_prefix(editor, mode);
        return false;
    };
    if tok == KeyToken::Esc && !editor.editing.user_keys.pending_chord.is_empty() {
        editor.editing.user_keys.pending_chord.clear();
        return true;
    }

    let mut candidate = editor.editing.user_keys.pending_chord.clone();
    let walker_prefix_tokens = if candidate.is_empty() && !editor.editing.walker.is_ground() {
        parse_walker_prefix(&editor.editing.walker.prefix_display())
    } else {
        None
    };
    if let Some(ref prefix) = walker_prefix_tokens {
        candidate.extend_from_slice(prefix);
    }
    candidate.push(tok);

    match editor
        .editing
        .user_keys
        .compiled
        .match_chord(mode, &candidate)
    {
        ChordMatch::Exact(binding) => {
            let target = binding.target.clone();
            editor.editing.user_keys.pending_chord.clear();
            if walker_prefix_tokens.is_some() {
                editor.editing.walker.clear();
            }
            execute_target(editor, &target);
            true
        }
        ChordMatch::Prefix => {
            if walker_prefix_tokens.is_some()
                || (candidate.len() == 1 && is_builtin_shared_prefix(candidate[0]))
            {
                return false;
            }
            editor.editing.user_keys.pending_chord = candidate;
            true
        }
        ChordMatch::None => {
            if editor.editing.user_keys.pending_chord.is_empty() {
                return false;
            }
            flush_normal_prefix(editor, mode);
            if !intercept(editor, key) {
                replay_builtin(editor, &[tok]);
            }
            true
        }
    }
}

fn flush_normal_prefix(editor: &mut Editor, mode: KeyMode) {
    if editor.editing.user_keys.pending_chord.is_empty() {
        return;
    }
    let buffered = std::mem::take(&mut editor.editing.user_keys.pending_chord);
    if let Some(binding) = editor.editing.user_keys.compiled.exact(mode, &buffered) {
        let target = binding.target.clone();
        execute_target(editor, &target);
    } else {
        replay_builtin(editor, &buffered);
    }
}

fn intercept_insert(editor: &mut Editor, key: Key) -> bool {
    flush_expired_insert_chord(editor);

    let Some(tok) = KeyToken::from_key(key) else {
        if let Some((first, _)) = editor.editing.user_keys.pending_insert.take() {
            replay_builtin(editor, &[first]);
        }
        return false;
    };

    if let Some((first, started_ms)) = editor.editing.user_keys.pending_insert.take() {
        let elapsed = editor
            .world
            .tape
            .now()
            .monotonic_ms
            .saturating_sub(started_ms);
        if elapsed < INSERT_CHORD_TIMEOUT_MS {
            if let Some(binding) = editor
                .editing
                .user_keys
                .compiled
                .exact(KeyMode::Insert, &[first, tok])
            {
                let target = binding.target.clone();
                execute_target(editor, &target);
                return true;
            }
        }
        // Did not complete chord: flush first literally, then handle second.
        replay_builtin(editor, &[first]);
        if !intercept_insert(editor, key) {
            replay_builtin(editor, &[tok]);
        }
        return true;
    }

    match editor
        .editing
        .user_keys
        .compiled
        .match_chord(KeyMode::Insert, &[tok])
    {
        ChordMatch::Exact(binding) => {
            let target = binding.target.clone();
            execute_target(editor, &target);
            true
        }
        ChordMatch::Prefix => {
            let now_ms = editor.world.tape.now().monotonic_ms;
            editor.editing.user_keys.pending_insert = Some((tok, now_ms));
            true
        }
        ChordMatch::None => false,
    }
}

fn describe_binding(binding: &CompiledBinding) -> String {
    match &binding.target {
        KeyTarget::Unbind => "unbound".into(),
        KeyTarget::Command(name) => format!("user: {name}"),
        KeyTarget::Macro(_) => format!("user: {}", binding.raw_rhs),
    }
}

/// Pending-key card when the user is mid-way through a custom user prefix.
pub(crate) fn pending_user_card(editor: &Editor) -> Option<Card> {
    let pending = &editor.editing.user_keys.pending_chord;
    if pending.is_empty() {
        return None;
    }
    let mode = current_key_mode(editor.world.mode);
    let children = editor.editing.user_keys.compiled.children_of(mode, pending);
    if children.is_empty() {
        return None;
    }
    let title = pending
        .iter()
        .map(|t| t.display())
        .collect::<Vec<_>>()
        .join(" ");
    let rows = children
        .into_iter()
        .filter(|(_, b)| b.target != KeyTarget::Unbind)
        .map(|(k, b)| CardRow {
            key: k,
            label: describe_binding(b),
            group: "Custom",
            live: true,
        })
        .collect();
    Some(Card { title, rows })
}

/// Merge active user bindings under a built-in prefix (`Space`, `g`, etc.) into
/// its rendered pending-key card (`0003 §5.7`).
pub(crate) fn merge_card_rows(editor: &Editor, prefix: &str, rows: &mut Vec<CardRow>) {
    if editor.editing.user_keys.compiled.is_empty() {
        return;
    }
    let Some(prefix_tokens) = parse_walker_prefix(prefix) else {
        return;
    };
    let mode = current_key_mode(editor.world.mode);
    let children = editor
        .editing
        .user_keys
        .compiled
        .children_of(mode, &prefix_tokens);
    for (next_key, binding) in children {
        if binding.target == KeyTarget::Unbind {
            rows.retain(|r| r.key != next_key);
        } else if let Some(existing) = rows.iter_mut().find(|r| r.key == next_key) {
            existing.label = describe_binding(binding);
            existing.live = true;
        } else {
            let group = rows.first().map_or("Custom", |r| r.group);
            rows.push(CardRow {
                key: next_key,
                label: describe_binding(binding),
                group,
                live: true,
            });
        }
    }
}

/// Rows for `:help` listing active custom `[keys.*]` entries (`0003 §5.7`).
pub(crate) fn help_rows(editor: &Editor) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    for mode in [KeyMode::Normal, KeyMode::Visual, KeyMode::Insert] {
        for binding in editor.editing.user_keys.compiled.bindings(mode) {
            let lhs = format!("{} [{}]", binding.chord_display(), mode.label());
            let desc = describe_binding(binding);
            rows.push((lhs, desc));
        }
    }
    rows
}
