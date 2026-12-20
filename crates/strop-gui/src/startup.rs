//! Startup failures in plain words. No Windows or WSL types here, so the
//! decisions are tested without either: the platform layer runs one probe and
//! hands its exit code and output to `classify`.
//!
//! The probe runs a fixed script with `wsl.exe --exec sh -c`; the settings are
//! arguments to it, never part of a command line (`--exec` also runs no login
//! shell, so `~/.local/bin` is not on `PATH`, which is why the editor has to be
//! looked up). One probe, not "launch the `~/.local/bin` path and fall back":
//! it settles the user, the directory and the command before the editor starts,
//! so a failure of the editor itself is never mistaken for a missing command.

pub const DEFAULT_COMMAND: &str = "strop";
pub const INSTALL_COMMAND: &str = "curl -fsSL https://strop.dev/install.sh | sh";
pub const NO_CWD: i32 = 3;
pub const NO_COMMAND: i32 = 4;

/// Arguments: the `cwd` setting, the `strop` setting, and `1` when the command
/// is the unconfigured default (so `~/.local/bin` is tried too). Prints the
/// command to run.
pub const PROBE: &str = r#"d=$1; s=$2
case $d in
  "~") d=$HOME;;
  "~/"*) d=$HOME/${d#"~/"};;
esac
case $d in
  *:*|*\\*) ;;
  *) [ -d "$d" ] || exit 3;;
esac
command -v "$s" && exit 0
if [ "$3" = 1 ] && [ -x "$HOME/.local/bin/$s" ]; then echo "$HOME/.local/bin/$s"; exit 0; fi
exit 4"#;

pub struct Settings<'a> {
    pub cwd: &'a str,
    pub strop: &'a str,
    pub user: Option<&'a str>,
}
impl Settings<'_> {
    pub fn is_default_command(&self) -> bool {
        self.strop == DEFAULT_COMMAND
    }
}

/// What the probe reported.
pub struct Probe<'a> {
    pub code: Option<i32>,
    pub stdout: &'a str,
    pub stderr: &'a str,
}

/// The command to run, or the message to show.
pub fn classify(settings: &Settings, probe: &Probe) -> Result<String, String> {
    let details = probe.stderr.trim();
    match probe.code {
        Some(0) => {
            let command = probe.stdout.lines().next().unwrap_or("").trim();
            if command.is_empty() {
                Err(no_command(settings, details))
            } else {
                Ok(command.into())
            }
        }
        Some(NO_CWD) => Err(with_details(
            format!(
                "The directory {:?} from gui.toml does not exist in WSL. Fix `cwd` in {} or create the directory.",
                settings.cwd,
                SETTINGS_PATH
            ),
            details,
        )),
        Some(NO_COMMAND) => Err(no_command(settings, details)),
        _ if details.contains("getpwnam") => Err(with_details(
            format!(
                "WSL has no user {:?}. Fix `user` in {} or remove it to use the default user.",
                settings.user.unwrap_or(""),
                SETTINGS_PATH
            ),
            details,
        )),
        _ => Err(with_details(
            "WSL could not run the editor probe. Check that the distribution starts: run `wsl.exe` in a terminal.".into(),
            details,
        )),
    }
}
const SETTINGS_PATH: &str = "%APPDATA%\\strop\\gui.toml";

fn no_command(settings: &Settings, details: &str) -> String {
    let tried = if settings.is_default_command() {
        format!("{:?} and ~/.local/bin/{}", settings.strop, settings.strop)
    } else {
        format!("{:?}", settings.strop)
    };
    with_details(
        format!(
            "strop is not installed in WSL (tried {tried}). Run this inside WSL: {INSTALL_COMMAND}. \
             If it is installed elsewhere, set `strop` to its full path in {SETTINGS_PATH}."
        ),
        details,
    )
}

