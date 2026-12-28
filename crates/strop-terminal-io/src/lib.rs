//! Terminal I/O (#532): the in-process PTY, the pinned libghostty-vt
//! emulator and the session threads, behind the `strop-terminal` port.
//! Every session's PTY runs in this process (0090 §4): a local shell
//! directly, a remote one as `ssh -tt` on the endpoint's multiplexed
//! connection. [`LocalHost`] is the [`Host`] the presentation installs.
#![deny(unreachable_pub)]
use std::ffi::OsString;
use std::path::PathBuf;
use strop_terminal::{
    launch::Launch,
    port::{Host, Session, Start},
    Error,
};

mod client;
mod local;
mod pty;
pub mod service;
mod transport;
mod vt;

#[cfg(test)]
mod host_tests;

/// Starts sessions on this machine's PTYs.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalHost;

/// Starts sessions on this machine's PTYs using a startup-minted
/// [`tauten::cap::MonotonicClock`] capability (#1187, TAU-S050).
#[derive(Debug, Clone, Copy)]
pub struct CappedHost {
    clock: tauten::cap::MonotonicClock,
}

impl CappedHost {
    pub const fn new(clock: tauten::cap::MonotonicClock) -> Self {
        Self { clock }
    }

    pub const fn clock(&self) -> tauten::cap::MonotonicClock {
        self.clock
    }
}

impl Host for CappedHost {
    fn shell(&self, directory: PathBuf, command: Option<OsString>) -> Launch {
        LocalHost.shell(directory, command)
    }

    fn start(&self, request: Start) -> Result<Box<dyn Session>, Error> {
        LocalHost.start(request)
    }
}

impl Host for LocalHost {
    fn shell(&self, directory: PathBuf, command: Option<OsString>) -> Launch {
        let program = std::env::var_os("SHELL")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "/bin/sh".into());
        let arguments = command.map_or_else(Vec::new, |command| vec!["-c".into(), command]);
        let mut environment: Vec<_> = std::env::vars_os()
            .filter(|(name, _)| {
                name != "TERM"
                    && name != "TERM_PROGRAM"
                    && name != "TERM_PROGRAM_VERSION"
                    && name != "COLORTERM"
            })
            .collect();
        environment.extend([
            ("TERM".into(), "xterm-256color".into()),
            ("TERM_PROGRAM".into(), "strop".into()),
            (
                "TERM_PROGRAM_VERSION".into(),
                env!("CARGO_PKG_VERSION").into(),
            ),
            ("COLORTERM".into(), "truecolor".into()),
        ]);
        Launch {
            program,
            arguments,
            directory,
            environment,
        }
    }

    fn start(&self, request: Start) -> Result<Box<dyn Session>, Error> {
        let notify = request.notify;
        let service = service::Service::start(
            request.session,
            request.target,
            request.launch,
            request.geometry,
            request.keyboard,
            request.palette,
            move |session| notify(session),
        )?;
        Ok(Box::new(service))
    }
}
