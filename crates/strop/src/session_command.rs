//! `strop session serve | attach | list | stop` (docs/specs/bridge.md, "Detach and reattach").
//! The socket protocol, the loop and the other commands are `strop-server`'s; this is the part
//! that starts processes.
use crate::{cli::SessionCommand, terminal};
use std::{
    error::Error,
    io::{self, IsTerminal, Write},
    path::Path,
    process::Stdio,
};
use strop_server::{
    config::ThemeId, Bound, HostCaps, Listed, Probe, Programs, SessionDir, Startup, StopOutcome,
};
use tauten::cap::MonotonicClock;

/// Run one `session` command. `serve` is the editor in this process, behind a socket, until
/// it quits; the others only talk to a server.
pub(crate) fn run(
    command: SessionCommand,
    theme_flag: Option<ThemeId>,
    bridge_log: Option<&Path>,
    caps: &HostCaps,
) -> Result<(), Box<dyn Error>> {
    let dir = SessionDir::for_current_user(caps.env.runtime_dir.as_deref(), caps.files)?;
    match command {
        SessionCommand::Serve {
            name,
            path,
            readonly,
        } => {
            // Bound before the editor is built: a second `serve` of one name fails at once,
            // and the socket of a dead server is reported and replaced.
            let bound = Bound::bind(&dir, &name)?;
            if bound.removed_stale {
                eprintln!("strop: removed the stale socket of session {name:?}");
            }
            eprintln!(
                "strop: session {name:?} listening on {}",
                bound.socket().display()
            );
            let startup = Startup {
                path,
                readonly,
                stdin: false,
                theme: theme_flag,
                caps: caps.clone(),
            };
            strop_server::serve_session(startup, bound, bridge_log.map(Path::to_path_buf))?;
        }
        SessionCommand::Attach { name, path } => {
            let start = || {
                spawn_server(
                    &caps.programs,
                    &name,
                    path.as_ref().and_then(|p| p.local_path()),
                )
            };
            if io::stdin().is_terminal() && io::stdout().is_terminal() {
                let note = |note: &str| eprintln!("strop: {note}");
                let stream = strop_server::connect_session(&dir, &name, start, note, caps.clock)?;
                terminal::bridge_client::run_stream(stream.try_clone()?, stream, caps)?;
            } else {
                strop_server::attach(
                    &dir,
                    &name,
                    start,
                    |note| eprintln!("strop: {note}"),
                    caps.clock,
                    io::stdin(),
                    io::stdout(),
                )?;
            }
        }
        SessionCommand::List => print_list(&dir, &mut io::stdout().lock())?,
        SessionCommand::Stop { name, force } => stop(&dir, &name, force, caps.clock)?,
    }
    Ok(())
}

/// Start `strop session serve NAME [FILE]` with no terminal, in a process group of its own
/// (a Ctrl-C at the attaching terminal does not reach it).
fn spawn_server(programs: &Programs, name: &str, file: Option<&Path>) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    let mut server = programs.command(std::env::current_exe()?)?;
    server
        .args(["session", "serve", name])
        .args(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(drop)
}

fn print_list(dir: &SessionDir, out: &mut impl Write) -> io::Result<()> {
    for Listed { name, probe } in strop_server::list(dir)? {
        match probe {
            Probe::Running {
                pid,
                started,
                attached,
            } => writeln!(
                out,
                "{name}\tpid {pid}\tstarted {}\t{}",
                utc(started),
                if attached { "attached" } else { "detached" }
            )?,
            Probe::Stale => eprintln!("strop: removed the stale socket of session {name:?}"),
            Probe::Absent => {}
        }
    }
    Ok(())
}

fn stop(
    dir: &SessionDir,
    name: &str,
    force: bool,
    clock: MonotonicClock,
) -> Result<(), Box<dyn Error>> {
    match strop_server::stop(dir, name, force, clock)? {
        StopOutcome::Stopped => Ok(()),
        StopOutcome::Refused(reason) => Err(format!(
            "session {name:?} was not stopped: {reason}; `strop session stop --force {name}` quits anyway"
        )
        .into()),
        StopOutcome::Absent => Err(format!("no session named {name:?}").into()),
        StopOutcome::Stale => {
            Err(format!("session {name:?} was not running; removed its stale socket").into())
        }
    }
}

/// `1970-01-01 00:00:00 UTC` for Unix seconds.
fn utc(seconds: u64) -> String {
    let days = i64::try_from(seconds.div_euclid(86_400)).unwrap_or(0);
    let rest = seconds.rem_euclid(86_400);
    // Days since the epoch to a civil date (Howard Hinnant's algorithm).
    let z = days.saturating_add(719_468);
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1_460 + day_of_era / 36_524
        - day_of_era / 146_096)
        .div_euclid(365);
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2).div_euclid(153);
    let day = day_of_year - (153 * month_index + 2).div_euclid(5) + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::utc;

    #[test]
    fn unix_seconds_become_a_utc_timestamp() {
        assert_eq!(utc(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(utc(951_782_400 + 86_399), "2000-02-29 23:59:59 UTC");
        assert_eq!(utc(1_766_188_800), "2025-12-20 00:00:00 UTC");
    }
}
