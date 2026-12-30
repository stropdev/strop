//! Shared `%`/passive-overlay delimiter matching. Vim's default matchpairs
//! exclude angles, balance only the same kind, isolate balanced quoted text,
//! skip character literals from code, and require matching escape parity.
use std::ops::Range;
use strop_core::Buffer;

#[derive(Debug)]
pub struct MatchCancelled;

pub fn delimiter_pair(byte: u8) -> Option<(u8, u8)> {
    match byte {
        b'(' | b')' => Some((b'(', b')')),
        b'[' | b']' => Some((b'[', b']')),
        b'{' | b'}' => Some((b'{', b'}')),
        _ => None,
    }
}

fn escaped(line: ropey::RopeSlice<'_>, at: usize) -> bool {
    let mut before = at;
    while before > 0 && line.byte(before - 1) == b'\\' {
        before = before.saturating_sub(1);
    }
    !(at - before).is_multiple_of(2)
}

fn quotes(
    line: ropey::RopeSlice<'_>,
    cancelled: &impl Fn() -> bool,
) -> Result<Vec<Range<usize>>, MatchCancelled> {
    let mut regions = Vec::new();
    let mut opening = None;
    let mut escape = false;
    let mut character_end = 0;
    for (at, byte) in line.bytes().enumerate() {
        if at % 1024 == 0 && cancelled() {
            return Err(MatchCancelled);
        }
        if at < character_end {
            continue;
        }
        if escape {
            escape = false;
            continue;
        }
        if byte == b'\\' {
            escape = true;
            continue;
        }
        if byte == b'"' {
            if let Some(start) = opening.take() {
                regions.push(start..at + 1);
            } else {
                opening = Some(at);
            }
        } else if byte == b'\'' && opening.is_none() && at + 1 < line.len_bytes() {
            let mut chars = line.byte_slice(at + 1..).chars();
            if let Some(first) = chars.next() {
                let mut end = at + 1 + first.len_utf8();
                if first == '\\' {
                    end += chars.next().map_or(0, char::len_utf8);
                }
                if end < line.len_bytes() && line.byte(end) == b'\'' {
                    character_end = end + 1;
                    regions.push(at..character_end);
                }
            }
        }
    }
    // An unmatched quote does not hide the rest of a line in Vim's matcher.
    Ok(regions)
}

/// Where the scan of a line starts: just after the probe going forward, at
/// the probe going back; elsewhere at the line's own near end.
fn scan_start(
    forward: bool,
    on_probe_line: bool,
    probe_column: usize,
    line: ropey::RopeSlice<'_>,
) -> usize {
    match (forward, on_probe_line) {
        (true, true) => probe_column + 1,
        (true, false) => 0,
        (false, true) => probe_column,
        (false, false) => line.len_bytes(),
    }
}

/// The hunt for one delimiter's mate, line by line.
struct Hunt {
    open: u8,
    close: u8,
    forward: bool,
    probe_line: usize,
    probe_column: usize,
    /// Whether the probe is backslash-escaped; its mate must agree.
    parity: bool,
    /// The double-quoted text the probe stands in.
    scope: Option<Range<usize>>,
    /// Same-kind delimiters passed and still unmatched.
    depth: usize,
}

impl Hunt {
    /// The mate on this line, if the hunt ends here.
    fn scan(
        &mut self,
        line: ropey::RopeSlice<'_>,
        line_number: usize,
        quoted: &[Range<usize>],
        cancelled: &impl Fn() -> bool,
    ) -> Result<Option<usize>, MatchCancelled> {
        let mut column = scan_start(
            self.forward,
            line_number == self.probe_line,
            self.probe_column,
            line,
        );
        while let Some(at) = self.next_column(&mut column, line.len_bytes()) {
            if at.is_multiple_of(1024) && cancelled() {
                return Err(MatchCancelled);
            }
            let candidate = line.byte(at);
            if candidate != self.open && candidate != self.close {
                continue;
            }
            if !self.same_scope(line, line_number, quoted, at) || escaped(line, at) != self.parity {
                continue;
            }
            if candidate == if self.forward { self.open } else { self.close } {
                self.depth += 1;
            } else if self.depth == 0 {
                return Ok(Some(at));
            } else {
                self.depth -= 1;
            }
        }
        Ok(None)
    }

