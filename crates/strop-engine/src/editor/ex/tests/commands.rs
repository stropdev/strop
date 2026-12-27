//! Names, ranges and their refusals; `:normal` as a function; repeats.

use super::super::table::{lookup, COMMANDS};
use super::{editor, text};
use crate::editor::Mode;

#[test]
fn vims_abbreviations_name_their_commands() {
    for (typed, name) in [
        ("s", "substitute"),
        ("su", "substitute"),
        ("norm", "normal"),
        ("g", "global"),
        ("v", "vglobal"),
        ("d", "delete"),
        ("y", "yank"),
        ("m", "move"),
        ("t", "t"),
        ("co", "copy"),
        ("j", "join"),
        ("pu", "put"),
        ("sor", "sort"),
        ("k", "k"),
        ("ma", "mark"),
        ("delm", "delmarks"),
        ("u", "undo"),
        ("red", "redo"),
        ("b", "buffer"),
        ("bn", "bnext"),
        ("bp", "bprevious"),
        ("bN", "bNext"),
        ("bd", "bdelete"),
        ("ls", "ls"),
        ("buffers", "buffers"),
        ("files", "files"),
        ("reg", "registers"),
        ("di", "display"),
        ("marks", "marks"),
        ("w", "write"),
        ("wa", "wall"),
        ("wq", "wq"),
        ("wqa", "wqall"),
        ("xa", "xall"),
        ("x", "xit"),
        ("up", "update"),
        ("q", "quit"),
        ("qa", "qall"),
        ("e", "edit"),
        ("ene", "enew"),
        ("vne", "vnew"),
        ("on", "only"),
        ("clo", "close"),
        ("cd", "cd"),
        ("pw", "pwd"),
        ("noh", "nohlsearch"),
        ("se", "set"),
        ("sp", "split"),
        ("vs", "vsplit"),
        ("h", "help"),
        ("te", "terminal"),
        ("&", "&"),
        ("~", "~"),
        (">", ">"),
        ("!", "!"),
    ] {
        assert_eq!(lookup(typed).map(|(_, name)| name), Some(name), ":{typed}");
    }
    // shorter than Vim allows is not a command
    for typed in ["nor", "no", "de-", "sy", "apply", "p", "c"] {
        assert!(lookup(typed).is_none(), ":{typed}");
    }
}

#[test]
fn every_row_is_reached_by_its_name_and_its_shortest_form() {
    for command in COMMANDS.iter() {
        for name in command.names {
            for typed in [name.name, &name.name[..name.min]] {
                assert_eq!(
                    lookup(typed).map(|(_, found)| found),
                    Some(name.name),
                    ":{typed}"
                );
            }
        }
    }
}

#[test]
fn a_bad_range_says_so_and_changes_nothing() {
    for (keys, message) in [
        (":9d<cr>", "invalid range"),
        (":2,9d<cr>", "invalid range"),
        (":3,1d<cr>", "backwards range"),
        (":'qd<cr>", "mark not set"),
        (":'<lt>,'>d<cr>", "mark not set"),
        (":/zzz/d<cr>", "pattern not found: zzz"),
        (":2pwd<cr>", "no range allowed"),
        (":frob 3<cr>", "not an editor command: frob 3"),
        (":2,3m2<cr>", "cannot move a range of lines into itself"),
        (":m9<cr>", "invalid range"),
        (":d 0<cr>", "positive count required"),
        (":d a b<cr>", "trailing characters: b"),
    ] {
        let mut e = editor("one\ntwo\nthree\n");
        e.feed_text(keys);
        assert_eq!(e.message(), message, "{keys}");
        assert_eq!(text(&e), "one\ntwo\nthree\n", "{keys}");
        assert!(!e.buf().is_dirty(), "{keys}");
    }
}

