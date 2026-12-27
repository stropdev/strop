//! The terminal runner of the frontend conformance suite (#486): the scenario's
//! inputs go to a real PTY, `vt100` reads the screen, and each `frame` line
//! waits until the screen shows the headless text and cursor. Same scenarios
//! as tests/conformance (the bridge); see its `scenario.rs`.
use super::scenario::{first_row_difference, Observed, Op, Scenario};
use super::*;
use serde_json::Value;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

/// The bytes a terminal sends for one input.
fn bytes(input: &Value) -> Vec<u8> {
    if let Some(text) = input.get("Paste").and_then(Value::as_str) {
        return format!("\x1b[200~{text}\x1b[201~").into_bytes();
    }
    if let Some(text) = input.get("Text").and_then(Value::as_str) {
        return text.as_bytes().to_vec();
    }
    if let Some(mouse) = input.get("Mouse") {
        let (code, last) = match &mouse["kind"] {
            Value::Object(kind) => match kind.iter().next().unwrap() {
                (k, Value::String(b)) if k == "Press" || k == "Release" || k == "Drag" => {
                    let base = match b.as_str() {
                        "Left" => 0,
                        "Middle" => 1,
                        _ => 2,
                    };
                    match k.as_str() {
                        "Press" => (base, 'M'),
                        "Drag" => (base + 32, 'M'),
                        _ => (base, 'm'),
                    }
                }
                (_, Value::String(w)) => (
                    match w.as_str() {
                        "Up" => 64,
                        "Down" => 65,
                        "Left" => 66,
                        _ => 67,
                    },
                    'M',
                ),
                other => panic!("mouse {other:?}"),
            },
            other => panic!("mouse {other:?}"),
        };
        let (column, row) = (
            mouse["column"].as_u64().unwrap(),
            mouse["row"].as_u64().unwrap(),
        );
        return format!("\x1b[<{code};{};{}{last}", column + 1, row + 1).into_bytes();
    }
    let key = input
        .get("Key")
        .unwrap_or_else(|| panic!("no terminal bytes for {input}"));
    let modifiers = &key["modifiers"];
    let held = |name: &str| modifiers[name].as_bool().unwrap_or(false);
    match &key["code"] {
        Value::Object(code) => {
            let (name, value) = code.iter().next().unwrap();
            assert_eq!(name, "Char", "no terminal bytes for {key}");
            let c = value.as_str().unwrap().chars().next().unwrap();
            if held("super_key") || held("hyper") || held("meta") {
                let bits = ["shift", "alt", "control", "super_key", "hyper", "meta"]
                    .into_iter()
                    .enumerate()
                    .fold(0, |bits, (i, name)| bits | (u32::from(held(name)) << i));
                return format!("\x1b[{};{}u", u32::from(c), bits + 1).into_bytes();
            }
            let mut out = Vec::new();
            if held("alt") {
                out.push(0x1b);
            }
            if held("control") {
                // The notation parser represents Ctrl-^ as Ctrl-Shift-6.
                // Apply the control mask to the shifted character, not to 6 (Ctrl-V).
                let ch = if c == '6' && held("shift") { '^' } else { c };
                out.push(ch as u8 & 0x1f);
            } else {
                out.extend(c.to_string().into_bytes());
            }
            out
        }
        Value::String(name) => match name.as_str() {
            "Escape" => b"\x1b".to_vec(),
            "Enter" => b"\r".to_vec(),
            "Backspace" => b"\x7f".to_vec(),
            "Tab" => b"\t".to_vec(),
            "BackTab" => b"\x1b[Z".to_vec(),
            "Up" => b"\x1b[A".to_vec(),
            "Down" => b"\x1b[B".to_vec(),
            "Right" => b"\x1b[C".to_vec(),
            "Left" => b"\x1b[D".to_vec(),
            "Home" => b"\x1b[H".to_vec(),
            "End" => b"\x1b[F".to_vec(),
            "PageUp" => b"\x1b[5~".to_vec(),
            "PageDown" => b"\x1b[6~".to_vec(),
            "Delete" => b"\x1b[3~".to_vec(),
            "Insert" => b"\x1b[2~".to_vec(),
            other => panic!("no terminal bytes for key {other}"),
        },
        other => panic!("no terminal bytes for {other}"),
    }
}

