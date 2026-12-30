//! Keystrokes → commands. Incremental: `parse` is called on every
//! pending-key change and answers Incomplete / Invalid / Complete.

use crate::types::*;

/// Digits at `*i` as a count; 0 means none. A count never starts with
/// `0` — that is the line-start motion.
fn count_at(bytes: &[u8], i: &mut usize) -> usize {
    let mut count = 0usize;
    if bytes.get(*i).is_some_and(|&b| b != b'0') {
        while *i < bytes.len() && bytes[*i].is_ascii_digit() {
            count = count
                .saturating_mul(10)
                .saturating_add((bytes[*i] - b'0') as usize);
            *i += 1;
        }
    }
    count
}

/// A target read so far.
enum Form {
    Incomplete,
    Invalid,
    Refused(crate::QueryError),
    Complete(Target),
}

/// A surround pair key to wrap with: the table's, or any other
/// punctuation, which wraps with itself.
fn wrap_pair(key: char) -> bool {
    crate::tables::pair(key).is_some() || key.is_ascii_punctuation()
}

/// A surround pair key to find around the cursor: the table's, or `m`,
/// the nearest pair of any kind.
fn find_pair(key: char) -> bool {
    key == 'm' || crate::tables::pair(key).is_some()
}

/// The keys after `m`: `d` + pair, `r` + pair + pair, `s` + motion + pair,
/// `ss` + pair.
fn match_form(tail: &str) -> Form {
    let mut chars = tail.chars();
    let Some(verb) = chars.next() else {
        return Form::Incomplete;
    };
    let mut keys = chars.as_str().chars();
    let (first, second, third) = (keys.next(), keys.next(), keys.next());
    match verb {
        'd' => match (first, second) {
            (None, _) => Form::Incomplete,
            (Some(key), None) if find_pair(key) => Form::Complete(Target::SurroundDelete(key)),
            _ => Form::Invalid,
        },
        'r' => match (first, second, third) {
            (None, _, _) => Form::Incomplete,
            (Some(from), _, _) if !find_pair(from) => Form::Invalid,
            (Some(_), None, _) => Form::Incomplete,
            (Some(from), Some(to), None) if wrap_pair(to) => {
                Form::Complete(Target::SurroundChange { from, to })
            }
            _ => Form::Invalid,
        },
        's' => surround_add(&tail[1..]),
        _ => Form::Invalid,
    }
}

/// `ms` then a motion and a pair, or `s` (the line) and a pair. A key
/// that can never be a pair, after a complete motion, is refused at once.
fn surround_add(tail: &str) -> Form {
    let as_motion = |keys: &str| parse(&format!("y{keys}"));
    if tail.is_empty() || tail == "s" || matches!(as_motion(tail), Parse::Complete(_)) {
        return Form::Incomplete;
    }
    let Some(ch) = tail.chars().next_back() else {
        return Form::Incomplete;
    };
    let motion = &tail[..tail.len() - ch.len_utf8()];
    let inner = if motion == "s" {
        Some(Target::Linewise)
    } else if let Parse::Complete(command) = as_motion(motion) {
        Some(command.target)
    } else {
        None
    };
    match inner {
        Some(inner) if wrap_pair(ch) => Form::Complete(Target::SurroundAdd {
            ch,
            inner: Box::new(inner),
        }),
        Some(_) => Form::Invalid,
        None => match as_motion(tail) {
            Parse::Incomplete => Form::Incomplete,
            Parse::Invalid | Parse::QueryError(_) | Parse::Complete(_) => Form::Invalid,
        },
    }
}

/// Which pair a surround waits for: one to find around the cursor (`md`,
/// `mr`: the table's pairs and `m`, the nearest), or one to wrap with
/// (`ms`, `mr(`: the table's pairs and any other punctuation).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairSlot {
    Find,
    Wrap,
}

/// Whether the keys typed after the trie wait for a surround pair, and
/// which (the pair card's question): `md`, `mr`, `mr(`, `ms` + a motion,
/// `mss`.
pub fn expects_pair(keys: &str) -> Option<PairSlot> {
    let tail = keys.strip_prefix('m')?;
    let mut chars = tail.chars();
    let verb = chars.next();
    let rest = chars.as_str();
    match verb {
        Some('d') if rest.is_empty() => Some(PairSlot::Find),
        Some('r') => {
            let mut from = rest.chars();
            match (from.next(), from.next()) {
                (None, _) => Some(PairSlot::Find),
                (Some(key), None) if find_pair(key) => Some(PairSlot::Wrap),
                _ => None,
            }
        }
        Some('s')
            if !rest.is_empty()
                && (rest == "s" || matches!(parse(&format!("y{rest}")), Parse::Complete(_))) =>
        {
            Some(PairSlot::Wrap)
        }
        _ => None,
    }
}

