//! Self-delimiting JSON. Clean EOF is distinct from a truncated packet.
use crate::wirelog::{Describe, Dir, WireLog};
use serde::{de::DeserializeOwned, Serialize};
use std::io::{self, Read, Write};

pub const MAX_PAYLOAD: usize = 8 << 20;
fn too_large() -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, "bridge message exceeds 8 MiB")
}
/// A length that does not fit the four-byte header is too large, whatever the platform.
fn too_wide(error: std::num::TryFromIntError) -> io::Error {
    io::Error::new(io::ErrorKind::FileTooLarge, error)
}
struct Packet(Vec<u8>);
impl Write for Packet {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_PAYLOAD.saturating_add(4) {
            return Err(too_large());
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
pub fn encode(message: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut packet = Packet(vec![0; 4]);
    serde_json::to_writer(&mut packet, message)?;
    let len = u32::try_from(packet.0.len().saturating_sub(4)).map_err(too_wide)?;
    let Some(header) = packet.0.get_mut(..4) else {
        return Err(too_large());
    };
    header.copy_from_slice(&len.to_le_bytes());
    Ok(packet.0)
}
pub fn send(output: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    output.write_all(&encode(message)?)?;
    output.flush()
}
pub fn receive<M: DeserializeOwned>(input: &mut impl Read) -> io::Result<Option<M>> {
    let mut header = [0; 4];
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
    if len > MAX_PAYLOAD {
        return Err(too_large());
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

/// `encode`, and the message goes into the wire log (the moment it is queued).
pub fn encode_logged(message: &(impl Serialize + Describe), log: &WireLog) -> io::Result<Vec<u8>> {
    let bytes = encode(message)?;
    log.record(Dir::Send, message)?;
    Ok(bytes)
}
pub fn send_logged(
    output: &mut impl Write,
    message: &(impl Serialize + Describe),
    log: &WireLog,
) -> io::Result<()> {
    output.write_all(&encode_logged(message, log)?)?;
    output.flush()
}
/// `receive`, and the message, or the end of input, goes into the wire log.
pub fn receive_logged<M: DeserializeOwned + Describe>(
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
