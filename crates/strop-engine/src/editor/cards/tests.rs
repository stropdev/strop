//! Cards by contract (pending-key cards RFC §2, in the style of 0003 §5.7):
//! every key a card lists is accepted after its prefix, and every key
//! accepted after the prefix is on the card.

use std::collections::BTreeSet;

use strop_core::frontend_input::Key;
use strop_core::Buffer;

use crate::editor::cards::pending_card;
use crate::editor::input::{Action, Walker};
use crate::editor::{Editor, Mode};
use crate::keymap::lookup::{expand, per_key, sections_for};
use crate::keymap::{Handler, BINDINGS, LABEL_CELLS};

fn key(token: &str) -> Key {
    match token {
        "space" => Key::Char(' '),
        "ctrl-w" => Key::CtrlW,
        "tab" => Key::Tab,
        "enter" => Key::Enter,
        "<a>" => Key::Char('a'),
        "<c>" => Key::Char('x'),
        other => {
            let mut chars = other.chars();
            let first = chars.next().expect("a key");
            assert!(chars.next().is_none(), "one key per token: {other:?}");
            Key::Char(first)
        }
    }
}

fn text(token: &str) -> &str {
    if token == "space" {
        " "
    } else {
        token
    }
}

/// Every proper prefix of a Normal-mode sequence the trie dispatches
/// (an operator's motion text is the grammar's, not the trie's).
fn prefixes() -> BTreeSet<Vec<String>> {
    let normal = sections_for(Mode::Normal);
    let mut out = BTreeSet::new();
    for binding in BINDINGS {
        if !binding.live
            || !binding.sections.iter().any(|s| normal.contains(s))
            || matches!(
                binding.handler,
                Handler::Visual(_) | Handler::Selection(_) | Handler::Contextual
            )
        {
            continue;
        }
        for tokens in expand(binding.keys) {
            let keys = per_key(&tokens);
            // `"` selects a register: its own card, not the trie's
            if keys.first().is_some_and(|key| key == "\"") {
                continue;
            }
            for end in 1..keys.len() {
                let mut walker = Walker::new();
                for token in &keys[..end] {
                    walker.feed(key(token));
                }
                if walker.state.op.is_none() && !walker.prefix_display().is_empty() {
                    out.insert(keys[..end].to_vec());
                }
            }
        }
    }
    out
}

/// Whether the walker accepts `key` after `prefix`.
fn accepts(prefix: &[String], next: Key) -> bool {
    let mut walker = Walker::new();
    for token in prefix {
        walker.feed(key(token));
    }
    match walker.feed(next) {
        Action::Invalid(_) | Action::Unbound(_) => false,
        // a row of another surface (the folder view's `g.`) answers only
        // there; its card lists it
        Action::Row { row, .. } => row
            .sections
            .iter()
            .any(|section| sections_for(Mode::Normal).contains(section)),
        _ => true,
    }
}

fn card_for(prefix: &[String]) -> Option<crate::editor::cards::Card> {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    for token in prefix {
        e.feed(key(token));
    }
    pending_card(&e)
}

/// Every trie prefix the walker can stand on shows a card, unless any
/// character follows (`f`, `r`).
#[test]
fn every_trie_prefix_has_a_card() {
    for prefix in prefixes() {
        let any_char = {
            let hints = crate::keymap::children_of(
                &prefix.iter().map(|t| text(t)).collect::<String>(),
                Mode::Normal,
            );
            hints
                .iter()
                .filter(|hint| !matches!(hint.binding.handler, Handler::Contextual))
                .all(|hint| hint.key == "<c>")
        };
        assert_eq!(
            card_for(&prefix).is_some(),
            !any_char,
            "card for {prefix:?}"
        );
    }
}

