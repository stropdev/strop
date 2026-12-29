//! The `:s` family's command line: which delimiters are real, what the flags
//! mean, how a count moves the range, and what `:&`, `:&&` and `:~` repeat.
use super::parse::{parse_substitute, remember_substitute, Form};
use super::*;
use crate::editor::{ex::range::compile_pattern, LastSearch};

fn editor() -> Editor {
    let text: String = (0..10).map(|n| format!("line {n}\n")).collect();
    Editor::new(Buffer::from_text(&text))
}

fn parse(editor: &Editor, arg: &str) -> Result<SubstituteSpec, SubstituteError> {
    parse_substitute(editor, Form::Substitute, None, 4, arg)
}

fn flags_of(arg: &str) -> Result<Flags, SubstituteError> {
    parse(&editor(), arg).map(|spec| spec.flags)
}

fn message(result: Result<SubstituteSpec, SubstituteError>) -> String {
    match result {
        Ok(_) => panic!("expected an error"),
        Err(error) => error.message().to_owned(),
    }
}

fn remembering(pattern: &str, replacement: &str, flags: Flags) -> Editor {
    let mut e = editor();
    e.cmdline.ex.last_substitute = Some(LastSubstitute {
        pattern: ExPattern::Vim(pattern.into()),
        replacement: replacement.into(),
        flags,
    });
    e
}

fn searching(e: &mut Editor, pattern: &str) {
    e.editing.repeat.last_search = Some(LastSearch {
        query: compile_pattern(pattern, None).unwrap(),
        backward: false,
    });
}

#[test]
fn the_names_of_the_family() {
    assert_eq!(Form::of("substitute"), Some(Form::Substitute));
    assert_eq!(Form::of("&"), Some(Form::Again));
    assert_eq!(Form::of("~"), Some(Form::Tilde));
    assert_eq!(Form::of("s"), None);
    assert_eq!(Form::of("print"), None);
    assert_eq!(Form::of(""), None);
}

#[test]
fn a_delimiter_is_punctuation_that_is_not_a_command_separator_or_an_escape() {
    for delimiter in ['/', '#', ',', ';', '!', '@', '%', '§'] {
        let arg = format!("{d}a{d}b{d}", d = delimiter);
        let spec =
            parse(&editor(), &arg).unwrap_or_else(|e| panic!("{delimiter}: {}", e.message()));
        assert_eq!(
            (spec.pattern.as_str(), spec.replacement.as_str()),
            ("a", "b"),
            "{delimiter}"
        );
    }
    // letters are refused outright; digits, spaces, `\`, `"` and `|` are not delimiters
    for delimiter in ['x', 'q', 'Z'] {
        let arg = format!("{d}a{d}b{d}", d = delimiter);
        assert_eq!(
            message(parse(&editor(), &arg)),
            "invalid substitute delimiter",
            "{delimiter}"
        );
    }
    for delimiter in ['1', ' ', '\\', '"', '|'] {
        let arg = format!("{d}a{d}b{d}", d = delimiter);
        assert_eq!(
            message(parse(&editor(), &arg)),
            "no previous substitute regular expression",
            "{delimiter:?}"
        );
    }
}

#[test]
fn the_ampersand_is_the_repeat_not_a_delimiter() {
    let e = remembering("old", "new", Flags::default());
    // `&` is the keep-flags prefix of a repeat, so what follows is flags, not a pattern
    assert!(message(parse(&e, "&a&b&")).contains("trailing characters"));
    let spec = parse(&e, "&").unwrap();
    assert_eq!(
        (spec.pattern.as_str(), spec.replacement.as_str()),
        ("old", "new")
    );
}

