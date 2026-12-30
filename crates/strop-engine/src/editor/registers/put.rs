//! Put (`p`/`P`): a register lands per its shape — charwise and
//! linewise text at every cursor, a block as its rectangle.

use strop_core::id::DisplayColumn;
use strop_core::layout::LineLayout;

use super::{Register, RegisterShape};
use crate::editor::Editor;
use crate::world::transact::EditIntent;
use strop_core::{Buffer, Range, Replacement};

/// The shapes that paste as text; a block pastes as its rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TextShape {
    Characterwise,
    Linewise,
}

impl Editor {
    /// Paste one register's content without storing it (bracketed
    /// paste and clipboard results never touch the register file —
    /// vim's rule).
    pub(crate) fn paste_register(&mut self, register: &Register, count: usize, before: bool) {
        let shape = match register.shape {
            RegisterShape::Blockwise { width } => {
                return self.paste_blockwise(register, width, count, before)
            }
            RegisterShape::Characterwise => TextShape::Characterwise,
            RegisterShape::Linewise => TextShape::Linewise,
        };
        self.paste_text(
            register.text.repeat(count),
            // one piece per cursor (many-selections RFC §4), each whole
            // lines when the register is
            register
                .pieces
                .iter()
                .map(|piece| {
                    match shape {
                        TextShape::Linewise => Register::linewise(piece.as_str()).text,
                        TextShape::Characterwise => piece.clone(),
                    }
                    .repeat(count)
                })
                .collect(),
            shape,
            before,
            if shape == TextShape::Linewise {
                register.file_provenance.as_ref()
            } else {
                None
            },
            count,
        )
    }

    fn paste_points(&self, cursor: usize, text: &str, shape: TextShape, before: bool) -> Spot {
        match shape {
            TextShape::Linewise => {
                let line = self.buf().line_of(cursor);
                let (at, prefix) = if before {
                    (self.buf().line_start(line), 0usize)
                } else if line + 1 < self.buf().len_lines() {
                    (self.buf().line_start(line + 1), 0usize)
                } else {
                    // below the last row: the buffer gains the break it
                    // lacks, then the pasted rows (vim appends the
                    // newline at EOF; an empty buffer keeps vim's
                    // leading empty row)
                    let ends_break = self.buf().len_bytes() > 0
                        && self.buf().byte(self.buf().len_bytes() - 1) == b'\n';
                    let prefix = if ends_break {
                        0
                    } else {
                        self.newline_str().len()
                    };
                    (self.buf().len_bytes(), prefix)
                };
                // vim: first non-blank of the first pasted row — counted
                // on the register text itself; the grown break is
                // prepended after, so the landing adds `prefix` once
                let blank = text.len() - text.trim_start_matches([' ', '\t']).len();
                Spot {
                    at,
                    land: at + prefix + blank,
                    grown: prefix,
                    text: if prefix == 0 {
                        text.to_string()
                    } else {
                        // the break moves to the front: the buffer still
                        // ends without one, as it did
                        let rows = text
                            .strip_suffix("\r\n")
                            .or_else(|| text.strip_suffix('\n'))
                            .unwrap_or(text);
                        format!("{}{rows}", self.newline_str())
                    },
                }
            }
            TextShape::Characterwise => {
                let at = if before {
                    cursor
                } else {
                    // 0020 §10: after the cursor means after the CHAR — a
                    // byte step from a multibyte lead inserted before it
                    self.buf()
                        .ceil_boundary(cursor + 1)
                        .min(self.buf().len_bytes())
                };
                // vim: the cursor lands on the LAST pasted char, both p
                // and P — the whole char, never a mid-cluster byte. Text
                // that spans lines leaves it on the first pasted char.
                let last = text.chars().next_back().map_or(0, char::len_utf8);
                let land = if text.contains('\n') {
                    at
                } else {
                    at + text.len().saturating_sub(last)
                };
                Spot {
                    at,
                    land,
                    grown: 0,
                    text: text.to_string(),
                }
            }
        }
    }

    /// The register's text at each spot, one batch; file rows carry their
    /// provenance, per spot, with it.
    fn put_spots(
        &mut self,
        spots: &[&Spot],
        provenance: Option<&std::sync::Arc<crate::editor::filesystem::draft::FileRegister>>,
        count: usize,
    ) {
        let intent = provenance.map_or(EditIntent::Plain, |register| EditIntent::Paste {
            spots: spots.iter().map(|spot| (spot.at, spot.grown)).collect(),
            register: register.clone(),
            count,
        });
        let batch = spots
            .iter()
            .map(|spot| Replacement::new(Range::charwise(spot.at, spot.at), spot.text.clone()))
            .collect();
        self.apply_placed(batch, intent);
    }