/// What the PTY shows: row text (a wide glyph once, trailing blanks trimmed) and the cursor.
fn seen(tui: &Tui) -> (Vec<String>, Option<(u16, u16)>) {
    let screen = tui.screen.screen();
    let (rows, columns) = screen.size();
    let text = (0..rows)
        .map(|row| {
            let mut line = String::new();
            for column in 0..columns {
                let Some(cell) = screen.cell(row, column) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }
                let contents = cell.contents();
                line.push_str(if contents.is_empty() { " " } else { &contents });
            }
            line.trim_end().to_owned()
        })
        .collect();
    let (row, column) = screen.cursor_position();
    (text, (!screen.hide_cursor()).then_some((column, row)))
}

fn set_window_size(tui: &mut Tui, columns: u16, rows: u16) {
    let size = libc::winsize {
        ws_row: rows,
        ws_col: columns,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tui.screen.set_size(rows, columns);
    // SAFETY: the owned PTY master is live and size is initialized; the kernel
    // delivers the resize notification to the editor.
    let result = unsafe { libc::ioctl(tui.master.as_raw_fd(), libc::TIOCSWINSZ, &size) };
    assert_eq!(result, 0);
}

/// The text an OSC 52 write carried, the last one.
fn osc52(output: &[u8]) -> Option<String> {
    const OPEN: &[u8] = b"\x1b]52;c;";
    let start = output.windows(OPEN.len()).rposition(|w| w == OPEN)? + OPEN.len();
    let end = start + output[start..].iter().position(|&b| b == 7)?;
    let mut bits = 0u32;
    let mut count = 0;
    let mut decoded = Vec::new();
    for &byte in &output[start..end] {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            decoded.push((bits >> count) as u8);
        }
    }
    String::from_utf8(decoded).ok()
}

pub(crate) fn conform(name: &str) {
    let scenario = Scenario::load(name);
    scenario.conform("tui", || run(&scenario));
}