#[test]
fn an_unterminated_pattern_or_a_dangling_escape_is_incomplete() {
    let incomplete = |arg: &str| match parse(&editor(), arg) {
        Err(SubstituteError::Incomplete(m)) => m,
        other => panic!(
            "{arg}: expected incomplete, got {:?}",
            other.map(|s| s.pattern)
        ),
    };
    assert!(incomplete("/abc").contains("delimiter after the pattern"));
    assert!(incomplete("/abc/def\\").contains("unfinished escape"));
    assert!(incomplete("/abc/def\\\\\\").contains("unfinished escape"));
    assert!(
        parse(&editor(), "/abc/def\\\\").is_ok(),
        "an escaped backslash is finished"
    );
    assert!(parse(&editor(), "/abc/def\\\\\\\\").is_ok());
    assert!(
        parse(&editor(), "/abc/def").is_ok(),
        "the closing delimiter is optional"
    );
    assert!(incomplete("").contains("needs a delimiter"));
}

#[test]
fn an_empty_command_repeats_only_when_there_is_something_to_repeat() {
    assert!(matches!(
        parse(&editor(), ""),
        Err(SubstituteError::Incomplete(_))
    ));
    let e = remembering("p", "r", Flags::default());
    let spec = parse(&e, "").unwrap();
    assert_eq!(
        (spec.pattern.as_str(), spec.replacement.as_str()),
        ("p", "r")
    );
    assert_eq!(spec.range, (4, 4));
}

#[test]
fn a_flag_letter_is_a_repeat_a_stray_letter_is_a_bad_delimiter() {
    let e = remembering("p", "r", Flags::default());
    for arg in ["g", "c", "e", "i", "I", "n", "p", "l", "r"] {
        assert!(parse(&e, arg).is_ok(), "{arg}");
    }
    assert_eq!(message(parse(&e, "x")), "invalid substitute delimiter");
    assert_eq!(message(parse(&e, "w/a/b/")), "invalid substitute delimiter");
    assert_eq!(
        message(parse(&editor(), "x")),
        "invalid substitute delimiter"
    );
}

#[test]
fn each_flag_sets_its_own_field() {
    let of = |s: &str| flags_of(&format!("/a/b/{s}")).unwrap();
    assert_eq!(of(""), Flags::default());
    assert!(of("g").global && !of("g").confirm);
    assert!(of("c").confirm && !of("c").global);
    assert!(of("n").count_only && !of("n").quiet);
    assert!(of("e").quiet && !of("e").count_only);
    assert_eq!(of("i").case, Some(true));
    assert_eq!(of("I").case, Some(false));
    assert!(!of("gg").global, "g twice toggles back");
    assert!(!of("cc").confirm);
    // print flags and `r` change nothing
    assert_eq!(of("p"), Flags::default());
    assert_eq!(of("#"), Flags::default());
    assert_eq!(of("l"), Flags::default());
    assert_eq!(of("r"), Flags::default());
    assert_eq!(of("pg#lr"), of("g"));
    assert_eq!(of("gcneiI").case, Some(false));
    assert!(
        of("gcneiI").global
            && of("gcneiI").confirm
            && of("gcneiI").count_only
            && of("gcneiI").quiet
    );
}

#[test]
fn a_trailing_word_or_a_zero_count_is_refused() {
    let err = |s: &str| message(parse(&editor(), &format!("/a/b/{s}")));
    assert!(err("gx").contains("trailing characters: x"));
    assert!(err("g foo").contains("trailing characters: foo"));
    assert!(err("0").contains("positive count required"));
    assert!(err("g 0").contains("positive count required"));
}

#[test]
fn a_count_starts_at_the_last_line_of_the_range_and_stops_at_the_last_content_line() {
    let e = editor();
    let at = |range: Option<(usize, usize)>, arg: &str| {
        // zero-based lines in, one-based addresses typed
        let range = range.map(|(a, b)| LineRange {
            first: a + 1,
            last: b + 1,
        });
        parse_substitute(&e, Form::Substitute, range, 4, arg)
            .unwrap()
            .range
    };
    assert_eq!(at(None, "/a/b/"), (4, 4));
    assert_eq!(at(Some((1, 3)), "/a/b/"), (1, 3));
    assert_eq!(at(None, "/a/b/ 3"), (4, 6));
    assert_eq!(at(Some((1, 3)), "/a/b/ 3"), (3, 5));
    assert_eq!(at(Some((1, 3)), "/a/b/ 1"), (3, 3));
    assert_eq!(
        at(None, "/a/b/g 100"),
        (4, 9),
        "clamped to the last content line"
    );
    assert_eq!(at(Some((2, 8)), "/a/b/ 2"), (8, 9));
}