/// The motions that are fixed key sequences. `None` for a sequence that
/// is not a motion; `Some(None)` for a prefix of one.
fn fixed_motion(keys: &[u8]) -> Option<Option<Motion>> {
    let window = |which| Motion::Window { which, line: None };
    Some(Some(match keys {
        b"h" => Motion::Left,
        b"j" => Motion::Down {
            column: None,
            layout: Default::default(),
        },
        b"k" => Motion::Up {
            column: None,
            layout: Default::default(),
        },
        b"l" => Motion::Right,
        b"w" => Motion::WordForward,
        b"b" => Motion::WordBackward,
        b"e" => Motion::WordEnd,
        b"W" => Motion::BigWordForward,
        b"B" => Motion::BigWordBackward,
        b"E" => Motion::BigWordEnd,
        b"%" => Motion::MatchPair,
        b"0" => Motion::LineStart,
        b"g0" => Motion::ScreenLineStart {
            layout: Default::default(),
        },
        b"^" => Motion::FirstNonBlank,
        b"g^" => Motion::ScreenFirstNonBlank {
            layout: Default::default(),
        },
        b"_" => Motion::Underscore,
        b"$" => Motion::LineEnd,
        b"g$" => Motion::ScreenLineEnd {
            layout: Default::default(),
        },
        b"g_" => Motion::LastNonBlank,
        b"|" => Motion::Column {
            layout: Default::default(),
        },
        b"gg" => Motion::FirstLine,
        b"G" => Motion::LastLine,
        b"ge" => Motion::WordEndBackward,
        b"gE" => Motion::BigWordEndBackward,
        b"gj" => Motion::ScreenDown {
            column: None,
            layout: Default::default(),
        },
        b"gk" => Motion::ScreenUp {
            column: None,
            layout: Default::default(),
        },
        b"-" => Motion::LineUp,
        b"+" | b"\r" => Motion::LineDown,
        b"{" => Motion::ParagraphBackward,
        b"}" => Motion::ParagraphForward,
        b"(" => Motion::SentenceBackward,
        b")" => Motion::SentenceForward,
        b"[(" => Motion::UnmatchedOpen('('),
        b"[{" => Motion::UnmatchedOpen('{'),
        b"])" => Motion::UnmatchedClose('('),
        b"]}" => Motion::UnmatchedClose('{'),
        b"]m" => Motion::FunctionStart { backward: false },
        b"[m" => Motion::FunctionStart { backward: true },
        b"]M" => Motion::FunctionEnd { backward: false },
        b"[M" => Motion::FunctionEnd { backward: true },
        b"H" => window(WindowLine::Top),
        b"M" => window(WindowLine::Middle),
        b"L" => window(WindowLine::Bottom),
        b";" => Motion::RepeatFind { reverse: false },
        b"," => Motion::RepeatFind { reverse: true },
        b"n" => Motion::RepeatSearch { reverse: false },
        b"N" => Motion::RepeatSearch { reverse: true },
        b"g" | b"[" | b"]" => return Some(None),
        _ => return None,
    }))
}

/// The operator and counts in front of a target.
struct Operator {
    op: Option<Op>,
    force: Option<Force>,
    count: Option<usize>,
}

/// `[count] [operator] [count] [v|V|ctrl-v]` from `*i` on.
fn operator_at(keys: &str, i: &mut usize) -> Operator {
    let bytes = keys.as_bytes();
    let count1 = count_at(bytes, i);
    // Two-key operators first: `gU` must not read as a `g` motion prefix.
    let op = [2usize, 1].iter().find_map(|&len| {
        let op = Op::from_keys(keys.get(*i..*i + len)?)?;
        *i += len;
        Some(op)
    });
    let mut count2 = count_at(bytes, i);
    let mut force = None;
    if op.is_some() {
        force = match bytes.get(*i) {
            Some(b'v') => Some(Force::Charwise),
            Some(b'V') => Some(Force::Linewise),
            Some(0x16) => Some(Force::Blockwise),
            _ => None,
        };
        if force.is_some() {
            *i += 1;
            let count3 = count_at(bytes, i);
            if count3 > 0 {
                count2 = count2.max(1).saturating_mul(count3);
            }
        }
    }
    // 0 is "no digits" (parse-level); the typed Option distinguishes
    // bare G from 1G (0016)
    let count = if count1 == 0 && count2 == 0 {
        None
    } else {
        Some(count1.max(1).saturating_mul(count2.max(1)))
    };
    Operator { op, force, count }
}

/// A doubled operator, which takes whole lines: dd / yy / cc / >> /
/// g?? / gUU / gUgU.
fn doubles(op: Option<Op>, rest: &str) -> bool {
    op.is_some_and(|op| {
        let key = op.key();
        rest == key || (key.len() == 2 && rest == &key[1..])
    })
}

