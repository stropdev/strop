//! Pure source-aware indentation planning, independent of input dispatch and
//! syntax ownership (`#501`). Plans use pre-edit byte coordinates and explicit
//! caret landings.

use strop_core::id::{BufferRevision, ByteOffset, DocumentId};
use strop_core::Buffer;
use strop_syntax::{DelimiterKind, IndentContext, OpeningDelimiter};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Trigger {
    Enter,
    Closer(DelimiterKind),
    Label,
    Below,
    Above,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Request {
    pub trigger: Trigger,
    /// The grammar that decides structure; `None` indents from the
    /// previous line.
    pub language: Option<strop_syntax::languages::LanguageId>,
    /// Trailing-colon policy from the language registry (0072): one
    /// punctuation rule for Python blocks and C-family labels.
    pub colons: strop_syntax::ColonPolicy,
    /// Electric C-family label colons (0072): access specifiers and
    /// switch labels align inside their enclosing brace; named labels
    /// align at column zero. The C mapping also carries C++ `.h` headers.
    pub electric_labels: bool,
    pub unit: String,
    pub newline: String,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Edit {
    pub cursor: ByteOffset,
    pub start: ByteOffset,
    pub end: ByteOffset,
    pub text: String,
    /// Byte distance from start after replacement, not necessarily text.len().
    pub landing: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Mapping {
    pub source: ByteOffset,
    pub view: ByteOffset,
    pub first: ByteOffset,
    pub last: ByteOffset,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Source {
    pub document: DocumentId,
    pub revision: BufferRevision,
    pub request: Request,
    pub mappings: Vec<Mapping>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Batch {
    pub trigger: Trigger,
    pub sources: Vec<Source>,
}

impl Source {
    pub(crate) fn cursors(&self) -> Vec<usize> {
        self.mappings
            .iter()
            .map(|mapping| mapping.source.get())
            .collect()
    }

    pub(crate) fn project(&self, edits: Vec<Edit>) -> Result<Vec<Edit>, String> {
        if self
            .mappings
            .iter()
            .all(|mapping| mapping.source == mapping.view && mapping.first.get() == 0)
        {
            return Ok(edits);
        }
        let mut projected = Vec::new();
        for mapping in &self.mappings {
            let Some(edit) = edits.iter().find(|edit| edit.cursor == mapping.source) else {
                continue;
            };
            if edit.start < mapping.first || edit.end > mapping.last {
                return Err("indentation crosses an excerpt boundary".into());
            }
            let project = |at: ByteOffset| {
                ByteOffset::new(
                    mapping
                        .view
                        .get()
                        .saturating_add_signed(at.get() as isize - mapping.source.get() as isize),
                )
            };
            projected.push(Edit {
                cursor: mapping.view,
                start: project(edit.start),
                end: project(edit.end),
                text: edit.text.clone(),
                landing: edit.landing,
            });
        }
        Ok(projected)
    }
}

impl Batch {
    pub(crate) fn order(edits: &mut Vec<Edit>) -> Result<(), String> {
        edits.sort_by_key(|edit| (edit.start, edit.end));
        // Stacked cursors edit once. Multiple distinct edits must not consume
        // one another's pre-edit coordinates.
        edits.dedup_by(|right, left| right.cursor == left.cursor);
        if edits
            .windows(2)
            .any(|pair| pair[0].end > pair[1].start || pair[0].start == pair[1].start)
        {
            return Err("indentation cursors overlap".into());
        }
        Ok(())
    }
}

pub(crate) fn probes(buffer: &Buffer, cursors: &[usize], trigger: Trigger) -> Vec<ByteOffset> {
    let mut positions: Vec<_> = cursors
        .iter()
        .map(|&at| {
            ByteOffset::new(match trigger {
                Trigger::Below => buffer.line_end(buffer.line_of(at)),
                _ => at,
            })
        })
        .collect();
    positions.sort_unstable();
    positions.dedup();
    positions
}

fn whitespace(buffer: &Buffer, start: usize, end: usize) -> usize {
    start
        + buffer
            .text()
            .byte_slice(start..end)
            .bytes()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count()
}

fn leading(buffer: &Buffer, at: usize) -> String {
    let start = buffer.line_start(buffer.line_of(at));
    let end = whitespace(buffer, start, at);
    buffer.text().byte_slice(start..end).to_string()
}

/// C-family labels for vim's electric `:`: access specifiers and switch
/// labels align one unit inside their enclosing brace; named labels start
/// at column zero. Detection is conservative, but trailing horizontal
/// whitespace is preserved as label content.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ElectricLabel {
    Access,
    Switch,
    Named,
    Scope,
}

pub(crate) fn electric_label(
    buffer: &Buffer,
    line_start: usize,
    at: usize,
) -> Option<ElectricLabel> {
    let word_start = whitespace(buffer, line_start, at);
    let mut word_end = at;
    while word_end > word_start && matches!(buffer.byte_at(word_end - 1), Some(b' ' | b'\t')) {
        word_end -= 1;
    }
    let matches = |word: &str| {
        buffer
            .text()
            .byte_slice(word_start..word_end)
            .bytes()
            .eq(word.bytes())
    };
    if ["public", "protected", "private"].into_iter().any(&matches) {
        return Some(ElectricLabel::Access);
    }
    if matches("default") {
        return Some(ElectricLabel::Switch);
    }
    let mut case = buffer.text().byte_slice(word_start..word_end).bytes();
    if case.by_ref().take(4).eq(b"case".iter().copied())
        && matches!(case.next(), None | Some(b' ' | b'\t'))
    {
        return Some(ElectricLabel::Switch);
    }
    let identifier = |end| {
        let mut bytes = buffer.text().byte_slice(word_start..end).bytes();
        bytes
            .next()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
            && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    };
    if word_end > word_start
        && buffer.byte_at(word_end - 1) == Some(b':')
        && identifier(word_end - 1)
    {
        // The first colon in `std::` necessarily takes the named-label
        // path. Like vim, the second restores statement indentation.
        return Some(ElectricLabel::Scope);
    }
    if identifier(word_end) {
        return Some(ElectricLabel::Named);
    }
    None
}

fn scope_indent(buffer: &Buffer, line_start: usize, open: OpeningDelimiter, unit: &str) -> String {
    let opener_indent = || {
        let mut indent = leading(buffer, open.position.get());
        indent.push_str(unit);
        indent
    };
    let Some(mut previous) = buffer.line_of(line_start).checked_sub(1) else {
        return opener_indent();
    };
    let (previous_start, trimmed) = loop {
        let previous_start = buffer.line_start(previous);
        let previous_end = buffer.line_end(previous);
        let mut trimmed = previous_end;
        while trimmed > previous_start && matches!(buffer.byte_at(trimmed - 1), Some(b' ' | b'\t'))
        {
            trimmed -= 1;
        }
        if trimmed > previous_start || previous == 0 {
            break (previous_start, trimmed);
        }
        previous -= 1;
    };
    if trimmed == previous_start {
        return opener_indent();
    }
    let mut indent = leading(buffer, trimmed);
    let opens_body = buffer.line_of(open.position.get()) == previous;
    let label = buffer.byte_at(trimmed - 1) == Some(b':')
        && matches!(
            electric_label(buffer, previous_start, trimmed - 1),
            Some(ElectricLabel::Access | ElectricLabel::Switch | ElectricLabel::Named)
        );
    if opens_body || label {
        indent.push_str(unit);
    }
    indent
}

/// Whether structure decides this request; otherwise every position indents
/// from its own line ([`previous_line`]).
pub(crate) fn structural(request: &Request) -> bool {
    request.language.is_some() && request.trigger != Trigger::Above
}

/// Contexts that copy the line's indentation and deepen nothing: no grammar,
/// `O`, or a file too large to parse.
pub(crate) fn previous_line(positions: &[ByteOffset]) -> Vec<IndentContext> {
    positions
        .iter()
        .map(|&cursor| IndentContext {
            cursor,
            code: false,
            opener: None,
        })
        .collect()
}

/// Tiny fast path: only lexically unambiguous prefixes. Quotes, comments,
/// escapes, raw/regex/template/markup syntax all go to the syntax tree. This
/// deliberately does not attempt to be a second language lexer.
pub(crate) fn inline_contexts(
    buffer: &Buffer,
    positions: &[ByteOffset],
) -> Option<Vec<IndentContext>> {
    const INLINE_BYTES: usize = 4096;
    let limit = positions.last().map_or(0, |at| at.get());
    if limit > INLINE_BYTES || positions.len() > 32 {
        return None;
    }
    let mut contexts = Vec::with_capacity(positions.len());
    let mut stack = Vec::new();
    let mut next = 0;
    for (at, byte) in buffer.text().byte_slice(..limit).bytes().enumerate() {
        while next < positions.len() && positions[next].get() == at {
            contexts.push(IndentContext {
                cursor: positions[next],
                code: true,
                opener: stack.last().copied(),
            });
            next += 1;
        }
        match byte {
            b'\'' | b'"' | b'/' | b'#' | b'`' | b'\\' | b'<' => return None,
            b'{' | b'[' | b'(' => {
                if let Some(kind) = DelimiterKind::opening(byte) {
                    stack.push(OpeningDelimiter {
                        position: ByteOffset::new(at),
                        kind,
                    });
                }
            }
            b'}' | b']' | b')' => {
                if stack
                    .last()
                    .is_some_and(|open| open.kind.closes(char::from(byte)))
                {
                    stack.pop();
                } else {
                    stack.clear();
                }
            }
            _ => {}
        }
    }
    for &cursor in &positions[next..] {
        contexts.push(IndentContext {
            cursor,
            code: true,
            opener: stack.last().copied(),
        });
    }
    Some(contexts)
}

pub(crate) fn plan(
    buffer: &Buffer,
    cursors: &[usize],
    request: &Request,
    contexts: &[IndentContext],
) -> Vec<Edit> {
    let mut result = Vec::with_capacity(cursors.len());
    let mut sorted = cursors.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    for cursor in sorted {
        let line = buffer.line_of(cursor);
        let line_start = buffer.line_start(line);
        let line_end = buffer.line_end(line);
        let at = if request.trigger == Trigger::Below {
            line_end
        } else {
            cursor
        };
        let context = contexts
            .binary_search_by_key(&at, |context| context.cursor.get())
            .ok()
            .map(|index| contexts[index]);
        let site = Site {
            buffer,
            request,
            line_start,
            line_end,
            at,
            code: context.is_some_and(|context| context.code),
            opener: context.and_then(|context| context.opener),
        };
        let splice = match request.trigger {
            Trigger::Closer(close) => site.closer(close),
            Trigger::Label => site.label(),
            Trigger::Above => site.above(),
            Trigger::Enter | Trigger::Below => site.open_line(),
        };
        result.push(Edit {
            cursor: ByteOffset::new(cursor),
            start: ByteOffset::new(splice.start),
            end: ByteOffset::new(splice.end),
            text: splice.text,
            landing: splice.landing,
        });
    }
    result
}

/// What one cursor's trigger replaces, and where the caret then sits.
struct Splice {
    start: usize,
    end: usize,
    text: String,
    landing: usize,
}

/// One cursor's insertion point and what syntax says about it.
struct Site<'a> {
    buffer: &'a Buffer,
    request: &'a Request,
    line_start: usize,
    line_end: usize,
    at: usize,
    code: bool,
    opener: Option<OpeningDelimiter>,
}

impl Site<'_> {
    /// A closing delimiter typed first on its line aligns with its opener.
    fn closer(&self, close: DelimiterKind) -> Splice {
        let mut start = self.at;
        let mut text = String::new();
        if self.code && whitespace(self.buffer, self.line_start, self.at) == self.at {
            if let Some(open) = self.opener.filter(|open| open.kind == close) {
                text.push_str(&leading(self.buffer, open.position.get()));
                start = self.line_start;
            }
        }
        text.push(close.closing_character());
        let landing = text.len();
        Splice {
            start,
            end: self.at,
            text,
            landing,
        }
    }

    /// The `:` of a label, realigning the label it completes.
    fn label(&self) -> Splice {
        let mut start = self.at;
        let mut text = String::new();
        if let Some(indent) = self.label_indent() {
            text = indent;
            let word_start = whitespace(self.buffer, self.line_start, self.at);
            for chunk in self.buffer.text().byte_slice(word_start..self.at).chunks() {
                text.push_str(chunk);
            }
            start = self.line_start;
        }
        text.push(':');
        let landing = text.len();
        Splice {
            start,
            end: self.at,
            text,
            landing,
        }
    }

    /// The indent an electric label moves to; `None` leaves it where it is.
    fn label_indent(&self) -> Option<String> {
        if !self.code || !self.request.electric_labels {
            return None;
        }
        let open = self
            .opener
            .filter(|open| open.kind == DelimiterKind::Brace)?;
        Some(
            match electric_label(self.buffer, self.line_start, self.at)? {
                ElectricLabel::Named => String::new(),
                ElectricLabel::Scope => {
                    scope_indent(self.buffer, self.line_start, open, &self.request.unit)
                }
                ElectricLabel::Access | ElectricLabel::Switch => {
                    let mut indent = leading(self.buffer, open.position.get());
                    indent.push_str(&self.request.unit);
                    indent
                }
            },
        )
    }

    fn above(&self) -> Splice {
        let mut text = leading(self.buffer, self.line_end);
        let landing = text.len();
        text.push_str(&self.request.newline);
        Splice {
            start: self.line_start,
            end: self.line_start,
            text,
            landing,
        }
    }

    /// Enter or `o`: a new line, one unit deeper after an opener or a
    /// block colon.
    fn open_line(&self) -> Splice {
        let base = leading(self.buffer, self.at);
        let mut trimmed = self.at;
        while trimmed > self.line_start
            && matches!(self.buffer.byte_at(trimmed - 1), Some(b' ' | b'\t'))
        {
            trimmed -= 1;
        }
        let last = trimmed
            .checked_sub(1)
            .filter(|&byte| byte >= self.line_start);
        let open = self.opener.filter(|open| Some(open.position.get()) == last);
        let deepen = self.code && (open.is_some() || self.opens_colon_block(last));
        let mut text = self.request.newline.clone();
        text.push_str(&base);
        if deepen {
            text.push_str(&self.request.unit);
        }
        let landing = text.len();
        let mut end = self.at;
        if deepen && self.request.trigger == Trigger::Enter {
            let after = whitespace(self.buffer, self.at, self.line_end);
            let closes = open.is_some_and(|open| {
                self.buffer
                    .byte_at(after)
                    .is_some_and(|close| open.kind.closes(char::from(close)))
            });
            if closes {
                end = after;
                text.push_str(&self.request.newline);
                text.push_str(&base);
            }
        }
        Splice {
            start: self.at,
            end,
            text,
            landing,
        }
    }

    /// Whether the byte at `last` is a colon the language indents after.
    fn opens_colon_block(&self, last: Option<usize>) -> bool {
        let colon = || last.is_some_and(|at| self.buffer.byte_at(at) == Some(b':'));
        match self.request.colons {
            strop_syntax::ColonPolicy::None => false,
            strop_syntax::ColonPolicy::Statement => self.opener.is_none() && colon(),
            strop_syntax::ColonPolicy::Label => colon(),
        }
    }
}

fn request_for(document: &super::document::Document, trigger: Trigger) -> Request {
    let path = document.syntax_path();
    let rope = document.buf().text();
    let first: Option<String> = (rope.get_byte(0) == Some(b'#') && rope.get_byte(1) == Some(b'!'))
        .then(|| {
            rope.chars()
                .take(256)
                .take_while(|&ch| ch != '\n')
                .collect()
        });
    let detected =
        strop_syntax::languages::detect(path.unwrap_or(std::path::Path::new("")), first.as_deref());
    use strop_syntax::languages::LanguageId;
    let supported = detected.as_ref().is_some_and(|spec| {
        matches!(
            spec.id,
            LanguageId::Rust
                | LanguageId::Python
                | LanguageId::JavaScript
                | LanguageId::TypeScript
                | LanguageId::Go
                | LanguageId::C
                | LanguageId::Cpp
                | LanguageId::Json
                | LanguageId::Java
                | LanguageId::Css
        )
    });
    let language = if supported {
        detected.as_ref().map(|spec| spec.id)
    } else if path.is_none() && detected.is_none() && document.directory_metadata_ref().is_none() {
        Some(LanguageId::Rust)
    } else {
        None
    };
    let end = document.buf().line_end(0);
    let newline = if document.buf().byte_at(end) == Some(b'\r')
        && document.buf().byte_at(end + 1) == Some(b'\n')
    {
        "\r\n"
    } else {
        "\n"
    };
    Request {
        trigger,
        language,
        colons: detected
            .as_ref()
            .map_or(strop_syntax::ColonPolicy::None, |spec| {
                spec.id.colon_policy()
            }),
        electric_labels: detected
            .is_some_and(|spec| matches!(spec.id, LanguageId::C | LanguageId::Cpp)),
        unit: document.indent.units(1),
        newline: newline.into(),
    }
}

impl super::World {
    pub(crate) fn closer_needs_alignment(&self) -> bool {
        self.sels().heads().into_iter().any(|at| {
            let start = self.buf().line_start(self.buf().line_of(at));
            self.buf()
                .text()
                .byte_slice(start..at)
                .bytes()
                .take(4096)
                .all(|byte| matches!(byte, b' ' | b'\t'))
        })
    }

    pub(crate) fn label_needs_alignment(&self) -> bool {
        self.sels().heads().into_iter().any(|at| {
            let start = self.buf().line_start(self.buf().line_of(at));
            electric_label(self.buf(), start, at).is_some()
        })
    }

    pub(crate) fn indentation_request(&self, trigger: Trigger) -> Option<Batch> {
        if self.buf().readonly {
            return None;
        }
        let mut sources: Vec<Source> = Vec::new();
        for view in self.sels().heads() {
            let source = self.current();
            let at = view;
            let document = self.docs.get(source)?;
            if document.buf().readonly {
                return None;
            }
            let mapping = Mapping {
                source: ByteOffset::new(at),
                view: ByteOffset::new(view),
                first: ByteOffset::new(0),
                last: ByteOffset::new(document.buf().len_bytes()),
            };
            if let Some(target) = sources.iter_mut().find(|target| target.document == source) {
                target.mappings.push(mapping);
            } else {
                sources.push(Source {
                    document: source,
                    revision: document.buf().revision(),
                    request: request_for(document, trigger),
                    mappings: vec![mapping],
                });
            }
        }
        Some(Batch { trigger, sources })
    }
}
