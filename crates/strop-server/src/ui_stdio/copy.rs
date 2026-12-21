//! The editor's copies on their way to the client. A text over one chunk goes as a
//! `SetClipboardBegin` and then one chunk per turn of the loop (`pump`), so that a frame or
//! a reply goes out between two chunks and painting never waits for the whole text. Only
//! the client ends it: it publishes at the last chunk (docs/specs/bridge.md, "Chunked
//! clipboard").
use super::transport::Writer;
use std::io;
use strop_bridge::{
    clipboard::{is_chunked, next_chunk, MAX_TOTAL},
    Server,
};

struct Active {
    transfer: u64,
    text: String,
    sent: usize,
}
/// What became of a copy.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Copy {
    Sent,
    /// It cannot cross: the register keeps it and the user is told.
    TooLarge,
}
pub(super) struct Copier {
    /// `clipboard_chunks` was agreed.
    chunks: bool,
    last: u64,
    active: Option<Active>,
}
impl Copier {
    pub(crate) fn new(chunks: bool) -> Self {
        Self {
            chunks,
            last: 0,
            active: None,
        }
    }
    /// A chunk is still to be sent: the loop does not sleep.
    pub(crate) fn busy(&self) -> bool {
        self.active.is_some()
    }
    /// The client refused the copy `transfer`: true when it was the one being sent.
    pub(crate) fn refused(&mut self, transfer: u64) -> bool {
        let current = self.active.as_ref().is_some_and(|a| a.transfer == transfer);
        if current {
            self.active = None;
        }
        current
    }
    /// The editor copied `text`. A newer copy supersedes one that is still going out: the
    /// client is told to drop what it has, whether or not this one fits.
    pub(crate) fn publish(&mut self, writer: &mut Writer, text: String) -> io::Result<Copy> {
        if let Some(old) = self.active.take() {
            writer.queue(&Server::SetClipboardCancel {
                transfer: old.transfer,
            })?;
        }
        if !(self.chunks && is_chunked(text.len())) {
            return match writer.queue(&Server::SetClipboard { text }) {
                Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Ok(Copy::TooLarge),
                result => result.map(|()| Copy::Sent),
            };
        }
        if text.len() > MAX_TOTAL {
            return Ok(Copy::TooLarge);
        }
        let transfer = self
            .last
            .checked_add(1)
            .ok_or_else(|| io::Error::other("clipboard transfers exhausted"))?;
        self.last = transfer;
        let total = u64::try_from(text.len()).map_err(io::Error::other)?;
        writer.queue(&Server::SetClipboardBegin { transfer, total })?;
        self.active = Some(Active {
            transfer,
            text,
            sent: 0,
        });
        Ok(Copy::Sent)
    }
    /// Queue the next chunk of the copy going out, if there is one.
    pub(crate) fn pump(&mut self, writer: &mut Writer) -> io::Result<()> {
        let Some(active) = self.active.as_mut() else {
            return Ok(());
        };
        let (piece, next) = next_chunk(&active.text, active.sent);
        writer.queue(&Server::SetClipboardChunk {
            transfer: active.transfer,
            text: piece.to_owned(),
        })?;
        active.sent = next;
        if next >= active.text.len() {
            self.active = None;
        }
        Ok(())
    }
}