/// Both directions for every trie card: a listed key is accepted after
/// the prefix, and an accepted key is listed.
#[test]
fn a_trie_card_lists_exactly_the_keys_that_follow() {
    let mut candidates: Vec<(String, Key)> = (0x21u8..0x7f)
        .map(|b| ((b as char).to_string(), Key::Char(b as char)))
        .collect();
    candidates.push(("space".into(), Key::Char(' ')));
    candidates.push(("tab".into(), Key::Tab));
    candidates.push(("enter".into(), Key::Enter));
    for prefix in prefixes() {
        let Some(card) = card_for(&prefix) else {
            continue;
        };
        let listed: BTreeSet<String> = card
            .rows
            .iter()
            .filter(|row| row.live)
            .map(|row| row.key.clone())
            .collect();
        // `<a>` takes any character (Vim's special marks and registers
        // too); the card names the letters
        let any = listed.contains("a-z");
        for (name, next) in &candidates {
            // ctrl-w reads Enter and Backspace as ctrl-j and ctrl-h, Vim's
            // second spelling of `j` and `h`
            if prefix == ["ctrl-w"] && *next == Key::Enter {
                continue;
            }
            // a Missing operator (`gq`) takes its motion and does nothing;
            // the compat page lists it, the card does not
            let typed = [
                prefix.concat() + name,
                format!("{} {name}", prefix.join(" ")),
            ];
            let missing = crate::keymap::missing::MISSING.iter().any(|row| {
                row.place == crate::keymap::missing::Where::Normal
                    && row
                        .keys
                        .iter()
                        .any(|keys| typed.iter().any(|t| keys.starts_with(t.as_str())))
            });
            if missing {
                continue;
            }
            let on_card = listed.contains(name)
                || any
                // a row whose key is a whole token (`:w`) starts with it
                || listed.iter().any(|row| row.chars().next() == name.chars().next() && row.len() > 1 && !row.contains(' ') && row != "a-z");
            assert_eq!(
                accepts(&prefix, *next),
                on_card,
                "{prefix:?} then {name:?}: card {listed:?}"
            );
        }
    }
}

/// Every binding names its group and action. Multi-action rows can
/// override the compact label once per expanded sequence.
#[test]
fn labels_match_their_rows() {
    for binding in BINDINGS {
        assert!(
            crate::keymap::CARD_GROUPS
                .iter()
                .any(|(group, _)| *group == binding.group),
            "{}: unknown group {:?}",
            binding.keys,
            binding.group
        );
        let keys = expand(binding.keys).len();
        assert!(
            binding.labels.is_empty() || binding.labels.len() == keys,
            "{}: {} labels for {keys} keys",
            binding.keys,
            binding.labels.len()
        );
        for label in std::iter::once(binding.card).chain(binding.labels.iter().copied()) {
            assert!(
                (1..=4).contains(&label.split_whitespace().count()),
                "{}: expected 1–4 words: {label:?}",
                binding.keys
            );
            assert!(
                unicode_width::UnicodeWidthStr::width(label) <= LABEL_CELLS,
                "{}: label {label:?} is wider than {LABEL_CELLS} cells",
                binding.keys
            );
        }
    }
}

#[test]
fn named_cards_keep_their_order_and_nested_prefixes() {
    let groups = |prefix: &str| {
        let card = card_for(&[prefix.into()]).unwrap();
        let mut names: Vec<_> = card.rows.iter().map(|r| r.group).collect();
        names.dedup();
        names
    };
    assert_eq!(groups("space"), ["Find", "Code", "Workspace"]);
    assert_eq!(groups("g"), ["Go to", "Move", "Change", "Select", "More"]);
    let space = card_for(&["space".into()]).unwrap();
    assert_eq!(
        space.rows.iter().find(|r| r.key == "w").unwrap().label,
        "window …"
    );
    let panes = card_for(&["space".into(), "w".into()]).unwrap();
    assert_eq!(panes.rows.len(), 9);
    assert!(panes.rows.iter().all(|r| r.label == "focus pane"));
}

/// No two keys on a trie card read the same: a row with several keys
/// names each one.
#[test]
fn no_two_keys_on_a_card_share_a_label() {
    let mut repeats = Vec::new();
    for prefix in prefixes() {
        let Some(card) = card_for(&prefix) else {
            continue;
        };
        let mut seen = BTreeSet::new();
        for row in &card.rows {
            // digit and letter ranges read as one row on screen
            let range = row.key.len() == 1 && row.key.chars().all(|c| c.is_ascii_digit());
            if !range && !seen.insert(row.label.clone()) {
                repeats.push(format!("{prefix:?}: {:?} repeats {:?}", row.key, row.label));
            }
        }
    }
    assert!(repeats.is_empty(), "{repeats:#?}");
}

