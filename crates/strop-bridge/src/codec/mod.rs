//! Protocol 3 length-prefixed little-endian binary codec (`docs/specs/bridge.md`, #1178).
//!
//! Envelope: `[payload_len: u32_le][msg_tag: u8][payload: payload_len - 1 bytes]`.
//! Clean EOF between messages returns `Ok(None)`; truncation returns `UnexpectedEof`;
//! oversize (`> MAX_PAYLOAD`) returns `FileTooLarge` before allocating; corrupt tags,
//! discriminants, UTF-8, or trailing bytes return `InvalidData`.
mod frame;
mod input;

use crate::{
    wirelog::{Describe, Dir, WireLog},
    Bye, ByeKind, Client, ClipboardError, ColorDepth, Hello, Server,
};
use std::io::{self, Read, Write};

pub const MAX_PAYLOAD: usize = 8 << 20;

const TAG_HELLO: u8 = 0x01;
const TAG_BYE: u8 = 0x02;

const TAG_INPUT: u8 = 0x10;
const TAG_RESIZE: u8 = 0x11;
const TAG_FOCUS: u8 = 0x12;
const TAG_FRAME_ACK: u8 = 0x13;
const TAG_DETACH: u8 = 0x14;
const TAG_CLOSE: u8 = 0x15;
const TAG_OPEN: u8 = 0x16;
const TAG_CLIP_REPLY: u8 = 0x17;
const TAG_CLIP_REPLY_BEGIN: u8 = 0x18;
const TAG_CLIP_REPLY_CHUNK: u8 = 0x19;
const TAG_SET_CLIP_CANCEL_CLIENT: u8 = 0x1A;

pub(super) const TAG_FRAME: u8 = 0x20;
const TAG_SET_CLIP: u8 = 0x21;
const TAG_CLIP_READ: u8 = 0x22;
const TAG_SET_CLIP_BEGIN: u8 = 0x23;
const TAG_SET_CLIP_CHUNK: u8 = 0x24;
const TAG_SET_CLIP_CANCEL_SERVER: u8 = 0x25;
const TAG_CLIP_READ_CANCEL: u8 = 0x26;

pub(super) fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, "bridge message exceeds 8 MiB")
}

pub(super) fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg)
}

pub(super) fn too_wide(error: std::num::TryFromIntError) -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, error)
}

/// Bounded binary encoder buffer (reserves 4 bytes at the front for `payload_len`).
pub struct WireWriter {
    buf: Vec<u8>,
}

impl WireWriter {
    fn new() -> Self {
        Self { buf: vec![0; 4] }
    }

    fn reserve_checked(&self, extra: usize) -> io::Result<()> {
        if self.buf.len().saturating_add(extra) > MAX_PAYLOAD.saturating_add(4) {
            return Err(too_large());
        }
        Ok(())
    }

