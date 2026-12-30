//! The default `+`/`*` provider: the Wayland then X11 helper programs.
//! Installed on the editor at startup; the engine itself spawns nothing.

use crate::editor::ClipboardSource;
use strop_core::worker::{FailureKind, Outcome};
use strop_host::cap::Programs;

/// Try the Wayland then X11 helpers; report failures rather than treating
/// a missing or broken helper as an empty clipboard.
pub(super) struct SystemClipboard(pub(super) Programs);

impl ClipboardSource for SystemClipboard {
    fn read(&self) -> Outcome<String> {
        let providers: [(&str, &[&str]); 3] = [
            ("wl-paste", &[]),
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
        ];
        let mut failed = Vec::new();
        for (cmd, args) in providers {
            let output = match self.0.command(cmd).and_then(|mut command| {
                command
                    .args(args)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .output()
            }) {
                Ok(output) => output,
                // not installed: the next provider gets its chance
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => {
                    return Outcome::failed(FailureKind::Spawn, format!("{cmd}: {error}"));
                }
            };
            if !output.status.success() {
                failed.push(format!("{cmd}: exited {}", output.status));
                continue;
            }
            return match String::from_utf8(output.stdout) {
                Ok(text) => Outcome::Success(text),
                Err(error) => Outcome::failed(
                    FailureKind::Io,
                    format!("{cmd}: clipboard is not UTF-8: {error}"),
                ),
            };
        }
        let mut message = String::from("no clipboard provider succeeded");
        if !failed.is_empty() {
            message.push_str(&format!(" ({})", failed.join("; ")));
        }
        Outcome::failed(FailureKind::Unavailable, message)
    }
}
