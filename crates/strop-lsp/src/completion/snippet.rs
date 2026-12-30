//! LSP snippet text (`insertTextFormat: 2`) parsing: tabstops, placeholder
//! defaults, choices and the final stop, with `\$`/`\\`/`\}` escapes —
//! pure data, no editor state (0059 §12's snippet engine, parse half).

/// One snippet segment in document order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Literal text, escapes resolved.
    Text(String),
    /// `${1:default}` / `$1`: a placeholder at `index` carrying default
    /// text (possibly empty). Repeated indexes are linked tabstops.
    Tabstop { index: u32, default: String },
    /// `${1|a,b,c|}`: a choice at `index`. Expansion takes the first
    /// option; the picker affordance is a recorded boundary, not a guess.
    Choice { index: u32, options: Vec<String> },
    /// `$0`: the final stop (caret lands here; ends the session).
    Final,
}

/// A parsed snippet: segments plus the expanded plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub segments: Vec<Segment>,
    /// The expanded text (defaults and first choices spliced in).
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SnippetError {
    #[error("snippet contains an unterminated construct")]
    Unterminated,
    #[error("snippet contains an invalid tabstop index")]
    Index,
    #[error("snippet choice has no options")]
    EmptyChoice,
}

/// Parse LSP snippet text. Returns the segments and the expanded text;
/// a malformed snippet is a typed error, never a guessed expansion.
pub fn parse(source: &str) -> Result<Snippet, SnippetError> {
    let mut expansion = Expansion::default();
    let bytes = source.as_bytes();
    let mut at = 0usize;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => {
                let escaped = source[at + 1..]
                    .chars()
                    .next()
                    .ok_or(SnippetError::Unterminated)?;
                // a lone backslash is literal (spec: unknown escapes
                // pass through)
                if !matches!(escaped, '$' | '\\' | '}') {
                    expansion.literal('\\');
                }
                expansion.literal(escaped);
                at += 1 + escaped.len_utf8();
            }
            b'$' => match stop(source, at + 1)? {
                Some((segment, end)) => {
                    expansion.stop(segment);
                    at = end;
                }
                None => {
                    // `$` followed by nothing tabstop-shaped: literal $
                    expansion.literal('$');
                    at += 1;
                }
            },
            _ => {
                let ch = source[at..]
                    .chars()
                    .next()
                    .ok_or(SnippetError::Unterminated)?;
                expansion.literal(ch);
                at += ch.len_utf8();
            }
        }
    }
    Ok(expansion.finish())
}

/// The snippet as expanded so far.
#[derive(Default)]
struct Expansion {
    segments: Vec<Segment>,
    text: String,
    /// Literal text not yet a segment.
    pending: String,
}

impl Expansion {
    fn literal(&mut self, ch: char) {
        self.pending.push(ch);
        self.text.push(ch);
    }

    fn flush(&mut self) {
        if !self.pending.is_empty() {
            self.segments
                .push(Segment::Text(std::mem::take(&mut self.pending)));
        }
    }

    fn stop(&mut self, segment: Segment) {
        self.flush();
        match &segment {
            Segment::Choice { options, .. } => self.text.push_str(&options[0]),
            Segment::Tabstop { default, .. } => self.text.push_str(default),
            Segment::Text(_) | Segment::Final => {}
        }
        self.segments.push(segment);
    }

    fn finish(mut self) -> Snippet {
        self.flush();
        Snippet {
            segments: self.segments,
            text: self.text,
        }
    }
}

/// The tabstop, choice or final stop after a `$` at `at`, and its end.
fn stop(source: &str, at: usize) -> Result<Option<(Segment, usize)>, SnippetError> {
    let bytes = source.as_bytes();
    if bytes.get(at) == Some(&b'{') {
        let body = at + 1;
        let close = source[body..].find('}').ok_or(SnippetError::Unterminated)? + body;
        return Ok(Some((braced(&source[body..close])?, close + 1)));
    }
    let mut end = at;
    while bytes.get(end).is_some_and(|b| b.is_ascii_digit()) {
        end += 1;
    }
    if end == at {
        return Ok(None);
    }
    let index = index_of(&source[at..end])?;
    Ok(Some((tabstop(index, String::new()), end)))
}