    fn write_bytes(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.reserve_checked(bytes.len())?;
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    pub(super) fn write_u8(&mut self, v: u8) -> io::Result<()> {
        self.write_bytes(&[v])
    }

    pub(super) fn write_bool(&mut self, v: bool) -> io::Result<()> {
        self.write_u8(u8::from(v))
    }

    pub(super) fn write_u16(&mut self, v: u16) -> io::Result<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub(super) fn write_u32(&mut self, v: u32) -> io::Result<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub(super) fn write_u64(&mut self, v: u64) -> io::Result<()> {
        self.write_bytes(&v.to_le_bytes())
    }

    pub(super) fn write_str16(&mut self, s: &str) -> io::Result<()> {
        let len = u16::try_from(s.len()).map_err(too_wide)?;
        self.write_u16(len)?;
        self.write_bytes(s.as_bytes())
    }

    pub(super) fn write_str32(&mut self, s: &str) -> io::Result<()> {
        let len = u32::try_from(s.len()).map_err(too_wide)?;
        self.write_u32(len)?;
        self.write_bytes(s.as_bytes())
    }

    fn finish(mut self) -> io::Result<Vec<u8>> {
        let payload_len = self.buf.len().saturating_sub(4);
        let len = u32::try_from(payload_len).map_err(too_wide)?;
        let Some(header) = self.buf.get_mut(..4) else {
            return Err(too_large());
        };
        header.copy_from_slice(&len.to_le_bytes());
        Ok(self.buf)
    }
}

/// Bounds-checked binary decoder over one framed packet payload.
pub struct WireReader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    fn read_slice(&mut self, len: usize) -> io::Result<&'a [u8]> {
        let end = self
            .pos
            .checked_add(len)
            .ok_or_else(|| invalid("bridge payload length overflow"))?;
        let slice = self
            .bytes
            .get(self.pos..end)
            .ok_or_else(|| invalid("truncated bridge payload"))?;
        self.pos = end;
        Ok(slice)
    }

    pub(super) fn read_u8(&mut self) -> io::Result<u8> {
        Ok(self.read_slice(1)?[0])
    }

    pub(super) fn read_bool(&mut self) -> io::Result<bool> {
        match self.read_u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(invalid("invalid bridge boolean discriminant")),
        }
    }

    pub(super) fn read_u16(&mut self) -> io::Result<u16> {
        let bytes: [u8; 2] = self
            .read_slice(2)?
            .try_into()
            .map_err(|_| invalid("truncated u16"))?;
        Ok(u16::from_le_bytes(bytes))
    }

    pub(super) fn read_u32(&mut self) -> io::Result<u32> {
        let bytes: [u8; 4] = self
            .read_slice(4)?
            .try_into()
            .map_err(|_| invalid("truncated u32"))?;
        Ok(u32::from_le_bytes(bytes))
    }

    pub(super) fn read_u64(&mut self) -> io::Result<u64> {
        let bytes: [u8; 8] = self
            .read_slice(8)?
            .try_into()
            .map_err(|_| invalid("truncated u64"))?;
        Ok(u64::from_le_bytes(bytes))
    }

    pub(super) fn read_str16(&mut self) -> io::Result<String> {
        let len = usize::from(self.read_u16()?);
        let slice = self.read_slice(len)?;
        std::str::from_utf8(slice)
            .map(str::to_owned)
            .map_err(|_| invalid("invalid UTF-8 in bridge string"))
    }

    pub(super) fn read_str32(&mut self) -> io::Result<String> {
        let len = usize::try_from(self.read_u32()?).map_err(too_wide)?;
        let slice = self.read_slice(len)?;
        std::str::from_utf8(slice)
            .map(str::to_owned)
            .map_err(|_| invalid("invalid UTF-8 in bridge string"))
    }

    fn finish(self) -> io::Result<()> {
        if self.pos == self.bytes.len() {
            Ok(())
        } else {
            Err(invalid("trailing bytes in bridge packet"))
        }
    }
}

