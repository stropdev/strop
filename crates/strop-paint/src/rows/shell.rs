//! Navigable `path:line[:col]` link detection and elapsed-time formatting for
//! real-buffer `[Shell Output]` panes (#1193). Both `strop-view` (for
//! `syn.link` bold+underline highlighting) and `strop-engine` (for `gf` jumps)
//! consume this single pure parser.

/// A navigable source location parsed from shell output text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellTarget {
    pub path: String,
    /// One-based line number.
    pub line: usize,
    /// Optional one-based column number.
    pub col: Option<usize>,
}

/// One byte range inside a line that points to a [`ShellTarget`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub start: usize,
    pub end: usize,
    pub target: ShellTarget,
}

/// Format an elapsed duration in milliseconds for the `[Shell Output]` badge.
#[must_use]
pub fn format_elapsed(ms: u64) -> String {
    if ms < 10_000 {
        format!("{}.{:02}s", ms / 1000, (ms % 1000) / 10)
    } else if ms < 60_000 {
        format!("{}.{}s", ms / 1000, (ms % 1000) / 100)
    } else {
        let secs = ms / 1000;
        format!("{}m{:02}s", secs / 60, secs % 60)
    }
}

/// Find every navigable `path:line[:col]` span in `line`, ordered left to right.
#[must_use]
pub fn link_spans(line: &str) -> Vec<LinkSpan> {
    let mut out = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let tok_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if tok_start < i {
            if let Some(span) = parse_token(line, tok_start, i) {
                out.push(span);
            }
        }
    }
    out
}

/// The target under `byte` in `line`, falling back to the first target on the
/// line when the cursor rests elsewhere on that line.
#[must_use]
pub fn target_at_byte(line: &str, byte: usize) -> Option<ShellTarget> {
    let spans = link_spans(line);
    spans
        .iter()
        .find(|span| byte >= span.start && byte < span.end)
        .or_else(|| spans.first())
        .map(|span| span.target.clone())
}

fn parse_token(line: &str, tok_start: usize, tok_end: usize) -> Option<LinkSpan> {
    let mut start = tok_start;
    let mut end = tok_end;
    let slice = &line[start..end];
    // Strip common leading wrappers: quotes, parens, brackets, arrow prefixes.
    let trimmed_start = slice.trim_start_matches(['\'', '"', '`', '(', '[', '{', '<']);
    start += slice.len().saturating_sub(trimmed_start.len());
    // Strip trailing punctuation often appended by compilers/test runners.
    let trimmed_end = line[start..end].trim_end_matches([
        '\'', '"', '`', ')', ']', '}', '>', ',', ';', ':', '.', '!', '?',
    ]);
    end = start + trimmed_end.len();
    if start >= end {
        return None;
    }
    let token = &line[start..end];
    if token.contains("://") {
        return None;
    }
    let (head, tail) = token.rsplit_once(':')?;
    let last_num = parse_positive(tail)?;
    let (path, line_no, col_no) = if let Some((prefix, mid)) = head.rsplit_once(':') {
        if let Some(mid_num) = parse_positive(mid) {
            (prefix, mid_num, Some(last_num))
        } else {
            (head, last_num, None)
        }
    } else {
        (head, last_num, None)
    };
    if !looks_like_path(path) {
        return None;
    }
    Some(LinkSpan {
        start,
        end,
        target: ShellTarget {
            path: path.to_owned(),
            line: line_no,
            col: col_no,
        },
    })
}

fn parse_positive(s: &str) -> Option<usize> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<usize>().ok().filter(|&n| n > 0)
}

fn looks_like_path(path: &str) -> bool {
    if path.is_empty() || path.starts_with(':') || path.ends_with('/') {
        return false;
    }
    if !(path.contains('/') || path.contains('.')) {
        return false;
    }
    // Reject bare numbers like `1.2` or `0.42`.
    if path
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'))
    {
        return false;
    }
    path.bytes().all(|b| {
        b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-' | b'+' | b'@' | b'~')
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rust_compiler_and_test_panic_locations() {
        let line = "thread 'report::tests' panicked at src/ledger.rs:31:9:";
        let spans = link_spans(line);
        assert_eq!(spans.len(), 1);
        assert_eq!(&line[spans[0].start..spans[0].end], "src/ledger.rs:31:9");
        assert_eq!(
            spans[0].target,
            ShellTarget {
                path: "src/ledger.rs".into(),
                line: 31,
                col: Some(9),
            }
        );
    }

    #[test]
    fn detects_file_line_and_skips_urls_and_plain_numbers() {
        let line = "see https://example.com:8080 and 1.2:3 and (crates/a/b.rs:14), note.txt:3.";
        let spans = link_spans(line);
        assert_eq!(spans.len(), 2);
        assert_eq!(
            spans[0].target,
            ShellTarget {
                path: "crates/a/b.rs".into(),
                line: 14,
                col: None,
            }
        );
        assert_eq!(
            spans[1].target,
            ShellTarget {
                path: "note.txt".into(),
                line: 3,
                col: None,
            }
        );
        assert_eq!(target_at_byte(line, 0), Some(spans[0].target.clone()));
        assert_eq!(
            target_at_byte(line, spans[1].start + 2),
            Some(spans[1].target.clone())
        );
    }

    #[test]
    fn formats_elapsed_durations_cleanly() {
        assert_eq!(format_elapsed(0), "0.00s");
        assert_eq!(format_elapsed(140), "0.14s");
        assert_eq!(format_elapsed(420), "0.42s");
        assert_eq!(format_elapsed(12_340), "12.3s");
        assert_eq!(format_elapsed(65_000), "1m05s");
    }
}