    /// The next column to look at in the hunt's direction, within the line.
    fn next_column(&self, column: &mut usize, len: usize) -> Option<usize> {
        if !self.forward {
            *column = column.checked_sub(1)?;
            return Some(*column);
        }
        let at = *column;
        (at < len).then(|| {
            *column = at.saturating_add(1);
            at
        })
    }

    /// Text in double quotes pairs with other quoted text on its own line
    /// (vim does not tell the strings apart); outside, with the outside.
    fn same_scope(
        &self,
        line: ropey::RopeSlice<'_>,
        line_number: usize,
        quoted: &[Range<usize>],
        column: usize,
    ) -> bool {
        let region = quoted.partition_point(|range| range.end <= column);
        let inside = quoted.get(region).filter(|range| range.contains(&column));
        match &self.scope {
            // (a bracket in a character literal has no scope)
            Some(_) => {
                line_number == self.probe_line
                    && inside.is_some_and(|range| line.byte(range.start) == b'"')
            }
            None => inside.is_none(),
        }
    }

    /// The line to scan after this one; quoted text never leaves its line.
    fn next_line(&self, line_number: usize, lines: usize) -> Option<usize> {
        if self.scope.is_some() {
            None
        } else if self.forward {
            Some(line_number.saturating_add(1)).filter(|&next| next < lines)
        } else {
            line_number.checked_sub(1)
        }
    }
}