/// Both directions for the object card: every listed key completes an
/// operator's object, and every key that does is listed.
#[test]
fn the_object_card_lists_exactly_the_objects() {
    let card = card_for(&["d".into(), "i".into()]).expect("an object card");
    assert_eq!(card.title, "inside");
    let listed: BTreeSet<char> = card
        .rows
        .iter()
        .flat_map(|row| row.key.split(' ').filter_map(|k| k.chars().next()))
        .collect();
    for b in 0x21u8..0x7f {
        let c = b as char;
        let complete = matches!(
            strop_grammar::parse(&format!("di{c}")),
            strop_grammar::Parse::Complete(_)
        );
        assert_eq!(complete, listed.contains(&c), "di{c}");
    }
}

/// An operator pending shows its card: the doubled key, the object
/// prefixes and the motions; Visual `i` shows the objects.
#[test]
fn an_operator_and_a_visual_object_prefix_have_cards() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text("d");
    let card = pending_card(&e).expect("an operator card");
    assert_eq!(card.title, "delete");
    let keys: Vec<&str> = card.rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(&keys[..3], &["d", "i", "a"]);
    e.feed_text("<esc>vi");
    assert_eq!(
        pending_card(&e).map(|card| card.title),
        Some("inside".into())
    );
}

/// `"` lists the registers that hold something, and the pending state
/// reads `"` until the name is typed (it once read `"\0`).
#[test]
fn the_register_card_lists_live_registers() {
    let mut e = Editor::new(Buffer::from_text("alpha\nbeta\n"));
    e.feed_text("\"ayyj\"byy\"");
    assert_eq!(e.walker().display(), "\"");
    let card = pending_card(&e).expect("a register card");
    let row = |name: &str| {
        card.rows
            .iter()
            .find(|row| row.key == name)
            .map(|row| row.label.clone())
    };
    assert_eq!(row("a").as_deref(), Some("alpha"));
    assert_eq!(row("b").as_deref(), Some("beta"));
    assert!(row("c").is_none());
}

#[test]
fn live_register_previews_keep_a_whole_last_grapheme() {
    let prefix = "界".repeat(23);
    let line = format!("{prefix}e\u{301}longer\nsecond");
    let mut e = Editor::new(Buffer::from_text(&line));
    e.feed_text("\"ayy\"");
    let card = pending_card(&e).unwrap();
    let value = card.rows.iter().find(|row| row.key == "a").unwrap();
    assert_eq!(value.label, format!("{prefix}e\u{301}…"));
}

/// `q` and `@` list the registers a macro can live in that hold one.
#[test]
fn the_macro_cards_list_recorded_registers() {
    let mut e = Editor::new(Buffer::from_text("x\n"));
    e.feed_text("qwlq@");
    let card = pending_card(&e).expect("a macro card");
    assert!(
        card.rows
            .iter()
            .any(|row| row.key == "w" && row.label == "l"),
        "{card:?}"
    );
}

/// Both directions for the pair card: after `md` every listed key (and
/// `m`, the nearest) completes, and every key that completes is listed;
/// after `mr(` the pairs and any other punctuation wrap.
#[test]
fn the_pair_card_lists_exactly_the_pairs() {
    let card = card_for(&["m".into(), "d".into()]).expect("a pair card");
    assert_eq!(card.title, "pair");
    let listed: BTreeSet<char> = card
        .rows
        .iter()
        .flat_map(|row| row.key.split(' ').filter_map(|k| k.chars().next()))
        .collect();
    for b in 0x21u8..0x7f {
        let c = b as char;
        let complete = matches!(
            strop_grammar::parse(&format!("md{c}")),
            strop_grammar::Parse::Complete(_)
        );
        assert_eq!(complete, listed.contains(&c), "md{c}");
    }
    let card = card_for(&["m".into(), "r".into(), "(".into()]).expect("a wrap card");
    assert!(card
        .rows
        .iter()
        .any(|row| row.label.starts_with("other punctuation")));
    for b in 0x21u8..0x7f {
        let c = b as char;
        let complete = matches!(
            strop_grammar::parse(&format!("mr({c}")),
            strop_grammar::Parse::Complete(_)
        );
        let listed = strop_grammar::pair(c).is_some() || c.is_ascii_punctuation();
        assert_eq!(complete, listed, "mr({c}");
    }
}