fn index_of(digits: &str) -> Result<u32, SnippetError> {
    digits.parse().map_err(|_source| SnippetError::Index)
}

fn tabstop(index: u32, default: String) -> Segment {
    if index == 0 {
        Segment::Final
    } else {
        Segment::Tabstop { index, default }
    }
}

/// The inside of `${…}`.
fn braced(body: &str) -> Result<Segment, SnippetError> {
    let (index_part, rest) = body
        .split_once(':')
        .or_else(|| body.split_once('|'))
        .map_or((body, None), |(head, tail)| (head, Some(tail)));
    let index = index_of(index_part)?;
    let rest = rest.unwrap_or_default();
    if !body.contains('|') {
        return Ok(tabstop(index, rest.to_string()));
    }
    // `${i|a,b,c|}`: the trailing pipe closes the list
    let tail = rest.strip_suffix('|').unwrap_or(rest);
    if tail.is_empty() {
        return Err(SnippetError::EmptyChoice);
    }
    let options = tail.split(',').map(str::to_string).collect();
    Ok(Segment::Choice { index, options })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_passes_through_verbatim() {
        let parsed = parse("println!(\"{}\", value);").unwrap();
        assert_eq!(parsed.text, "println!(\"{}\", value);");
        assert_eq!(parsed.segments.len(), 1);
    }

    #[test]
    fn a_backslash_before_any_other_character_is_literal() {
        for source in ["\\é", "\\n", "a\\日b"] {
            assert_eq!(parse(source).unwrap().text, source);
        }
        assert_eq!(parse("\\$1").unwrap().text, "$1");
        assert_eq!(parse("a\\"), Err(SnippetError::Unterminated));
    }

    #[test]
    fn tabstops_and_defaults_expand_and_keep_indexes() {
        let parsed = parse("fn ${1:name}(${2:arg}) {\n    ${0}\n}").unwrap();
        assert_eq!(parsed.text, "fn name(arg) {\n    \n}");
        assert_eq!(
            parsed.segments,
            vec![
                Segment::Text("fn ".into()),
                Segment::Tabstop {
                    index: 1,
                    default: "name".into()
                },
                Segment::Text("(".into()),
                Segment::Tabstop {
                    index: 2,
                    default: "arg".into()
                },
                Segment::Text(") {\n    ".into()),
                Segment::Final,
                Segment::Text("\n}".into()),
            ]
        );
    }

    #[test]
    fn choices_expand_to_the_first_option() {
        let parsed = parse("let x: ${1|usize,String,Vec<u8>|} = $2;").unwrap();
        assert_eq!(parsed.text, "let x: usize = ;");
        assert_eq!(
            parsed.segments,
            vec![
                Segment::Text("let x: ".into()),
                Segment::Choice {
                    index: 1,
                    options: vec!["usize".into(), "String".into(), "Vec<u8>".into()]
                },
                Segment::Text(" = ".into()),
                Segment::Tabstop {
                    index: 2,
                    default: String::new()
                },
                Segment::Text(";".into()),
            ]
        );
    }

    #[test]
    fn escapes_and_linked_tabstops() {
        let parsed = parse("\\$not-a-stop $1 and ${1:linked}").unwrap();
        assert_eq!(parsed.text, "$not-a-stop  and linked");
        assert_eq!(
            parsed.segments,
            vec![
                Segment::Text("$not-a-stop ".into()),
                Segment::Tabstop {
                    index: 1,
                    default: String::new()
                },
                Segment::Text(" and ".into()),
                Segment::Tabstop {
                    index: 1,
                    default: "linked".into()
                },
            ]
        );
    }

    #[test]
    fn malformed_constructs_are_typed_errors() {
        assert!(parse("fn ${1:name").is_err());
        assert!(parse("fn ${x:name}").is_err());
        assert!(parse("fn ${1|}").is_err());
    }
}
