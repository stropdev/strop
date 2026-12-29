//! Both halves of the bridge frame machine: `Frames` (sender, #1099) and `Mirror` (receiver, #1097).
//!
//! A frame carries whole changed rows encoded with a per-frame deduplicated `StyleEntry`
//! dictionary and `StyledSpan`s (with blank RLE), diffed against the **last frame sent**.
//! Up to `FRAME_CAP` frames may be unacknowledged while their encoded wire bytes stay under
//! `BYTE_BUDGET`; a single frame is always allowed when nothing is in flight.
use super::{CellSpan, CursorStyle, Facts, Focus, Frame, StyleEntry, StyledSpan, Title, MAX_CELLS};
use std::{
    collections::{HashMap, VecDeque},
    fmt, io,
};

/// Maximum unacknowledged frames in flight when bytes stay below `BYTE_BUDGET` (#1099).
pub const FRAME_CAP: usize = 8;
/// Soft byte budget for unacknowledged frames in flight (32 KiB, #1099).
/// A frame is always allowed when nothing is in flight, even if it exceeds this budget.
pub const BYTE_BUDGET: usize = 32 << 10;

/// A full painted grid on the server (`Frames`) with resolved `StyleEntry` spans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    pub size: (u16, u16),
    pub rows: Vec<Vec<CellSpan>>,
    pub cursor: Option<(u16, u16)>,
    pub cursor_style: CursorStyle,
    pub focus: Focus,
    pub text_input: bool,
    /// Already limited to the agreed capabilities (`Facts::only`).
    pub facts: Facts,
}

#[derive(Default)]
pub struct Frames {
    last_sent: Option<Grid>,
    in_flight: VecDeque<(u64, usize)>,
    in_flight_bytes: usize,
    pending: Option<Grid>,
    full: bool,
    seq: u64,
}

impl Frames {
    pub fn offer(&mut self, grid: Grid, full: bool) {
        self.full |= full;
        self.pending = Some(grid);
    }

    pub fn in_flight_count(&self) -> usize {
        self.in_flight.len()
    }

    pub fn in_flight_bytes(&self) -> usize {
        self.in_flight_bytes
    }

    pub fn can_send(&self) -> bool {
        #[cfg(feature = "mutant-early-flight")]
        {
            self.in_flight.is_empty()
                || (self.in_flight.len() <= FRAME_CAP && self.in_flight_bytes < BYTE_BUDGET)
        }
        #[cfg(not(feature = "mutant-early-flight"))]
        {
            self.in_flight.is_empty()
                || (self.in_flight.len() < FRAME_CAP && self.in_flight_bytes < BYTE_BUDGET)
        }
    }

    /// Cumulative acknowledgement: releases every unacknowledged frame with `seq <= ack`.
    /// `0` or a frame never sent (`> self.seq`) ends the session (`BRIDGE-8`).
    pub fn acknowledge(&mut self, seq: u64) -> io::Result<()> {
        if seq == 0 || seq > self.seq {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unknown frame acknowledgement",
            ));
        }
        while self.in_flight.front().is_some_and(|&(s, _)| s <= seq) {
            if let Some((_, bytes)) = self.in_flight.pop_front() {
                self.in_flight_bytes = self.in_flight_bytes.saturating_sub(bytes);
            }
        }
        Ok(())
    }

    /// If the flow-control window allows sending and a pending paint shows something new,
    /// build the next `Frame` diffed against `last_sent` and pass it to `commit`.
    ///
    /// `commit` encodes (and queues) the frame and returns `(wire_bytes, output)`. State
    /// (`seq`, `last_sent`, `in_flight`) advances only when `commit` succeeds, making it
    /// impossible to send a frame without recording its encoded wire size (#1099).
    pub fn send_next<T>(
        &mut self,
        commit: impl FnOnce(Frame) -> io::Result<(usize, T)>,
    ) -> io::Result<Option<T>> {
        if !self.can_send() {
            return Ok(None);
        }
        let Some(grid) = self.pending.take() else {
            return Ok(None);
        };
        let seq = self
            .seq
            .checked_add(1)
            .ok_or_else(|| io::Error::other("frame sequence exhausted"))?;
        // The mutant repeats a frame number once a frame has been sent.
        #[cfg(feature = "mutant-frame-seq-stuck")]
        let seq = if self.last_sent.is_some() {
            self.seq
        } else {
            seq
        };
        let base = self
            .last_sent
            .as_ref()
            .filter(|base| !self.full && base.size == grid.size);
        debug_assert_eq!(grid.rows.len(), usize::from(grid.size.1));
        let (styles, rows) = encode_diff_rows(&grid, base)?;
        // Facts travel inside the frame when they differ from the last sent frame's or the
        // frame is full; a side that agreed no capability sends none.
        let facts = (!grid.facts.is_empty() && base.is_none_or(|base| base.facts != grid.facts))
            .then(|| grid.facts.clone());
        // Nothing the client can see differs from the last sent frame: send nothing (#442).
        if let Some(base) = base {
            if rows.is_empty()
                && facts.is_none()
                && base.cursor == grid.cursor
                && base.cursor_style == grid.cursor_style
                && base.focus == grid.focus
                && base.text_input == grid.text_input
            {
                return Ok(None);
            }
        }
        let frame = Frame {
            seq,
            size: grid.size,
            full: base.is_none(),
            styles,
            rows,
            cursor: grid.cursor,
            cursor_style: grid.cursor_style,
            focus: grid.focus,
            text_input: grid.text_input,
            facts,
        };
        let (bytes, output) = commit(frame)?;
        self.seq = seq;
        self.last_sent = Some(grid);
        self.in_flight.push_back((seq, bytes));
        self.in_flight_bytes = self.in_flight_bytes.saturating_add(bytes);
        self.full = false;
        Ok(Some(output))
    }
}

