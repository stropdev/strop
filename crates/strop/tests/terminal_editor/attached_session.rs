//! Interactive terminal session tests (#1095, #1100): `strop session attach` in a real PTY,
//! `:detach` inside and outside a session, take-over between terminal and pipe clients, and
//! closing the PTY without ending the session.
use super::*;
use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use strop_bridge::{codec, input::*, ByeKind, Capability, Client, Hello, Server, PROTOCOL};

struct Serve {
    child: Child,
}
impl Serve {
    fn start(work: &Path, home: &Path, name: &str) -> Self {
        let run = home.join("run");
        fs::create_dir_all(&run).unwrap();
        let mut child = Command::new(strop_binary())
            .current_dir(work)
            .env_clear()
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("XDG_RUNTIME_DIR", &run)
            .env("PATH", "/usr/bin:/bin")
            .args(["session", "serve", name])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(child.stderr.as_mut().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert!(line.contains("listening"), "serve said {line:?}");
        Self { child }
    }
}
impl Drop for Serve {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn session_list(work: &Path, home: &Path) -> String {
    let output = Command::new(strop_binary())
        .current_dir(work)
        .env_clear()
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("PATH", "/usr/bin:/bin")
        .args(["session", "list"])
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn spawn_attach_pty(work: &Path, home: &Path, name: &str) -> Tui {
    Tui::spawn_with_args(
        work,
        &home.join("attach.jsonl"),
        &strop_binary(),
        false,
        home,
        std::ffi::OsStr::new("/usr/bin:/bin"),
        &["session", "attach", name],
    )
}

#[test]
fn session_attach_in_pty_renders_editor_and_detaches_via_ex_detach() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    let home = dir.path().join("home");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(home.join("config")).unwrap();
    fs::create_dir_all(home.join("state")).unwrap();
    let _serve = Serve::start(&work, &home, "pty-work");

    let mut tui = spawn_attach_pty(&work, &home, "pty-work");
    tui.until(|screen| screen.contains("NORMAL"));
    tui.send(b"ihello_from_pty\x1b");
    tui.until(|screen| screen.contains("hello_from_pty") && screen.contains("NORMAL"));
    tui.send(b":detach\r");
    tui.expect_clean_exit(":detach exits the attached terminal client cleanly");

    let listed = session_list(&work, &home);
    assert!(
        listed.contains("pty-work") && listed.contains("detached"),
        "expected detached session in list, got: {listed:?}"
    );

    // Reattach in a fresh PTY: buffer and undo history survived.
    let mut second = spawn_attach_pty(&work, &home, "pty-work");
    second.until(|screen| screen.contains("hello_from_pty"));
    second.send(b"u");
    second.until(|screen| !screen.contains("hello_from_pty"));
    second.send(b":qa!\r");
    second.expect_clean_exit(":qa! ends the session");
}

#[test]
fn detach_outside_a_session_is_refused_and_leaves_editor_running() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    let home = dir.path().join("home");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(home.join("config")).unwrap();
    fs::create_dir_all(home.join("state")).unwrap();
    fs::write(work.join("note.txt"), "stay here\n").unwrap();

    let mut tui = Tui::spawn_with_args(
        &work,
        &home.join("local.jsonl"),
        &strop_binary(),
        false,
        &home,
        std::ffi::OsStr::new("/usr/bin:/bin"),
        &["note.txt"],
    );
    tui.until(|screen| screen.contains("stay here"));
    tui.send(b":detach\r");
    tui.until(|screen| screen.contains("not in a session"));
    tui.send(b":q!\r");
    tui.expect_clean_exit("editor kept running after refused :detach");
}

#[test]
fn pipe_client_takes_over_from_terminal_client_and_vice_versa() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    let home = dir.path().join("home");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(home.join("config")).unwrap();
    fs::create_dir_all(home.join("state")).unwrap();
    let _serve = Serve::start(&work, &home, "handoff");

    let mut first = spawn_attach_pty(&work, &home, "handoff");
    first.until(|screen| screen.contains("NORMAL"));
    first.send(b"ifrom_tui \x1b");
    first.until(|screen| screen.contains("from_tui") && screen.contains("NORMAL"));

