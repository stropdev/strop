//! Chunked clipboard transfers (capability `clipboard_chunks`, docs/specs/bridge.md,
//! "Chunked clipboard"). Pure: how a text is cut into chunks and how chunks are put back
//! together, so that both sides apply the same limits and nothing is published before the
//! whole text is in.

/// Monotonic single-outstanding clipboard read ticket (`BRIDGE-9`, #514),
/// backed directly by `strop_kernel::bridge::ClipboardTicket`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(strop_kernel::bridge::ClipboardTicket);

impl Default for Ticket {
    fn default() -> Self {
        Self(strop_kernel::bridge::ClipboardTicket {
            last_id: 0,
            pending: None,
        })
    }
}

impl Ticket {
    pub fn pending(&self) -> Option<u64> {
        self.0.pending
    }

    pub fn begin_read(&mut self) -> Option<u64> {
        let (next, id) = strop_kernel::bridge::clipboard_begin_read(self.0)?;
        self.0 = next;
        Some(id)
    }

    pub fn accept_reply(&mut self, id: u64) -> bool {
        let (next, accepted) = strop_kernel::bridge::clipboard_accept_reply(self.0, id);
        self.0 = next;
        accepted
    }

    pub fn abort_read(&mut self) -> Option<u64> {
        let (next, aborted) = strop_kernel::bridge::clipboard_abort_read(self.0);
        self.0 = next;
        aborted
    }
}

/// The most bytes of text one chunk carries. Its JSON is at most six times that (every
/// byte an escaped control character), under `codec::MAX_PAYLOAD`.
pub const CHUNK: usize = 1 << 20;
/// The most bytes of text one transfer carries.
pub const MAX_TOTAL: usize = 64 << 20;

/// Why a transfer is cancelled. The session goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A `total` of 0 or over `MAX_TOTAL`.
    Total,
    /// A chunk that is empty or over `CHUNK` bytes.
    Chunk,
    /// A chunk that would pass the `total` it began with.
    Overrun,
}
impl Refusal {
    pub fn message(self) -> &'static str {
        match self {
            Self::Total => "clipboard transfer exceeds 64 MiB",
            Self::Chunk | Self::Overrun => "clipboard transfer malformed",
        }
    }
}

/// Whether a text of `len` bytes goes in chunks (when both sides agreed) rather than whole.
pub fn is_chunked(len: usize) -> bool {
    len > CHUNK
}

/// The end of the chunk of `text` that starts at `from`: at most `CHUNK` bytes later, on a
/// character boundary, and past `from` unless `from` is the end. `from` is a boundary.
pub fn chunk_end(text: &str, from: usize) -> usize {
    let limit = from.saturating_add(CHUNK);
    if limit >= text.len() {
        return text.len();
    }
    // A boundary is at most three bytes back, and `CHUNK` is far above four.
    (from..=limit)
        .rev()
        .find(|&at| text.is_char_boundary(at))
        .unwrap_or(from)
}

/// The text of the chunk that starts at `from`, and where the next one starts.
pub fn next_chunk(text: &str, from: usize) -> (&str, usize) {
    let end = chunk_end(text, from);
    (text.get(from..end).unwrap_or_default(), end)
}