type DiffRows = Vec<(u16, Vec<StyledSpan>)>;

fn encode_diff_rows(grid: &Grid, base: Option<&Grid>) -> io::Result<(Vec<StyleEntry>, DiffRows)> {
    let mut styles: Vec<StyleEntry> = Vec::new();
    let mut style_map: HashMap<StyleEntry, u16> = HashMap::new();
    let mut rows: DiffRows = Vec::new();
    for (i, row) in grid.rows.iter().enumerate() {
        if base.and_then(|b| b.rows.get(i)) == Some(row) {
            continue;
        }
        let row_idx = u16::try_from(i)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "row index exceeds u16"))?;
        let mut encoded_spans = Vec::with_capacity(row.len());
        for span in row {
            let style_idx = match style_map.get(&span.style) {
                Some(&idx) => idx,
                None => {
                    let idx = u16::try_from(styles.len()).map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::FileTooLarge,
                            "frame style table exceeds 65535 entries",
                        )
                    })?;
                    styles.push(span.style);
                    style_map.insert(span.style, idx);
                    idx
                }
            };
            encoded_spans.push(StyledSpan {
                style_idx,
                cell_width: span.cell_width,
                text: span.text.clone(),
            });
        }
        rows.push((row_idx, encoded_spans));
    }
    Ok((styles, rows))
}

/// Why `Mirror::apply` refused a `Frame`. Any error ends the client's session with `Bye(Failed)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MirrorError {
    Sequence {
        expected: u64,
        got: u64,
    },
    InvalidSize {
        cols: u16,
        rows: u16,
    },
    ExpectedFullFrame {
        got_rows: usize,
        expected_rows: u16,
    },
    RowOutOfOrder {
        row: u16,
        prev: u16,
    },
    RowOutOfBounds {
        row: u16,
        height: u16,
    },
    EmptySpan {
        row: u16,
    },
    StyleOutOfBounds {
        row: u16,
        style_idx: u16,
        styles: usize,
    },
    RowWidthMismatch {
        row: u16,
        got: u32,
        expected: u16,
    },
    CursorOutOfBounds {
        col: u16,
        row: u16,
        cols: u16,
        rows: u16,
    },
    InvalidTitle,
}

impl fmt::Display for MirrorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sequence { expected, got } => {
                write!(f, "out-of-sequence frame: expected {expected}, got {got}")
            }
            Self::InvalidSize { cols, rows } => {
                write!(f, "invalid frame grid size {cols}x{rows}")
            }
            Self::ExpectedFullFrame {
                got_rows,
                expected_rows,
            } => write!(
                f,
                "expected full frame with {expected_rows} rows, got {got_rows}"
            ),
            Self::RowOutOfOrder { row, prev } => {
                write!(f, "frame rows not ascending: row {row} after {prev}")
            }
            Self::RowOutOfBounds { row, height } => {
                write!(f, "frame row {row} out of bounds for height {height}")
            }
            Self::EmptySpan { row } => write!(f, "empty span on frame row {row}"),
            Self::StyleOutOfBounds {
                row,
                style_idx,
                styles,
            } => write!(
                f,
                "span style index {style_idx} out of bounds ({styles} styles) on row {row}"
            ),
            Self::RowWidthMismatch { row, got, expected } => write!(
                f,
                "frame row {row} width {got} does not match grid width {expected}"
            ),
            Self::CursorOutOfBounds {
                col,
                row,
                cols,
                rows,
            } => write!(f, "cursor ({col}, {row}) outside {cols}x{rows} grid"),
            Self::InvalidTitle => write!(
                f,
                "frame title exceeds {} bytes or contains control characters",
                Title::MAX_NAME
            ),
        }
    }
}

impl std::error::Error for MirrorError {}

impl From<MirrorError> for io::Error {
    fn from(error: MirrorError) -> Self {
        io::Error::new(io::ErrorKind::InvalidData, error)
    }
}