    fn paste_text(
        &mut self,
        text: String,
        pieces: Vec<String>,
        shape: TextShape,
        before: bool,
        provenance: Option<&std::sync::Arc<crate::editor::filesystem::draft::FileRegister>>,
        count: usize,
    ) {
        // nvim rule: every command is one undo unit — a lone paste must
        // commit its own revision (it used to ride the *next* command's)
        let step = self.open_step(self.current());
        let cursors = self.all_cursors();
        if cursors.len() == 1 {
            let spot = self.paste_points(self.head(), &text, shape, before);
            self.put_spots(&[&spot], provenance, count);
            self.set_head(spot.land);
            self.clamp_cursor();
            self.close_step(step);
            return;
        }
        // multicursor paste (0013 §3): the register at every cursor, a
        // piece each when it holds one per cursor (kernel `piece`),
        // bottom-up so insertion points stay valid mid-batch (a spot below
        // a final row without its break carries the break it grew — bytes
        // can differ per cursor)
        let primary = self.head();
        let mut cursors = cursors;
        cursors.sort_unstable();
        let mut jobs: Vec<(Spot, bool)> = cursors
            .iter()
            .enumerate()
            .map(|(k, &c)| {
                let text = strop_kernel::selections::piece(pieces.len(), cursors.len(), k)
                    .map_or(&text, |piece| &pieces[piece]);
                (self.paste_points(c, text, shape, before), c == primary)
            })
            .collect();
        jobs.sort_by_key(|(spot, _)| spot.at);
        jobs.dedup_by_key(|(spot, _)| spot.at); // stacked cursors paste once
                                                // each landing shifts by what lower insertions already added
        let mut shift = 0usize;
        for (spot, _) in &mut jobs {
            spot.land += shift;
            shift += spot.text.len();
        }
        let spots: Vec<&Spot> = jobs.iter().map(|(spot, _)| spot).collect();
        self.put_spots(&spots, provenance, count);
        self.sels_mut().set_extras(
            jobs.iter()
                .filter(|(_, primary)| !primary)
                .map(|(spot, _)| spot.land),
        );
        self.set_head(
            jobs.iter()
                .find(|(_, primary)| *primary)
                .map_or(primary, |(spot, _)| spot.land),
        );
        self.merge_cursors();
        self.clamp_cursor();
        self.close_step(step);
    }

    /// Blockwise put (vim's counted block paste): every register row
    /// lands at one DISPLAY column on consecutive rows — the same
    /// streamed layout with the configured tab stops measures the
    /// column on every row, so tabs and wide clusters cannot skew it.
    /// Short rows grow spaces to the column; rows past the end create
    /// terminated rows; `count` repeats the rectangle horizontally;
    /// the whole put is one undo unit and the cursor lands on the
    /// first pasted cluster.
    fn paste_blockwise(
        &mut self,
        register: &Register,
        width: DisplayColumn,
        count: usize,
        before: bool,
    ) {
        let tab = self.cur_indent().tab.max(1);
        // rectangles are primary-only (vim has no multicursor block):
        // extras collapse, the head anchors the column
        self.sels_mut().collapse_extras();
        let cursor = self.head();
        let line = self.buf().line_of(cursor);
        let head_row = self.buf().line_text(line);
        let layout = LineLayout::build(&head_row, tab);
        let col = self.buf().col_of(cursor);
        let column = if before || head_row.is_empty() {
            // `P` lands at the cursor's cell; `p` after an empty row's
            // cursor lands at cell 0 — there is no cluster to be after
            layout.cell_at_byte(col)
        } else {
            // after the cursor means after its whole cluster (0020 §10)
            let cluster = layout.spans().iter().rev().find(|s| s.byte <= col);
            layout.cell_at_byte(col) + cluster.map_or(0, |s| s.width)
        };
        let rectangle = Rectangle {
            line,
            column,
            width,
            count,
            tab,
        };
        let (edits, row0_land) =
            rectangle.edits(self.buf(), &register.text, self.newline_str(), cursor);
        self.step(self.current(), |editor, _step| {
            editor.apply_placed(join_same_offset(edits), EditIntent::Plain);
            editor.set_head(row0_land);
            editor.clamp_cursor();
        });
    }
}