/// A transfer being received. `push` hands back the whole text once the chunks add up to
/// the `total` that began it; until then nothing is published.
#[derive(Debug)]
pub struct Assembly {
    total: usize,
    text: String,
}
impl Assembly {
    pub fn begin(total: u64) -> Result<Self, Refusal> {
        let total = usize::try_from(total)
            .ok()
            .filter(|total| (1..=MAX_TOTAL).contains(total))
            .ok_or(Refusal::Total)?;
        Ok(Self {
            total,
            text: String::new(),
        })
    }
    /// Add the next chunk: `Some(text)` when it completes the transfer. On an error the
    /// transfer is over and the partial text is dropped with `self`.
    pub fn push(&mut self, chunk: &str) -> Result<Option<String>, Refusal> {
        if chunk.is_empty() || chunk.len() > CHUNK {
            return Err(Refusal::Chunk);
        }
        if chunk.len() > self.total.saturating_sub(self.text.len()) {
            return Err(Refusal::Overrun);
        }
        self.text.push_str(chunk);
        Ok((self.text.len() == self.total).then(|| std::mem::take(&mut self.text)))
    }
    /// Bytes received so far.
    pub fn received(&self) -> usize {
        self.text.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pieces(text: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < text.len() {
            let (piece, next) = next_chunk(text, at);
            assert!(next > at, "a chunk makes progress");
            out.push(piece);
            at = next;
        }
        out
    }
    fn assemble(text: &str) -> Option<String> {
        let mut assembly = Assembly::begin(text.len() as u64).unwrap();
        let mut done = None;
        for piece in pieces(text) {
            assert!(done.is_none(), "complete before the last chunk");
            done = assembly.push(piece).unwrap();
        }
        done
    }

    #[test]
    fn chunks_join_to_the_text_and_cut_on_boundaries() {
        // 3-byte characters never divide evenly into 1 MiB: every cut must move back.
        let text = "€".repeat(CHUNK / 3 * 5 + 7);
        let parts = pieces(&text);
        assert!(parts.len() >= 5);
        assert!(parts.iter().all(|p| !p.is_empty() && p.len() <= CHUNK));
        assert_eq!(parts.concat(), text);
        assert_eq!(assemble(&text).as_deref(), Some(text.as_str()));
    }
    #[test]
    fn four_byte_and_combining_text_survives() {
        let text = "a\u{301}😀".repeat(CHUNK / 3 + 11);
        assert_eq!(assemble(&text).as_deref(), Some(text.as_str()));
    }
    #[test]
    fn every_refusal_says_why() {
        assert!(Refusal::Total.message().contains("64 MiB"));
        assert!(Refusal::Chunk.message().contains("malformed"));
        assert!(Refusal::Overrun.message().contains("malformed"));
    }
    #[test]
    fn the_chunk_is_one_mebibyte_of_text_and_the_limit_sixty_four() {
        assert_eq!(CHUNK, 1_048_576);
        assert_eq!(MAX_TOTAL, 67_108_864);
    }
    #[test]
    fn exactly_one_chunk_and_one_byte_over() {
        assert!(!is_chunked(CHUNK));
        assert!(is_chunked(CHUNK + 1));
        let text = "x".repeat(CHUNK + 1);
        assert_eq!(
            pieces(&text).iter().map(|p| p.len()).collect::<Vec<_>>(),
            [CHUNK, 1]
        );
    }
    #[test]
    fn nothing_is_published_before_the_last_chunk() {
        let mut assembly = Assembly::begin(10).unwrap();
        assert_eq!(assembly.push("abcd"), Ok(None));
        assert_eq!(assembly.received(), 4);
        assert_eq!(assembly.push("efgh"), Ok(None));
        assert_eq!(assembly.push("ij").unwrap().as_deref(), Some("abcdefghij"));
    }
    #[test]
    fn a_total_of_zero_or_over_the_limit_is_refused() {
        assert_eq!(Assembly::begin(0).unwrap_err(), Refusal::Total);
        assert!(Assembly::begin(MAX_TOTAL as u64).is_ok());
        assert_eq!(
            Assembly::begin(MAX_TOTAL as u64 + 1).unwrap_err(),
            Refusal::Total
        );
        assert_eq!(Assembly::begin(u64::MAX).unwrap_err(), Refusal::Total);
    }
    #[test]
    fn an_empty_or_oversize_chunk_is_refused() {
        let mut assembly = Assembly::begin(MAX_TOTAL as u64).unwrap();
        assert_eq!(assembly.push("").unwrap_err(), Refusal::Chunk);
        assert_eq!(
            assembly.push(&"x".repeat(CHUNK + 1)).unwrap_err(),
            Refusal::Chunk
        );
        assert!(assembly.push(&"x".repeat(CHUNK)).is_ok());
    }
    #[test]
    fn a_chunk_past_the_total_is_refused_and_nothing_is_taken() {
        let mut assembly = Assembly::begin(5).unwrap();
        assert_eq!(assembly.push("abc"), Ok(None));
        assert_eq!(assembly.push("def").unwrap_err(), Refusal::Overrun);
        assert_eq!(assembly.received(), 3, "the refused chunk was not appended");
    }
}