/// The client's half of the frame machine (`docs/specs/bridge.md`, #1097): validates every
/// incoming `Frame` atomically and maintains the reconstructed grid with resolved `StyleEntry`s.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mirror {
    seq: u64,
    size: (u16, u16),
    rows: Vec<Vec<CellSpan>>,
    cursor: Option<(u16, u16)>,
    cursor_style: CursorStyle,
    focus: Focus,
    text_input: bool,
    facts: Facts,
}

impl Mirror {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn size(&self) -> (u16, u16) {
        self.size
    }

    pub fn rows(&self) -> &[Vec<CellSpan>] {
        &self.rows
    }

    pub fn cursor(&self) -> Option<(u16, u16)> {
        self.cursor
    }

    pub fn cursor_style(&self) -> CursorStyle {
        self.cursor_style
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    pub fn text_input(&self) -> bool {
        self.text_input
    }

    pub fn facts(&self) -> &Facts {
        &self.facts
    }

    /// Plain text of `row` (blank RLE runs expanded to spaces, trailing spaces preserved).
    pub fn row_text(&self, row: usize) -> String {
        let Some(spans) = self.rows.get(row) else {
            return String::new();
        };
        let mut out = String::new();
        for span in spans {
            if span.text.is_empty() {
                for _ in 0..span.cell_width {
                    out.push(' ');
                }
            } else {
                out.push_str(&span.text);
            }
        }
        out
    }

    /// Validate `frame` atomically and apply it to the mirrored grid. Returns the sequence
    /// number to acknowledge (`frame.seq`), or a `MirrorError` without mutating `self`.
    pub fn apply(&mut self, frame: Frame) -> Result<u64, MirrorError> {
        let expected_seq = self.seq.saturating_add(1);
        if frame.seq != expected_seq {
            return Err(MirrorError::Sequence {
                expected: expected_seq,
                got: frame.seq,
            });
        }
        let (cols, height) = frame.size;
        let cells = u32::from(cols).saturating_mul(u32::from(height));
        if cols == 0 || height == 0 || cells > MAX_CELLS {
            return Err(MirrorError::InvalidSize { cols, rows: height });
        }
        let resized = self.size != frame.size;
        if (resized || frame.full) && frame.rows.len() != usize::from(height) {
            return Err(MirrorError::ExpectedFullFrame {
                got_rows: frame.rows.len(),
                expected_rows: height,
            });
        }
        if let Some((col, row)) = frame.cursor {
            if col >= cols || row >= height {
                return Err(MirrorError::CursorOutOfBounds {
                    col,
                    row,
                    cols,
                    rows: height,
                });
            }
        }
        if let Some(title) = frame.facts.as_ref().and_then(|facts| facts.title.as_ref()) {
            if !title.is_valid() {
                return Err(MirrorError::InvalidTitle);
            }
        }

        let decoded_rows = resolve_frame_rows(frame.rows, &frame.styles, cols, height)?;

        // All checks passed: commit atomically.
        if resized {
            self.rows = vec![Vec::new(); usize::from(height)];
            self.size = frame.size;
        }
        for (row_idx, spans) in decoded_rows {
            self.rows[usize::from(row_idx)] = spans;
        }
        self.seq = frame.seq;
        self.cursor = frame.cursor;
        self.cursor_style = frame.cursor_style;
        self.focus = frame.focus;
        self.text_input = frame.text_input;
        if let Some(facts) = frame.facts {
            self.facts = facts;
        }
        Ok(self.seq)
    }
}

fn resolve_frame_rows(
    rows: Vec<(u16, Vec<StyledSpan>)>,
    styles: &[StyleEntry],
    cols: u16,
    height: u16,
) -> Result<Vec<(u16, Vec<CellSpan>)>, MirrorError> {
    let mut decoded_rows: Vec<(u16, Vec<CellSpan>)> = Vec::with_capacity(rows.len());
    let mut prev_row: Option<u16> = None;
    for (row_idx, spans) in rows {
        if row_idx >= height {
            return Err(MirrorError::RowOutOfBounds {
                row: row_idx,
                height,
            });
        }
        if let Some(prev) = prev_row {
            if row_idx <= prev {
                return Err(MirrorError::RowOutOfOrder { row: row_idx, prev });
            }
        }
        prev_row = Some(row_idx);
        let mut width: u32 = 0;
        let mut resolved = Vec::with_capacity(spans.len());
        for span in spans {
            if span.cell_width == 0 {
                return Err(MirrorError::EmptySpan { row: row_idx });
            }
            let Some(&style) = styles.get(usize::from(span.style_idx)) else {
                return Err(MirrorError::StyleOutOfBounds {
                    row: row_idx,
                    style_idx: span.style_idx,
                    styles: styles.len(),
                });
            };
            width = width.saturating_add(u32::from(span.cell_width));
            resolved.push(CellSpan {
                style,
                cell_width: span.cell_width,
                text: span.text,
            });
        }
        if width != u32::from(cols) {
            return Err(MirrorError::RowWidthMismatch {
                row: row_idx,
                got: width,
                expected: cols,
            });
        }
        decoded_rows.push((row_idx, resolved));
    }
    Ok(decoded_rows)
}