#[test]
fn empty_addresses_and_global_keep_the_project_literal_and_case() {
    let query = strop_grammar::compile_project("a.b", r"a\.b", true).unwrap();
    let original = "start\naxb\nA.B first\nA.B last\nayb\n";
    for (keys, expected) in [
        ("://d<cr>", "start\naxb\nA.B last\nayb\n"),
        (":??d<cr>", "start\naxb\nA.B first\nayb\n"),
        (":g//d<cr>", "start\naxb\nayb\n"),
        (":v//d<cr>", "A.B first\nA.B last\n"),
        // Retyping the term is a Vim pattern, so the dot is magic.
        (":/a.b/d<cr>", "start\nA.B first\nA.B last\nayb\n"),
    ] {
        let mut e = editor(original);
        e.repeat.last_search = Some(crate::editor::LastSearch {
            query: query.clone(),
            backward: false,
        });
        e.feed_text(keys);
        assert_eq!(text(&e), expected, "{keys}");
        assert_eq!(
            e.repeat.last_search.as_ref().unwrap().query,
            query,
            "{keys}"
        );
    }
}

#[test]
fn a_readonly_buffer_refuses_the_commands_that_edit() {
    for keys in [
        ":d<cr>",
        ":s/one/x/<cr>",
        ":m$<cr>",
        ":sort!<cr>",
        ":><cr>",
        ":1!cat<cr>",
    ] {
        let mut e = editor("one\ntwo\n");
        e.feed_text(":view<cr>");
        e.feed_text(keys);
        assert_eq!(text(&e), "one\ntwo\n", "{keys}");
        assert!(!e.message().is_empty(), "{keys}");
    }
    // a yank is not an edit
    let mut e = editor("one\ntwo\n");
    e.feed_text(":view<cr>:2y<cr>");
    assert_eq!(e.register(None).text, "two\n");
}

#[test]
fn ex_normal_abandons_what_the_keys_leave_open() {
    // Insert mode, a pending operator, Visual mode, an open prompt
    for keys in ["ihi", "d", "v", ":s/one/x"] {
        let mut e = editor("one\n");
        e.ex_normal(None, keys);
        assert_eq!(e.mode, Mode::Normal, "{keys}");
        assert!(e.walker.is_ground(), "{keys}");
        assert!(!e.cmdline.is_open(), "{keys}");
    }
}

#[test]
fn global_refuses_to_nest_and_needs_a_command() {
    let mut e = editor("a\nb\n");
    e.feed_text(":g/a/g/b/d<cr>");
    assert_eq!(e.message(), "cannot do :global recursive");
    assert_eq!(text(&e), "a\nb\n");
    e.feed_text(":g/a/<cr>");
    assert_eq!(e.message(), ":g needs a command to run on the lines");
}

#[test]
fn a_range_before_a_shell_command_filters_those_lines() {
    let mut e = editor("b\na\nc\n");
    e.feed_text(":1,2!sort<cr>");
    let pipes: Vec<_> = e
        .terminals
        .shell_requests
        .values()
        .filter_map(|intent| match intent.ticket.key {
            crate::editor::ShellKey::Pipe { start, end, .. } => {
                Some((start, end, intent.command.as_str()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(pipes, vec![(0, 4, "sort")]);
}

#[test]
fn marks_set_and_deleted_from_the_command_line() {
    let mut e = editor("one\ntwo\nthree\n");
    e.feed_text(":2ka<cr>:3mark b<cr>");
    assert_eq!(e.mark_offset('a'), Some(4));
    assert_eq!(e.mark_offset('b'), Some(8));
    e.feed_text(":delm a<cr>");
    assert_eq!(e.mark_offset('a'), None);
    assert_eq!(e.mark_offset('b'), Some(8));
    e.feed_text(":delm!<cr>");
    assert_eq!(e.mark_offset('b'), None);
}

#[test]
fn unknown_ex_command_suggests_closest_command_when_close() {
    for (keys, expected) in [
        (
            ":thme<cr>",
            "not an editor command: thme — did you mean :theme?",
        ),
        (
            ":thme copper<cr>",
            "not an editor command: thme copper — did you mean :theme?",
        ),
        (
            ":wrte<cr>",
            "not an editor command: wrte — did you mean :write?",
        ),
        (
            ":quti<cr>",
            "not an editor command: quti — did you mean :quit?",
        ),
        (":xyzzy<cr>", "not an editor command: xyzzy"),
        (":frob 3<cr>", "not an editor command: frob 3"),
    ] {
        let mut e = editor("one\n");
        e.feed_text(keys);
        assert_eq!(e.message(), expected, "{keys}");
        assert!(e.message_failed(), "{keys}");
    }
}