/// The plain sentence first, the raw text after it.
pub fn with_details(message: String, details: &str) -> String {
    if details.is_empty() {
        message
    } else {
        format!("{message}\n\nDetails: {details}")
    }
}

/// A session that ended with `reason` (the client's own wording) and the
/// child's stderr `tail`. A strop older than 0.81 has no `--ui-stdio`.
pub fn explain_exit(reason: &str, status: &str, command: &str, tail: &str) -> String {
    if tail.contains("--ui-stdio") && tail.to_ascii_lowercase().contains("unknown option") {
        return with_details(
            "strop in WSL is older than 0.81; run `strop update` or install.sh inside WSL.".into(),
            tail,
        );
    }
    with_details(format!("{reason} (editor {command:?}, WSL {status})"), tail)
}

#[cfg(test)]
mod tests {
    use super::*;
    const S: Settings = Settings {
        cwd: "~/proj",
        strop: "strop",
        user: Some("bob"),
    };
    fn probe(code: i32, stdout: &'static str, stderr: &'static str) -> Probe<'static> {
        Probe {
            code: Some(code),
            stdout,
            stderr,
        }
    }
    #[test]
    fn a_found_command_is_returned_as_printed() {
        assert_eq!(
            classify(&S, &probe(0, "/home/a/.local/bin/strop\n", "")),
            Ok("/home/a/.local/bin/strop".into())
        );
    }
    #[test]
    fn a_missing_command_names_what_was_tried_and_the_install_command() {
        let m = classify(&S, &probe(NO_COMMAND, "", "")).unwrap_err();
        assert!(
            m.contains("not installed") && m.contains("~/.local/bin/strop"),
            "{m}"
        );
        assert!(m.contains(INSTALL_COMMAND) && m.contains("gui.toml"), "{m}");
        let custom = Settings {
            strop: "/opt/s",
            ..S
        };
        let m = classify(&custom, &probe(NO_COMMAND, "", "")).unwrap_err();
        assert!(m.contains("\"/opt/s\"") && !m.contains(".local/bin"), "{m}");
        assert!(!m.contains("Relay"), "{m}");
    }
    #[test]
    fn a_missing_directory_is_named_and_the_relay_text_follows() {
        let m = classify(&S, &probe(NO_CWD, "", "raw")).unwrap_err();
        assert!(m.starts_with("The directory \"~/proj\""), "{m}");
        assert!(m.ends_with("Details: raw"), "{m}");
    }
    #[test]
    fn an_unknown_user_is_named_in_plain_words() {
        let raw = "<3>WSL (1 - Relay) ERROR: getpwnam(bob) failed 17";
        let m = classify(
            &S,
            &Probe {
                code: Some(-1),
                stdout: "",
                stderr: raw,
            },
        )
        .unwrap_err();
        assert!(m.starts_with("WSL has no user \"bob\""), "{m}");
        assert!(m.ends_with(raw), "{m}");
    }
    #[test]
    fn anything_else_keeps_the_raw_text_out_of_the_first_line() {
        let m = classify(
            &S,
            &Probe {
                code: None,
                stdout: "",
                stderr: "boom",
            },
        )
        .unwrap_err();
        assert!(
            m.lines().next().unwrap().starts_with("WSL could not run"),
            "{m}"
        );
        assert!(m.contains("Details: boom"));
    }
    #[test]
    fn an_old_strop_maps_to_the_update_step() {
        let m = explain_exit(
            "expected strop Hello",
            "exit code: 1",
            "strop",
            "strop: unknown option: --ui-stdio",
        );
        assert!(
            m.starts_with("strop in WSL is older than 0.81; run `strop update`"),
            "{m}"
        );
        assert!(m.contains("install.sh"));
    }
    #[test]
    fn other_exits_lead_with_the_reason() {
        let m = explain_exit("child exited early", "exit code: 2", "strop", "oops");
        assert!(m.starts_with("child exited early (editor \"strop\""), "{m}");
        assert!(m.ends_with("Details: oops"));
    }
}
