//! Plates (0088 §5, #1200): the regression net for the look. One file per
//! scene and size stores the character grid and, for each row, its style runs
//! by token name (`len:ink/plane+modifiers`), so a wrong glyph, colour or
//! weight fails the same way in every palette. A scene is painted in all of
//! them: the text must be the same and each cell must mean the same tokens.
//! No snapshot crate: `STROP_UPDATE_GOLDEN=1 cargo test` rewrites the files
//! under `crates/strop-view/src/golden/`. The crate version is `<version>`
//! in the grid (the help header shows it), so a release is not a change.
use std::fmt::Write;
use std::path::PathBuf;

use ratatui::buffer::{Buffer, Cell};
use ratatui::style::Modifier;
use strop_core::theme::ThemeId;

use crate::style::roles::{inks, planes, Roles};
use crate::style::Tokens;

fn plate_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/golden")
        .join(format!("{name}.plate"))
}

/// What a blank cell still shows of its modifiers.
const LINES: Modifier = Modifier::UNDERLINED
    .union(Modifier::CROSSED_OUT)
    .union(Modifier::REVERSED);

/// A blank has no ink of its own unless a line runs through it.
pub(crate) fn blank(cell: &Cell) -> bool {
    cell.symbol().trim().is_empty() && !cell.modifier.intersects(LINES)
}

/// Cells in a row that mean the same tokens.
struct Run {
    cells: usize,
    /// `None` while every cell is blank.
    ink: Option<(String, Modifier)>,
    plane: String,
}

fn runs(frames: &[(Tokens, Buffer)], y: u16) -> Result<Vec<Run>, String> {
    let (_, first) = &frames[0];
    let mut runs: Vec<Run> = Vec::new();
    for x in 0..first.area.width {
        let cell = &first[(x, y)];
        let mut ink = Roles::ANY;
        let mut plane = Roles::ANY;
        for (t, frame) in frames {
            let cell = &frame[(x, y)];
            ink = ink.and(inks(t, cell.fg, cell.bg));
            plane = plane.and(planes(t, cell.bg));
        }
        let painted = || {
            let mut out = format!("{x},{y} {:?}:", cell.symbol());
            for (t, frame) in frames {
                let cell = &frame[(x, y)];
                let _ = write!(out, " {}={:?}/{:?}", t.id.name(), cell.fg, cell.bg);
            }
            out
        };
        let plane = plane
            .plane()
            .ok_or_else(|| format!("no one token is the plane at {}", painted()))?;
        let ink = if blank(cell) {
            None
        } else {
            let role = ink
                .ink()
                .ok_or_else(|| format!("no one token is the ink at {}", painted()))?;
            Some((role, cell.modifier))
        };
        match runs.last_mut().filter(|run| {
            run.plane == plane && (ink.is_none() || run.ink.is_none() || run.ink == ink)
        }) {
            Some(run) => {
                run.cells += 1;
                run.ink = run.ink.take().or(ink);
            }
            None => runs.push(Run {
                cells: 1,
                ink,
                plane,
            }),
        }
    }
    Ok(runs)
}

fn modifiers(modifier: Modifier) -> String {
    [
        (Modifier::BOLD, "+b"),
        (Modifier::ITALIC, "+i"),
        (Modifier::UNDERLINED, "+u"),
        (Modifier::CROSSED_OUT, "+s"),
        (Modifier::DIM, "+d"),
        (Modifier::REVERSED, "+r"),
    ]
    .into_iter()
    .filter(|(flag, _)| modifier.contains(*flag))
    .map(|(_, name)| name)
    .collect()
}

/// The grid as text, a blank line, then one line of style runs per row.
fn serialize(frames: &[(Tokens, Buffer)]) -> Result<String, String> {
    let (_, first) = &frames[0];
    let text = crate::grid_text(first, first.area.height);
    for (t, frame) in frames {
        if crate::grid_text(frame, frame.area.height) != text {
            return Err(format!("{} paints other text", t.id.name()));
        }
    }
    let mut out = text.replace(env!("CARGO_PKG_VERSION"), "<version>");
    for y in 0..first.area.height {
        let _ = write!(out, "\n{y:>3}:");
        for run in runs(frames, y)? {
            let (ink, modifier) = run
                .ink
                .unwrap_or_else(|| ("-".to_owned(), Modifier::empty()));
            let _ = write!(
                out,
                " {}:{ink}/{}{}",
                run.cells,
                run.plane,
                modifiers(modifier)
            );
        }
    }
    out.push('\n');
    Ok(out)
}

/// Paint a scene in every palette and compare it with its plate; with
/// `STROP_UPDATE_GOLDEN=1` the file is (re)written instead. Returns the
/// default palette's frame.
pub(crate) fn assert_plate(name: &str, mut paint: impl FnMut(ThemeId) -> Buffer) -> Buffer {
    let mut frames = ThemeId::ALL.map(|id| (Tokens::new(id), paint(id)));
    for (t, frame) in &frames {
        crate::audit::assert_frame(name, t, frame);
    }
    let actual = serialize(&frames).unwrap_or_else(|error| panic!("plate {name}: {error}"));
    let path = plate_path(name);
    if std::env::var_os("STROP_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &actual).expect("write the plate");
    } else {
        compare(name, &path, &actual);
    }
    std::mem::take(&mut frames[0].1)
}

fn compare(name: &str, path: &std::path::Path, actual: &str) {
    let expected = std::fs::read_to_string(path).unwrap_or_else(|error| {
        panic!(
            "missing plate {}: {error}\nrun with STROP_UPDATE_GOLDEN=1 to record it",
            path.display()
        )
    });
    if expected == actual {
        return;
    }
    let mismatch = expected
        .lines()
        .zip(actual.lines())
        .enumerate()
        .find(|(_, (want, got))| want != got)
        .map(|(index, (want, got))| format!("line {}:\n  want: {want}\n  got:  {got}", index + 1))
        .unwrap_or_else(|| "line counts differ".to_owned());
    panic!(
        "plate {name} differs ({})\n{mismatch}\n\nfull frame:\n{}\nrun with STROP_UPDATE_GOLDEN=1 to accept",
        path.display(),
        actual.split("\n\n").next().unwrap_or_default()
    );
}
