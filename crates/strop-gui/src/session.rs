//! One reader owns the child's output. The UI applies frames before acking;
//! only the independent writer may wait for the child to consume an input.
use crate::{grid::Grid, platform, settings::Settings};
use std::{
    ffi::OsString,
    io::{self, BufReader, Read, Write},
    sync::mpsc,
    thread,
};
use strop_bridge::{Client, ClipboardError, Frame, PROTOCOL, Server, codec};

pub enum Update {
    Frame(Frame),
    ClipboardRead(u64),
    Quit,
    Error(String),
}
pub fn start(
    settings: Settings,
    operand: Option<OsString>,
    inputs: mpsc::Receiver<Client>,
    events: async_channel::Sender<Update>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let result = run(settings, operand, inputs, &events);
        let _ = events.send_blocking(match result {
            Ok(()) => Update::Quit,
            Err(e) => Update::Error(e),
        });
    })
}
fn run(
    settings: Settings,
    operand: Option<OsString>,
    inputs: mpsc::Receiver<Client>,
    events: &async_channel::Sender<Update>,
) -> Result<(), String> {
    let mut child = platform::launch(&settings, operand)?;
    let mut stderr = child.stderr.take().ok_or("missing WSL stderr")?;
    let tail = thread::spawn(move || -> io::Result<String> {
        let mut tail = Vec::new();
        let mut buf = [0; 2048];
        loop {
            let n = stderr.read(&mut buf)?;
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            tail.drain(..tail.len().saturating_sub(8192));
        }
        Ok(String::from_utf8_lossy(&tail).trim().into())
    });
    let reader = BufReader::new(child.stdout.take().ok_or("missing WSL stdout")?);
    let writer = child.stdin.take().ok_or("missing WSL stdin")?;
    let result = drive(reader, writer, inputs, events);
    // A malformed peer can keep its stdin open after the reader has failed.
    // Don't wait forever for its writer to drain; this is not the normal Close path.
    if result.is_err() && child.try_wait().map_err(|e| e.to_string())?.is_none() {
        child.kill().map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let tail = tail
        .join()
        .map_err(|error| format!("WSL stderr reader stopped: {error}"))?
        .map_err(|e| e.to_string())?;
    if result.is_err() || !status.success() {
        return Err(format!(
            "{} (WSL {status}; editor {:?}). {}",
            result.err().unwrap_or_else(|| "child exited early".into()),
            settings.strop,
            tail
        ));
    }
    Ok(())
}
fn drive(
    mut reader: impl Read,
    mut writer: impl Write + Send + 'static,
    inputs: mpsc::Receiver<Client>,
    events: &async_channel::Sender<Update>,
) -> Result<(), String> {
    negotiate(&mut reader, &mut writer)?;
    {
        let errors = events.clone();
        thread::spawn(move || {
            for msg in inputs {
                if let Err(e) = codec::send(&mut writer, &msg) {
                    let _ = errors.send_blocking(Update::Error(format!("WSL input: {e}")));
                    return;
                }
                if matches!(msg, Client::Close) {
                    return;
                }
            }
        });
        loop {
            match codec::receive(&mut reader).map_err(|e| e.to_string())? {
                Some(Server::Frame(f)) => {
                    let _ = events.send_blocking(Update::Frame(f));
                }
                Some(Server::ClipboardRead { id }) => {
                    let _ = events.send_blocking(Update::ClipboardRead(id));
                }
                Some(Server::SetClipboard { .. }) => {} // Native clipboard is #399. Never log its content.
                Some(Server::Bye { reason }) if reason == "editor quit" => return Ok(()),
                Some(Server::Bye { reason }) => return Err(reason),
                Some(Server::Hello { .. }) => return Err("unexpected second Hello".into()),
                None => return Err("WSL exited without Bye".into()),
            }
        }
    }
}
#[cfg(test)]
mod tests;
fn negotiate(r: &mut impl Read, w: &mut impl Write) -> Result<(), String> {
    codec::send(w, &Client::Hello { protocol: PROTOCOL }).map_err(|e| e.to_string())?;
    match codec::receive(r).map_err(|e| e.to_string())? {
        Some(Server::Hello { protocol, .. }) => {
            if let Some(reason) = strop_bridge::mismatch(protocol) {
                codec::send(
                    w,
                    &Client::Bye {
                        reason: reason.clone(),
                    },
                )
                .map_err(|e| e.to_string())?;
                Err(format!(
                    "{reason}; run install.sh inside WSL to update strop"
                ))
            } else {
                Ok(())
            }
        }
        Some(Server::Bye { reason }) => Err(reason),
        _ => Err("expected strop Hello; check the strop path in gui.toml".into()),
    }
}
pub fn apply(grid: &mut Grid, update: Update) -> Result<Option<Client>, String> {
    match update {
        Update::Frame(frame) => grid.apply(frame).map(Some),
        Update::ClipboardRead(id) => Ok(Some(Client::ClipboardReply {
            id,
            result: Err(ClipboardError::Unavailable),
        })),
        Update::Error(e) => Err(e),
        Update::Quit => Ok(None),
    }
}