/// One insertion per offset: rows that land at the same byte join.
fn join_same_offset(mut edits: Vec<(usize, String)>) -> Vec<Replacement> {
    let mut batch: Vec<Replacement> = Vec::new();
    edits.sort_by_key(|(at, _)| *at);
    for (at, text) in &edits {
        match batch.last_mut() {
            Some(last) if last.range.start.get() == *at => last.text.push_str(text),
            _ => batch.push(Replacement::new(Range::charwise(*at, *at), text.clone())),
        }
    }
    batch
}

/// Where a block put lands: its first row, display column and repetition.
struct Rectangle {
    line: usize,
    column: DisplayColumn,
    width: DisplayColumn,
    count: usize,
    tab: usize,
}

impl Rectangle {
    /// The insertions that place `text`'s rows, and where the cursor
    /// lands (`cursor` if there is no first row).
    fn edits(
        &self,
        buf: &Buffer,
        text: &str,
        sep: &str,
        cursor: usize,
    ) -> (Vec<(usize, String)>, usize) {
        let rows: Vec<&str> = text.split('\n').collect();
        let len = buf.len_bytes();
        let ends_break = len > 0 && buf.byte(len - 1) == b'\n';
        // rows at or past the buffer's phantom final row merge into ONE
        // tail edit at the end: a terminated buffer's phantom row keeps
        // the break that already precedes it, later rows grow their own
        let tail_from = if ends_break {
            buf.len_lines().saturating_sub(1)
        } else {
            buf.len_lines()
        };
        let mut edits: Vec<(usize, String)> = Vec::with_capacity(rows.len() + 1);
        let mut tail = String::new();
        let mut row0_land = cursor;
        for (i, row) in rows.iter().enumerate() {
            let target = self.line + i;
            if target < tail_from {
                let (at, content) = self.within(buf, target, row);
                if i == 0 {
                    row0_land = at;
                }
                edits.push((at, content));
                continue;
            }
            // the phantom row keeps its existing break; every created row
            // grows one
            let phantom = ends_break && target == tail_from;
            if !(tail.is_empty() && phantom) {
                tail.push_str(sep);
            }
            self.grow(&mut tail, row);
            if i == 0 {
                row0_land = len + if phantom { 0 } else { sep.len() };
            }
        }
        if !tail.is_empty() {
            // created rows are terminated rows (vim's line model — the
            // buffer gains the final break it lacks)
            tail.push_str(sep);
            edits.push((len, tail));
        }
        (edits, row0_land)
    }

    /// The insertion for `row` on the existing line `target`.
    fn within(&self, buf: &Buffer, target: usize, row: &str) -> (usize, String) {
        let start = buf.line_start(target);
        let end = buf.line_end(target);
        let text = buf.line_text(target);
        let layout = LineLayout::build(&text, self.tab);
        // mid-row inserts right-pad the row to the rectangle so following
        // text cannot creep into the block (vim keeps the block
        // rectangular); at the row's end nothing follows and no pad grows
        let mid_row = layout.width.get() > self.column.get();
        let content = block_row(row, self.width, self.count, mid_row, self.tab);
        if layout.width.get() < self.column.get() {
            // short row: spaces grow the row out to the column
            let pad = " ".repeat(self.column.get() - layout.width.get());
            (end, format!("{pad}{content}"))
        } else {
            // a cell inside a wide cluster or a tab lands the row at that
            // cluster's start — clusters never split
            (start + layout.byte_at_cell(self.column), content)
        }
    }

    /// Append a row past the buffer's end to the tail.
    fn grow(&self, tail: &mut String, row: &str) {
        if self.column.get() > 0 {
            tail.push_str(&" ".repeat(self.column.get()));
        }
        tail.push_str(&block_row(row, self.width, self.count, false, self.tab));
    }
}

/// One cursor's paste: insertion byte, landing byte, and the exact
/// bytes that land (a paste below a final row without its break grows
/// one first — vim's `p` at EOF — `grown` bytes long).
struct Spot {
    at: usize,
    land: usize,
    grown: usize,
    text: String,
}

/// Repetitions are a rectangle too: pad between them even at EOL, but
/// don't leave trailing padding after the last one unless text follows.
fn block_row(row: &str, width: DisplayColumn, count: usize, mid_row: bool, tab: usize) -> String {
    if count == 1 && !mid_row {
        return row.to_owned();
    }
    let cells = strop_core::layout::text_width(row, tab);
    let pad = width.saturating_sub(cells.get()).get();
    let padded = if mid_row {
        count
    } else {
        count.saturating_sub(1)
    };
    let mut text = String::with_capacity(row.len() * count + pad * padded);
    for i in 0..count {
        text.push_str(row);
        if i < padded {
            text.extend(std::iter::repeat_n(' ', pad));
        }
    }
    text
}