    // A pipe client attaches and displaces the terminal client.
    let mut pipe = Command::new(strop_binary())
        .current_dir(&work)
        .env_clear()
        .env("HOME", &home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("PATH", "/usr/bin:/bin")
        .args(["session", "attach", "handoff"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe_out = BufReader::new(pipe.stdout.take().unwrap());
    let mut pipe_in = pipe.stdin.take().unwrap();
    assert!(matches!(
        codec::receive::<Server>(&mut pipe_out).unwrap(),
        Some(Server::Hello(Hello {
            protocol: PROTOCOL,
            ..
        }))
    ));
    codec::send(
        &mut pipe_in,
        &Client::Hello(Hello::local(&[Capability::Detach])),
    )
    .unwrap();
    codec::send(&mut pipe_in, &Client::Resize { cols: 80, rows: 24 }).unwrap();

    // Displaced terminal client exits cleanly and prints "attached elsewhere".
    first.expect_clean_exit("displaced terminal client exits 0");
    let raw = String::from_utf8_lossy(&first.output);
    assert!(
        raw.contains("attached elsewhere"),
        "expected 'attached elsewhere' notice, got: {raw:?}"
    );

    // Pipe client edits the buffer, then a second terminal client takes over from it.
    for ch in "afrom_pipe\x1b".chars() {
        let code = if ch == '\x1b' {
            KeyCode::Escape
        } else {
            KeyCode::Char(ch)
        };
        codec::send(
            &mut pipe_in,
            &Client::Input(Input::Key(KeyEvent {
                code,
                modifiers: Default::default(),
                kind: KeyKind::Press,
                state: Default::default(),
            })),
        )
        .unwrap();
    }
    let mut mirror = strop_bridge::frames::Mirror::new();
    loop {
        match codec::receive::<Server>(&mut pipe_out).unwrap() {
            Some(Server::Frame(frame)) => {
                let seq = mirror.apply(frame).unwrap();
                codec::send(&mut pipe_in, &Client::FrameAck { seq }).unwrap();
                if (0..mirror.rows().len()).any(|r| mirror.row_text(r).contains("from_pipe")) {
                    break;
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    let mut second = spawn_attach_pty(&work, &home, "handoff");
    second.until(|screen| screen.contains("from_tui") && screen.contains("from_pipe"));
    loop {
        match codec::receive::<Server>(&mut pipe_out).unwrap() {
            Some(Server::Frame(frame)) => {
                let seq = mirror.apply(frame).unwrap();
                let _ = codec::send(&mut pipe_in, &Client::FrameAck { seq });
            }
            Some(Server::Bye(bye)) => {
                assert_eq!(bye.kind, ByeKind::Detached);
                assert_eq!(bye.detail, "attached elsewhere");
                break;
            }
            other => panic!("expected Bye(Detached), got {other:?}"),
        }
    }
    let _ = pipe.wait();
    second.send(b":qa!\r");
    second.expect_clean_exit("session ended cleanly");
}

#[test]
fn closing_pty_detaches_without_ending_session() {
    let dir = tempfile::tempdir().unwrap();
    let work = dir.path().join("work");
    let home = dir.path().join("home");
    fs::create_dir_all(&work).unwrap();
    fs::create_dir_all(home.join("config")).unwrap();
    fs::create_dir_all(home.join("state")).unwrap();
    let _serve = Serve::start(&work, &home, "pty-drop");

    {
        let mut tui = spawn_attach_pty(&work, &home, "pty-drop");
        tui.until(|screen| screen.contains("NORMAL"));
        tui.send(b"isurvives_drop\x1b");
        tui.until(|screen| screen.contains("survives_drop") && screen.contains("NORMAL"));
        // Drop PTY client abruptly (kills attach process / closes PTY).
    }
    std::thread::sleep(Duration::from_millis(50));
    let listed = session_list(&work, &home);
    assert!(
        listed.contains("pty-drop"),
        "session should outlive dropped PTY client: {listed:?}"
    );

    let mut second = spawn_attach_pty(&work, &home, "pty-drop");
    second.until(|screen| screen.contains("survives_drop"));
    second.send(b":qa!\r");
    second.expect_clean_exit("session ended cleanly");
}