/// Protocol 3 binary-framed message (`Client` or `Server`).
pub trait WireMessage: Sized {
    fn encode_wire(&self, out: &mut WireWriter) -> io::Result<()>;
    fn decode_wire(input: &mut WireReader<'_>) -> io::Result<Self>;
}

pub fn encode(message: &impl WireMessage) -> io::Result<Vec<u8>> {
    let mut writer = WireWriter::new();
    message.encode_wire(&mut writer)?;
    writer.finish()
}

pub fn send(output: &mut impl Write, message: &impl WireMessage) -> io::Result<()> {
    output.write_all(&encode(message)?)?;
    output.flush()
}

pub fn receive<M: WireMessage>(input: &mut impl Read) -> io::Result<Option<M>> {
    let mut header = [0u8; 4];
    loop {
        match input.read(&mut header[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => break,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    input.read_exact(&mut header[1..])?;
    let len = usize::try_from(u32::from_le_bytes(header)).map_err(too_wide)?;
    if len == 0 {
        return Err(invalid("empty bridge packet"));
    }
    if len > MAX_PAYLOAD {
        return Err(too_large());
    }
    let mut bytes = vec![0u8; len];
    input.read_exact(&mut bytes)?;
    let mut reader = WireReader::new(&bytes);
    let message = M::decode_wire(&mut reader)?;
    reader.finish()?;
    Ok(Some(message))
}

/// `encode`, and the message goes into the wire log (the moment it is queued).
pub fn encode_logged(
    message: &(impl WireMessage + Describe),
    log: &WireLog,
) -> io::Result<Vec<u8>> {
    let bytes = encode(message)?;
    log.record_encoded(Dir::Send, message, bytes.len())?;
    Ok(bytes)
}

pub fn send_logged(
    output: &mut impl Write,
    message: &(impl WireMessage + Describe),
    log: &WireLog,
) -> io::Result<()> {
    output.write_all(&encode_logged(message, log)?)?;
    output.flush()
}

/// `receive`, and the message, or the end of input, goes into the wire log.
pub fn receive_logged<M: WireMessage + Describe>(
    input: &mut impl Read,
    log: &WireLog,
) -> io::Result<Option<M>> {
    let message = receive::<M>(input)?;
    match &message {
        Some(message) => log.record(Dir::Recv, message)?,
        None => log.record_eof()?,
    }
    Ok(message)
}

fn write_hello(out: &mut WireWriter, hello: &Hello) -> io::Result<()> {
    out.write_u8(TAG_HELLO)?;
    out.write_u32(hello.protocol)?;
    out.write_u32(hello.lowest)?;
    out.write_u64(hello.cap_bits)?;
    out.write_u8(hello.color_depth.to_u8())?;
    out.write_str16(&hello.strop_version)
}

fn read_hello(input: &mut WireReader<'_>) -> io::Result<Hello> {
    let protocol = input.read_u32()?;
    let lowest = input.read_u32()?;
    let cap_bits = input.read_u64()?;
    let color_depth = ColorDepth::from_u8(input.read_u8()?)
        .ok_or_else(|| invalid("invalid bridge color depth"))?;
    let strop_version = input.read_str16()?;
    Ok(Hello {
        protocol,
        lowest,
        cap_bits,
        color_depth,
        strop_version,
    })
}

fn write_bye(out: &mut WireWriter, bye: &Bye) -> io::Result<()> {
    out.write_u8(TAG_BYE)?;
    let kind = match bye.kind {
        ByeKind::Quit => 1,
        ByeKind::Detached => 2,
        ByeKind::Mismatch => 3,
        ByeKind::Failed => 4,
    };
    out.write_u8(kind)?;
    out.write_str16(&bye.detail)
}

fn read_bye(input: &mut WireReader<'_>) -> io::Result<Bye> {
    let kind = match input.read_u8()? {
        1 => ByeKind::Quit,
        2 => ByeKind::Detached,
        3 => ByeKind::Mismatch,
        4 => ByeKind::Failed,
        _ => return Err(invalid("invalid bridge Bye kind")),
    };
    let detail = input.read_str16()?;
    Ok(Bye { kind, detail })
}

impl WireMessage for Client {
    fn encode_wire(&self, out: &mut WireWriter) -> io::Result<()> {
        match self {
            Self::Hello(hello) => write_hello(out, hello),
            Self::Bye(bye) => write_bye(out, bye),
            Self::Input(ev) => {
                out.write_u8(TAG_INPUT)?;
                input::write_input(out, ev)
            }
            Self::Resize { cols, rows } => {
                out.write_u8(TAG_RESIZE)?;
                out.write_u16(*cols)?;
                out.write_u16(*rows)
            }
            Self::Focus(focused) => {
                out.write_u8(TAG_FOCUS)?;
                out.write_bool(*focused)
            }
            Self::FrameAck { seq } => {
                out.write_u8(TAG_FRAME_ACK)?;
                out.write_u64(*seq)
            }
            Self::Detach => out.write_u8(TAG_DETACH),
            Self::Close => out.write_u8(TAG_CLOSE),
            Self::Open { path } => {
                out.write_u8(TAG_OPEN)?;
                out.write_str16(path)
            }
            Self::ClipboardReply { id, result } => {
                out.write_u8(TAG_CLIP_REPLY)?;
                out.write_u64(*id)?;
                match result {
                    Ok(text) => {
                        out.write_u8(0)?;
                        out.write_str32(text)
                    }
                    Err(ClipboardError::Unavailable) => out.write_u8(1),
                    Err(ClipboardError::TooLarge) => out.write_u8(2),
                    Err(ClipboardError::Failed(msg)) => {
                        out.write_u8(3)?;
                        out.write_str16(msg)
                    }
                }
            }
            Self::ClipboardReplyBegin { id, total } => {
                out.write_u8(TAG_CLIP_REPLY_BEGIN)?;
                out.write_u64(*id)?;
                out.write_u64(*total)
            }
            Self::ClipboardReplyChunk { id, text } => {
                out.write_u8(TAG_CLIP_REPLY_CHUNK)?;
                out.write_u64(*id)?;
                out.write_str32(text)
            }
            Self::SetClipboardCancel { transfer } => {
                out.write_u8(TAG_SET_CLIP_CANCEL_CLIENT)?;
                out.write_u64(*transfer)
            }
        }
    }

    fn decode_wire(input: &mut WireReader<'_>) -> io::Result<Self> {
        match input.read_u8()? {
            TAG_HELLO => Ok(Self::Hello(read_hello(input)?)),
            TAG_BYE => Ok(Self::Bye(read_bye(input)?)),
            TAG_INPUT => Ok(Self::Input(input::read_input(input)?)),
            TAG_RESIZE => Ok(Self::Resize {
                cols: input.read_u16()?,
                rows: input.read_u16()?,
            }),
            TAG_FOCUS => Ok(Self::Focus(input.read_bool()?)),
            TAG_FRAME_ACK => Ok(Self::FrameAck {
                seq: input.read_u64()?,
            }),
            TAG_DETACH => Ok(Self::Detach),
            TAG_CLOSE => Ok(Self::Close),
            TAG_OPEN => Ok(Self::Open {
                path: input.read_str16()?,
            }),
            TAG_CLIP_REPLY => {
                let id = input.read_u64()?;
                let result = match input.read_u8()? {
                    0 => Ok(input.read_str32()?),
                    1 => Err(ClipboardError::Unavailable),
                    2 => Err(ClipboardError::TooLarge),
                    3 => Err(ClipboardError::Failed(input.read_str16()?)),
                    _ => return Err(invalid("invalid bridge ClipboardReply status")),
                };
                Ok(Self::ClipboardReply { id, result })
            }
            TAG_CLIP_REPLY_BEGIN => Ok(Self::ClipboardReplyBegin {
                id: input.read_u64()?,
                total: input.read_u64()?,
            }),
            TAG_CLIP_REPLY_CHUNK => Ok(Self::ClipboardReplyChunk {
                id: input.read_u64()?,
                text: input.read_str32()?,
            }),
            TAG_SET_CLIP_CANCEL_CLIENT => Ok(Self::SetClipboardCancel {
                transfer: input.read_u64()?,
            }),
            _ => Err(invalid("unknown bridge Client message tag")),
        }
    }
}

impl WireMessage for Server {
    fn encode_wire(&self, out: &mut WireWriter) -> io::Result<()> {
        match self {
            Self::Hello(hello) => write_hello(out, hello),
            Self::Bye(bye) => write_bye(out, bye),
            Self::Frame(f) => frame::write_frame(out, f),
            Self::SetClipboard { text } => {
                out.write_u8(TAG_SET_CLIP)?;
                out.write_str32(text)
            }
            Self::ClipboardRead { id } => {
                out.write_u8(TAG_CLIP_READ)?;
                out.write_u64(*id)
            }
            Self::SetClipboardBegin { transfer, total } => {
                out.write_u8(TAG_SET_CLIP_BEGIN)?;
                out.write_u64(*transfer)?;
                out.write_u64(*total)
            }
            Self::SetClipboardChunk { transfer, text } => {
                out.write_u8(TAG_SET_CLIP_CHUNK)?;
                out.write_u64(*transfer)?;
                out.write_str32(text)
            }
            Self::SetClipboardCancel { transfer } => {
                out.write_u8(TAG_SET_CLIP_CANCEL_SERVER)?;
                out.write_u64(*transfer)
            }
            Self::ClipboardReadCancel { id } => {
                out.write_u8(TAG_CLIP_READ_CANCEL)?;
                out.write_u64(*id)
            }
        }
    }

    fn decode_wire(input: &mut WireReader<'_>) -> io::Result<Self> {
        match input.read_u8()? {
            TAG_HELLO => Ok(Self::Hello(read_hello(input)?)),
            TAG_BYE => Ok(Self::Bye(read_bye(input)?)),
            TAG_FRAME => Ok(Self::Frame(frame::read_frame(input)?)),
            TAG_SET_CLIP => Ok(Self::SetClipboard {
                text: input.read_str32()?,
            }),
            TAG_CLIP_READ => Ok(Self::ClipboardRead {
                id: input.read_u64()?,
            }),
            TAG_SET_CLIP_BEGIN => Ok(Self::SetClipboardBegin {
                transfer: input.read_u64()?,
                total: input.read_u64()?,
            }),
            TAG_SET_CLIP_CHUNK => Ok(Self::SetClipboardChunk {
                transfer: input.read_u64()?,
                text: input.read_str32()?,
            }),
            TAG_SET_CLIP_CANCEL_SERVER => Ok(Self::SetClipboardCancel {
                transfer: input.read_u64()?,
            }),
            TAG_CLIP_READ_CANCEL => Ok(Self::ClipboardReadCancel {
                id: input.read_u64()?,
            }),
            _ => Err(invalid("unknown bridge Server message tag")),
        }
    }
}