/// The one character a two-key target takes after its first key.
fn argument(rest: &str) -> Result<char, Form> {
    let mut chars = rest.chars().skip(1);
    match (chars.next(), chars.next()) {
        (None, _) => Err(Form::Incomplete),
        (Some(ch), None) => Ok(ch),
        (Some(_), Some(_)) => Err(Form::Invalid),
    }
}

/// `i` / `a` + an object key.
fn text_object(rest: &str) -> Form {
    let mut chars = rest.chars();
    let inner = chars.next() == Some('i');
    let Some(key) = chars.next() else {
        return Form::Incomplete;
    };
    let Some(obj) = crate::tables::object(key) else {
        return Form::Invalid;
    };
    if chars.next().is_some() {
        return Form::Invalid;
    }
    Form::Complete(Target::Object { inner, obj })
}

/// `/pat⏎` forward, `?pat⏎` backward; `tail` follows the slash.
fn search(backward: bool, tail: &[u8]) -> Form {
    let Some(end) = tail.iter().position(|&b| b == b'\r') else {
        return Form::Incomplete;
    };
    if end != tail.len() - 1 {
        return Form::Invalid;
    }
    let pat = String::from_utf8_lossy(&tail[..end]).into_owned();
    if pat.is_empty() {
        return Form::Invalid;
    }
    match crate::CompiledQuery::compile(&pat, false) {
        Err(error) => Form::Refused(error),
        Ok(query) => Form::Complete(Target::Motion(if backward {
            Motion::SearchBackward(query)
        } else {
            Motion::Search(query)
        })),
    }
}

/// `f` `F` `t` `T` + a character, `'` `` ` `` + a mark.
fn argument_motion(key: u8, rest: &str) -> Form {
    let ch = match argument(rest) {
        Ok(ch) => ch,
        Err(form) => return form,
    };
    Form::Complete(Target::Motion(match key {
        b'\'' | b'`' => Motion::Mark {
            name: ch,
            exact: key == b'`',
            at: None,
        },
        key => Motion::FindChar {
            ch,
            till: matches!(key, b't' | b'T'),
            backward: matches!(key, b'F' | b'T'),
        },
    }))
}

/// What the keys after the operator and counts name.
fn target(rest: &str, op: Option<Op>, force: Option<Force>) -> Form {
    match rest.as_bytes() {
        [] => Form::Incomplete,
        // The match prefix (pending-key cards RFC §1): md / mr / ms.
        [b'm', ..] if op.is_none() && force.is_none() => match_form(&rest[1..]),
        _ if doubles(op, rest) => Form::Complete(Target::Linewise),
        [b'i' | b'a', ..] => text_object(rest),
        [slash @ (b'/' | b'?'), tail @ ..] => search(*slash == b'?', tail),
        [key @ (b'f' | b'F' | b't' | b'T' | b'\'' | b'`'), ..] => argument_motion(*key, rest),
        keys @ (b"gn" | b"gN") => Form::Complete(Target::Match {
            backward: keys == b"gN",
            query: None,
        }),
        keys => match fixed_motion(keys) {
            Some(Some(motion)) => Form::Complete(Target::Motion(motion)),
            Some(None) => Form::Incomplete,
            None => Form::Invalid,
        },
    }
}

/// Parse accumulated pending keys: `["x] [count] [operator] [count]
/// [v|V|ctrl-v] target`.
pub fn parse(keys: &str) -> Parse {
    let bytes = keys.as_bytes();
    // Named register prefix: "a …
    let (register, mut i) = match (bytes.first(), bytes.get(1)) {
        (Some(&b'"'), None) => return Parse::Incomplete,
        // letters and digits, `+` `*` (the clipboard) and vim's special
        // registers
        (Some(&b'"'), Some(&r)) if r.is_ascii_alphanumeric() || b"+*-_./:%#\"".contains(&r) => {
            (Some(r as char), 2)
        }
        (Some(&b'"'), Some(_)) => return Parse::Invalid,
        _ => (None, 0),
    };
    let Operator { op, force, count } = operator_at(keys, &mut i);
    // dynamic args (delimiters, find-chars) decode from the string, not
    // the bytes — counts/ops above are pure ASCII so i is a boundary
    match target(&keys[i..], op, force) {
        Form::Incomplete => Parse::Incomplete,
        Form::Invalid => Parse::Invalid,
        Form::Refused(error) => Parse::QueryError(error),
        Form::Complete(target) => Parse::Complete(Command {
            op,
            register,
            count,
            target,
            force,
            keys: keys.into(),
        }),
    }
}

#[cfg(test)]
mod tests;