fn run(scenario: &Scenario) -> Result<(), String> {
    if scenario.bridge_only {
        return Ok(());
    }
    let project = scenario.project();
    let oracle = scenario.oracle(&project)?;
    let dirs = scenario.fresh(&project);
    let args: Vec<&str> = scenario.open.iter().map(String::as_str).collect();
    let mut tui = Tui::spawn_with_args(
        &dirs.work,
        &dirs.env.join("terminal.jsonl"),
        std::path::Path::new(env!("CARGO_BIN_EXE_strop")),
        false,
        &dirs.home(),
        std::ffi::OsStr::new("/usr/bin:/bin"),
        &args,
    );
    let ready = scenario.ready_marker();
    tui.until(|screen| screen.contains(&ready));
    let mut last: Option<Observed> = None;
    for op in &scenario.ops {
        match op {
            Op::Input(input) => tui.send(&bytes(input)),
            Op::Resize(columns, rows) => set_window_size(&mut tui, *columns, *rows),
            Op::Frame(number) => {
                let want = oracle[*number - 1].clone();
                let deadline = Instant::now() + Duration::from_secs(60);
                loop {
                    let (rows, cursor) = seen(&tui);
                    if rows.len() == want.cells.len()
                        && rows == want.rows
                        && (scenario.text_only || cursor == want.cursor)
                    {
                        break;
                    }
                    if Instant::now() >= deadline {
                        return Err(format!(
                            "frame {number}: the terminal never showed the headless frame (cursor {cursor:?}, want {:?})\n{}",
                            want.cursor,
                            first_row_difference(&want.rows, &rows)
                        ));
                    }
                    // Reads what the editor has painted, waiting at most a tick.
                    let _ = tui.until_soft(Duration::from_millis(25), |_| false);
                }
                last = Some(want);
            }
        }
    }
    scenario.check_expectations(&last.expect("a frame"))?;
    if let Some(want) = &scenario.clipboard {
        let deadline = Instant::now() + Duration::from_secs(5);
        while osc52(&tui.output).as_deref() != Some(want) && Instant::now() < deadline {
            let _ = tui.until_soft(Duration::from_millis(25), |_| false);
        }
        let got = osc52(&tui.output);
        if got.as_deref() != Some(want) {
            return Err(format!("the terminal copied {got:?}, not {want:?}"));
        }
    }
    if let Some(shape) = &scenario.cursor_style {
        // The last DECSCUSR the editor sent: 1-2 block, 3-4 underline, 5-6 bar.
        let sent = tui.output.windows(4).rev().find_map(|w| match w {
            [0x1b, b'[', n @ b'0'..=b'6', b' '] => Some(*n),
            _ => None,
        });
        let got = match sent {
            Some(b'1' | b'2') => "block",
            Some(b'3' | b'4') => "underline",
            Some(b'5' | b'6') => "bar",
            _ => "none",
        };
        if got != shape {
            return Err(format!(
                "the terminal was told cursor shape {got}, not {shape}"
            ));
        }
    }
    if scenario.mouse_capture_off {
        let at = |needle: &[u8]| tui.output.windows(needle.len()).rposition(|w| w == needle);
        let (on, off) = (at(b"\x1b[?1002h"), at(b"\x1b[?1002l"));
        if off.is_none() || off < on {
            return Err("the terminal was not told to stop reporting the mouse".into());
        }
    }
    if scenario.exits {
        tui.expect_clean_exit("the scenario quits the editor");
    }
    Ok(())
}

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        $( #[test] fn $name() { conform(stringify!($name)) } )*
        const LISTED: &[&str] = &[$(stringify!($name)),*];
    };
}

scenarios! {
    bottom_row,
    bracketed_paste_in_normal,
    changed_on_disk,
    clipboard_put,
    clipboard_yank,
    completion_trigger,
    conflict_refusal,
    conflict_resolve,
    copper_light,
    cursor_style,
    diagnostic_walk,
    edit_and_undo,
    edit_insert,
    edit_unsaved,
    folder_changes,
    frame_near_8_mib,
    hover_diagnostics,
    hover_page,
    hunk_first,
    hunk_preview_card,
    hunk_rail,
    hunk_scrollbar,
    jump_count,
    jump_trail,
    key_cards,
    list_exit,
    mouse_capture_off,
    mouse_click,
    mouse_picker_click,
    mouse_tab_click,
    mouse_wheel,
    newcomer_exits,
    notice,
    open_close,
    open_fallthrough,
    open_previous_buffer,
    open_previous_file,
    open_running,
    open_terminal,
    open_unsaved,
    paired_ink,
    paste_in_insert,
    picker_open_and_close,
    place_alternate,
    place_buffers,
    place_edit,
    place_files,
    place_line,
    place_next,
    place_number,
    place_panes,
    place_previous,
    place_reload,
    project_ambiguous,
    project_filtered,
    project_repeat,
    project_walk,
    quit_all_unsaved,
    quit_with_unsaved_buffer,
    redo,
    reference_walk,
    replace_ambiguous,
    replace_undo,
    replace_write,
    resize,
    search,
    selection_over_wide_glyph,
    split_active_bar,
    substitute_confirm,
    system_chords,
    terminal_pane,
    terminal_readonly,
    theme,
    threadline,
    visual_delete,
    wide_and_combining_glyphs,
}

#[test]
fn every_scenario_file_is_a_terminal_test() {
    assert_eq!(
        super::scenario::names(),
        LISTED,
        "list each scenarios/*.strop in `scenarios!`"
    );
}