/// Match exactly the delimiter at `from`, without `%`'s initial line search.
/// Cancellation is checked during quote classification as well as scanning.
pub fn matching_delimiter_at(
    buf: &Buffer,
    from: usize,
    cancelled: impl Fn() -> bool,
) -> Result<Option<usize>, MatchCancelled> {
    if cancelled() {
        return Err(MatchCancelled);
    }
    let Some(byte) = buf.byte_at(from) else {
        return Ok(None);
    };
    let Some((open, close)) = delimiter_pair(byte) else {
        return Ok(None);
    };
    let probe_line = buf.line_of(from);
    let probe_column = from - buf.line_start(probe_line);
    let probe_text = buf.text().line(probe_line);
    let parity = escaped(probe_text, probe_column);
    let mut probe_quotes = quotes(probe_text, &cancelled)?;
    let scope = probe_quotes
        .iter()
        .find(|range| range.contains(&probe_column))
        // vim pairs a bracket in a character literal as if it stood outside it
        .filter(|range| probe_text.byte(range.start) != b'\'')
        .cloned();
    let mut hunt = Hunt {
        open,
        close,
        forward: byte == open,
        probe_line,
        probe_column,
        parity,
        scope,
        depth: 0,
    };
    let mut line_number = probe_line;
    loop {
        let line = buf.text().line(line_number);
        let quoted = if line_number == probe_line {
            std::mem::take(&mut probe_quotes)
        } else {
            quotes(line, &cancelled)?
        };
        if let Some(column) = hunt.scan(line, line_number, &quoted, &cancelled)? {
            return Ok(Some(buf.line_start(line_number) + column));
        }
        let Some(next) = hunt.next_line(line_number, buf.len_lines()) else {
            return Ok(None);
        };
        line_number = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn polls(text: &str, from: usize) -> (usize, Option<usize>) {
        let buf = Buffer::from_text(text);
        let calls = Cell::new(0);
        let found = matching_delimiter_at(&buf, from, || {
            calls.set(calls.get() + 1);
            false
        })
        .unwrap();
        (calls.get(), found)
    }

    #[test]
    fn cancellation_is_polled_once_per_kilobyte_of_a_line() {
        // one poll up front, then one per 1024 bytes while classifying quotes and again while scanning
        let long = format!("({})", "a".repeat(3000));
        let (calls, found) = polls(&long, 0);
        assert_eq!(found, Some(3001));
        assert_eq!(calls, 6, "{calls}");
        let (calls, _) = polls("(a)", 0);
        assert_eq!(calls, 2);
    }

    #[test]
    fn a_cancelled_match_is_an_error_midway() {
        let buf = Buffer::from_text(&format!("({})", "a".repeat(3000)));
        let calls = Cell::new(0);
        let result = matching_delimiter_at(&buf, 0, || {
            calls.set(calls.get() + 1);
            calls.get() > 4
        });
        assert!(matches!(result, Err(MatchCancelled)));
    }

    #[test]
    fn a_backslash_escapes_only_in_odd_runs() {
        let at = |text: &str, from: usize| {
            matching_delimiter_at(&Buffer::from_text(text), from, || false).unwrap()
        };
        assert_eq!(at("\\(x\\)", 1), Some(4));
        assert_eq!(at("\\(x)", 1), None);
        assert_eq!(at("(x\\))y)", 0), Some(4));
        assert_eq!(at("\\\\(x)", 2), Some(4));
    }
    #[test]
    fn neovim_quote_comment_and_escape_witnesses() {
        for (text, from, expected) in [
            ("x < a >", 2, None),
            ("{ let s = \"}\"; }", 0, Some(15)),
            ("let s = \"{ x }\";", 9, Some(13)),
            ("let s = \"{\"; }", 9, None),
            ("{ let c = '}'; }", 0, Some(15)),
            ("/* { */ int x; /* } */", 3, Some(18)),
            ("{ \\} }", 0, Some(5)),
            ("\\{ x }", 1, None),
            ("{ \"unterminated }", 0, Some(16)),
        ] {
            let buffer = Buffer::from_text(text);
            assert_eq!(
                matching_delimiter_at(&buffer, from, || false).unwrap(),
                expected,
                "{text}"
            );
            if let Some(mate) = expected {
                assert_eq!(
                    matching_delimiter_at(&buffer, mate, || false).unwrap(),
                    Some(from),
                    "reverse: {text}"
                );
            }
        }
    }

    const CORPUS: &str = include_str!("../../corpora/vim-pairs.txt");

    fn unescape(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        }
        out
    }

    /// `%` from every bracket of each corpus text, against Neovim.
    #[test]
    fn matching_agrees_with_vim_from_every_bracket() {
        let mut buffer = Buffer::from_text("");
        let mut text = String::new();
        let (mut rows, mut wrong) = (0usize, Vec::new());
        for line in CORPUS.lines().filter(|l| !l.starts_with('#')) {
            if let Some(t) = line.strip_prefix("T\t") {
                text = unescape(t);
                buffer = Buffer::from_text(&text);
                continue;
            }
            let (from, vim) = line.split_once(' ').expect("offset and result");
            let from: usize = from.parse().unwrap();
            let got = matching_delimiter_at(&buffer, from, || false)
                .unwrap()
                .map_or(-1, |at| at as isize);
            rows += 1;
            let vim: isize = vim.parse().unwrap();
            if got != vim {
                wrong.push(format!("{text:?} at {from}: strop {got}, vim {vim}"));
            }
        }
        assert!(rows > 90, "corpus must load (got {rows} rows)");
        assert!(
            wrong.is_empty(),
            "{} rows differ:\n{}",
            wrong.len(),
            wrong.join("\n")
        );
    }

    #[test]
    fn a_cancelled_match_is_an_error_at_every_stage() {
        let buffer = Buffer::from_text("( \"a\" )\n(\n)\n");
        // cancelled before it starts
        assert!(matching_delimiter_at(&buffer, 0, || true).is_err());
        // cancelled only after some checks have passed
        let calls = std::cell::Cell::new(0);
        let late = || {
            calls.set(calls.get() + 1);
            calls.get() > 1
        };
        assert!(matching_delimiter_at(&buffer, 0, late).is_err());
        // a long line is checked as it is scanned
        let long = format!("({})", "x".repeat(5000));
        let buffer = Buffer::from_text(&long);
        let calls = std::cell::Cell::new(0);
        let at_the_end = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        assert!(matching_delimiter_at(&buffer, 0, at_the_end).is_err());
        assert_eq!(
            matching_delimiter_at(&buffer, 0, || false).unwrap(),
            Some(5001)
        );
        assert_eq!(
            matching_delimiter_at(&buffer, 5001, || false).unwrap(),
            Some(0)
        );
    }

    /// stropdev/strop#751: a bracket in a character literal pairs outside it
    /// (offsets checked against Neovim's `%`).
    #[test]
    fn a_bracket_in_a_character_literal_pairs_outside_it() {
        for (text, from, expected) in [
            ("'(' ( ')' )", 7, Some(4)),
            ("'\\'' ( ')'", 8, Some(5)),
            ("{ '}' }", 3, Some(0)),
            ("'(' x )", 1, Some(6)),
            ("( 'a(b' )", 4, Some(8)),
            ("( 'a)b' )", 4, Some(0)),
            ("x 'a(b' y )", 4, Some(10)),
            ("( '(' x", 3, None),
        ] {
            let buffer = Buffer::from_text(text);
            assert_eq!(
                matching_delimiter_at(&buffer, from, || false).unwrap(),
                expected,
                "{text}"
            );
        }
    }
}