#[test]
fn a_range_past_the_buffer_is_refused() {
    let e = editor();
    let range = Some(LineRange { first: 3, last: 51 });
    assert!(parse_substitute(&e, Form::Substitute, range, 0, "/a/b/").is_err());
}

#[test]
fn the_pattern_may_be_empty_and_then_it_is_the_last_search() {
    let mut e = editor();
    assert_eq!(message(parse(&e, "//x/")), "no previous regular expression");
    searching(&mut e, "needle");
    let spec = parse(&e, "//x/").unwrap();
    assert_eq!(
        (spec.pattern.as_str(), spec.replacement.as_str()),
        ("needle", "x")
    );
    // a pattern with an escaped delimiter keeps the delimiter, not the escape
    let spec = parse(&e, "#a\\#b#c#").unwrap();
    assert_eq!(spec.pattern, "a#b");
}

#[test]
fn a_tilde_in_the_replacement_is_the_last_replacement() {
    let e = remembering("p", "OLD", Flags::default());
    assert_eq!(parse(&e, "/a/~x/").unwrap().replacement, "OLDx");
    assert_eq!(parse(&editor(), "/a/~x/").unwrap().replacement, "x");
}

#[test]
fn repeating_keeps_the_pattern_and_replacement_and_the_flags_only_with_an_ampersand() {
    let kept = Flags {
        global: true,
        case: Some(true),
        ..Flags::default()
    };
    let e = remembering("p", "r", kept);
    let again = |form: Form, arg: &str| parse_substitute(&e, form, None, 0, arg).unwrap();
    let plain = again(Form::Again, "");
    assert_eq!(
        (plain.pattern.as_str(), plain.replacement.as_str()),
        ("p", "r")
    );
    assert_eq!(plain.flags, Flags::default(), "`:&` forgets the flags");
    assert_eq!(again(Form::Again, "&").flags, kept, "`:&&` keeps them");
    assert_eq!(
        again(Form::Again, "&c").flags,
        Flags {
            confirm: true,
            ..kept
        }
    );
    assert!(
        again(Form::Again, " g").flags.global,
        "leading space is skipped"
    );
    assert_eq!(again(Form::Again, "&").range, (0, 0));
    // an `:s` with a delimiter and `&` inside is a full substitute again
    assert_eq!(
        message(parse_substitute(&editor(), Form::Again, None, 0, "")),
        "no previous substitute regular expression"
    );
}

#[test]
fn a_tilde_repeat_pairs_the_last_replacement_with_the_last_search() {
    let mut e = remembering("old", "new", Flags::default());
    assert_eq!(
        message(parse_substitute(&e, Form::Tilde, None, 0, "")),
        "no previous regular expression"
    );
    searching(&mut e, "fresh");
    let spec = parse_substitute(&e, Form::Tilde, None, 0, "").unwrap();
    assert_eq!(
        (spec.pattern.as_str(), spec.replacement.as_str()),
        ("fresh", "new")
    );
    let spec = parse_substitute(&e, Form::Again, None, 0, "").unwrap();
    assert_eq!(spec.pattern, "old");
}

#[test]
fn a_substitute_is_remembered_for_the_repeats() {
    let mut e = editor();
    let spec = parse(&e, "/a/b/gi").unwrap();
    assert!(e.cmdline.ex.last_substitute.is_none());
    remember_substitute(&mut e, &spec);
    let last = e.cmdline.ex.last_substitute.clone().unwrap();
    assert_eq!(
        (last.pattern.source(), last.replacement.as_str()),
        ("a", "b")
    );
    assert_eq!(last.flags, spec.flags);
    let again = parse_substitute(&e, Form::Again, None, 0, "&").unwrap();
    assert_eq!(again.flags, spec.flags);
}
