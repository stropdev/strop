//! Project syntax-highlighted Markdown into display bytes. Only discard
//! inline markers that the grammar recognised, never lookalikes in code.
use strop_syntax::{Class, Span};

enum Line {
    Fence,
    Code,
    Prose,
}

fn lines(source: &str) -> impl Iterator<Item = (Line, &str)> {
    let mut open = None;
    source.split_inclusive('\n').map(move |line| {
        let trimmed = line.trim_start_matches(' ');
        let indent = line.len().saturating_sub(trimmed.len());
        if let Some(marker @ (b'`' | b'~')) =
            trimmed.as_bytes().first().copied().filter(|_| indent <= 3)
        {
            let count = trimmed.bytes().take_while(|&b| b == marker).count();
            let rest = trimmed.split_at(count).1;
            match open {
                None if count >= 3 && (marker != b'`' || !rest.contains('`')) => {
                    open = Some((marker, count));
                    return (Line::Fence, line);
                }
                Some((start, len)) if marker == start && count >= len && rest.trim().is_empty() => {
                    open = None;
                    return (Line::Fence, line);
                }
                _ => {}
            }
        }
        (
            if open.is_some() {
                Line::Code
            } else {
                Line::Prose
            },
            line,
        )
    })
}

/// End in rendered bytes, including retained leading whitespace and the
/// last code line's newline. rust-analyzer may fence the path and signature
/// separately. Whitespace after the last block belongs to the body.
pub(crate) fn signature_end(source: &str) -> Option<usize> {
    let mut offset = 0usize;
    let mut end = None;
    for (kind, line) in lines(super::bounded(source).0) {
        match kind {
            Line::Fence => continue,
            Line::Code => {
                offset = offset.saturating_add(line.len());
                if end.is_some() || !line.trim().is_empty() {
                    end = Some(offset);
                }
            }
            Line::Prose if line.trim().is_empty() => offset = offset.saturating_add(line.len()),
            Line::Prose => break,
        }
    }
    end
}

pub(super) fn project(source: &str, spans: &mut Vec<Span>) -> String {
    let mut kept = String::with_capacity(source.len());
    let mut offsets = Vec::with_capacity(source.len().saturating_add(1));
    for (kind, line) in lines(source) {
        let base = offsets.len();
        match kind {
            Line::Fence => offsets.extend(std::iter::repeat_n(kept.len(), line.len())),
            Line::Code => {
                let start = kept.len();
                kept.push_str(line);
                offsets.extend(start..kept.len());
            }
            Line::Prose => {
                let Some(content) = prose_content(line, base, spans) else {
                    offsets.extend(std::iter::repeat_n(kept.len(), line.len()));
                    continue;
                };
                for (i, ch) in line.char_indices() {
                    offsets.extend(std::iter::repeat_n(kept.len(), ch.len_utf8()));
                    if !content.contains(&i) && !matches!(ch, '\r' | '\n') {
                        continue;
                    }
                    if let Some(c) = display_char(ch, span_at(spans, base.saturating_add(i))) {
                        kept.push(c);
                    }
                }
            }
        }
    }
    offsets.push(kept.len());
    spans.retain_mut(|span| {
        debug_assert!(span.start <= span.end && span.end <= source.len());
        span.start = offsets.get(span.start).copied().unwrap_or(kept.len());
        span.end = offsets.get(span.end).copied().unwrap_or(kept.len());
        span.start < span.end
    });
    kept
}

fn span_at(spans: &[Span], byte: usize) -> Option<&Span> {
    let i = spans.partition_point(|span| span.end <= byte);
    spans.get(i).filter(|span| span.start <= byte)
}

fn display_char(ch: char, span: Option<&Span>) -> Option<char> {
    let Some(span) = span else { return Some(ch) };
    match (span.class, ch) {
        (Class::List, '-' | '+' | '*' | '.' | ')') => Some('•'),
        (Class::List, '0'..='9') => None,
        (Class::Punctuation, '`') => None,
        (Class::Punctuation, '*' | '_') if span.emphasis.bold || span.emphasis.italic => None,
        _ => Some(ch),
    }
}

fn thematic_break(line: &str) -> bool {
    let mut marks = line.bytes().filter(|b| !b.is_ascii_whitespace());
    let Some(first @ (b'-' | b'*' | b'_')) = marks.next() else {
        return false;
    };
    marks.next() == Some(first) && marks.next() == Some(first) && marks.all(|b| b == first)
}

/// A Setext underline occupies its own line. ATX headings can also have
/// closing hashes, but only after whitespace (the `#` in `C#` is text).
fn prose_content(line: &str, base: usize, spans: &[Span]) -> Option<std::ops::Range<usize>> {
    let trimmed = line.trim_start();
    let indent = line.len().saturating_sub(trimmed.len());
    let class = span_at(spans, base.saturating_add(indent)).map(|s| s.class);
    // The card draws its own rule. Keep a paragraph break, not a second
    // literal row of dashes from the server, between signature and prose.
    if class == Some(Class::Punctuation) && thematic_break(trimmed) {
        return Some(0..0);
    }
    if class != Some(Class::Heading) {
        return Some(0..line.len());
    }
    if trimmed.starts_with(['=', '-']) && trimmed.trim_end().trim_matches(['=', '-']).is_empty() {
        return None;
    }
    let after_hashes = trimmed.trim_start_matches('#');
    let count = trimmed.len().saturating_sub(after_hashes.len());
    if !(1..=6).contains(&count)
        || (!after_hashes.is_empty() && !after_hashes.starts_with([' ', '\t', '\r', '\n']))
    {
        return Some(0..line.len());
    }
    let content = after_hashes.trim_start_matches([' ', '\t']);
    let start = line.len().saturating_sub(content.len());
    let end = content.trim_end().trim_end_matches('#');
    if end.is_empty() || end.ends_with([' ', '\t']) {
        Some(start..start.saturating_add(end.trim_end().len()))
    } else {
        Some(start..line.len())
    }
}
