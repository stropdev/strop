use super::*;

/// The rows one text change touches, checked against the row metadata.
struct Touched {
    first: Row,
    last: Row,
    start: usize,
    column: usize,
    end: usize,
    end_column: usize,
    new_lines: usize,
    old_lines: usize,
}

impl Touched {
    fn measure(
        rows: &Vector<Row>,
        edit: &strop_core::InputEdit,
        intent: &EditIntent,
    ) -> Result<Self, String> {
        let (start, column) = edit.start_point;
        let (end, end_column) = edit.old_end_point;
        let new_lines = edit
            .new_end_point
            .0
            .checked_sub(start)
            .ok_or("reversed filename edit geometry")?;
        let first = rows
            .get(start)
            .cloned()
            .ok_or("filename edit starts outside its rows")?;
        let last = rows
            .get(end)
            .cloned()
            .ok_or("filename edit ends outside its rows")?;
        if column > first.bytes || end_column > last.bytes {
            return Err("filename edit columns exceed their source rows".into());
        }
        let old_lines = end
            .checked_sub(start)
            .ok_or("reversed filename row range")?;
        let length = rows
            .len()
            .checked_sub(old_lines)
            .and_then(|length| length.checked_add(new_lines))
            .ok_or("filename row count overflow")?;
        if length > ROW_LIMIT + 1 {
            return Err("filename draft exceeds 512 rows".into());
        }
        if matches!(intent, EditIntent::ChangeLines) && start != end {
            return Err("changing several whole source entries has ambiguous provenance".into());
        }
        Ok(Self {
            first,
            last,
            start,
            column,
            end,
            end_column,
            new_lines,
            old_lines,
        })
    }

    /// A linewise delete through a final row that has no break takes that
    /// row's identity with it.
    fn drops_last_row(&self, intent: &EditIntent, inserted: &str, rows: usize) -> bool {
        matches!(intent, EditIntent::Delete { linewise: true })
            && inserted.is_empty()
            && self.end + 1 == rows
            && self.end_column == self.last.bytes
            && self.last.bytes > 0
            && (self.start < self.end || self.column == 0)
    }

    /// The one row of an edit that neither adds nor removes a line.
    fn resized(self, inserted: usize, drop_last: bool) -> Result<Row, String> {
        let mut row = self.first;
        row.bytes = row
            .bytes
            .checked_sub(self.end_column - self.column)
            .and_then(|length| length.checked_add(inserted))
            .ok_or("filename byte count overflow")?;
        if drop_last {
            row.origin = None;
        }
        Ok(row)
    }

    /// Which source identities the text before and after the change keep.
    fn surviving_origins(
        &self,
        drop_last: bool,
    ) -> Result<(Option<Origin>, Option<Origin>), String> {
        if self.start != self.end {
            let first = (self.column > 0)
                .then(|| self.first.origin.clone())
                .flatten();
            let last = (!drop_last).then(|| self.last.origin.clone()).flatten();
            return Ok((first, last));
        }
        if self.column == 0 {
            Ok((None, self.first.origin.clone()))
        } else if self.end_column == self.last.bytes {
            Ok((self.first.origin.clone(), None))
        } else if self.first.origin.is_none() {
            Ok((None, None))
        } else {
            Err("splitting one source name across rows has ambiguous provenance".into())
        }
    }
}

impl Draft {
    pub(crate) fn sync(
        &mut self,
        buffer: &strop_core::Buffer,
        changes: &[strop_core::Change],
        intent: &EditIntent,
    ) {
        if self.revision == buffer.revision() {
            return;
        }
        let mut history_move = false;
        for change in changes {
            if change.revision <= self.revision {
                continue;
            }
            match change.origin {
                strop_core::ChangeOrigin::History => {
                    history_move = true;
                }
                strop_core::ChangeOrigin::System => {
                    self.geometry.error =
                        Some("filename draft was replaced outside its publication owner".into())
                }
                strop_core::ChangeOrigin::User => {
                    if history_move {
                        self.geometry.error = Some(
                            "mixed history/edit publication needs a fresh filename draft".into(),
                        );
                    }
                    if self.geometry.error.is_none() {
                        let result = buffer
                            .inserted_text(change)
                            .ok_or_else(|| "filename edit lost its history payload".to_string())
                            .and_then(|inserted| self.apply_geometry(change, inserted, intent));
                        if let Err(error) = result {
                            self.geometry.error = Some(format!(
                                "draft line {} at revision {}: {error}; undo the ambiguous edit or discard the draft",
                                change.edit.start_point.0 + 1,
                                change.revision
                            ));
                        }
                    }
                    if let Some(reference) = change.history {
                        self.snapshots
                            .insert(reference.revision, self.geometry.clone());
                    }
                }
            }
        }
        if history_move {
            if let Some(geometry) = buffer
                .history()
                .committed_position()
                .and_then(|position| self.snapshots.get(&position))
            {
                self.geometry = geometry.clone();
            } else {
                self.geometry.error =
                    Some("filename history provenance is unavailable; discard the draft".into());
            }
        }
        self.revision = buffer.revision();
        self.pending_notice = Notice::folder_pending(self.pending_changes(buffer));
        if self.geometry.error.is_none() {
            debug_assert_eq!(
                self.geometry.rows.len(),
                buffer.len_lines(),
                "filename metadata follows the real rope rows"
            );
        }
    }

    fn apply_geometry(
        &mut self,
        change: &strop_core::Change,
        inserted: &str,
        intent: &EditIntent,
    ) -> Result<(), String> {
        let edit = &change.edit;
        let touched = Touched::measure(&self.geometry.rows, edit, intent)?;
        let drop_last = touched.drops_last_row(intent, inserted, self.geometry.rows.len());
        let start = touched.start;
        if start == touched.end && touched.new_lines == 0 {
            let row = touched.resized(inserted.len(), drop_last)?;
            self.geometry.rows.set(start, row);
        } else {
            let old_lines = touched.old_lines;
            let replacement = self.replacement_rows(touched, inserted, drop_last)?;
            let mut removed = self.geometry.rows.split_off(start);
            let tail = removed.split_off(old_lines + 1);
            self.geometry.rows.append(replacement);
            self.geometry.rows.append(tail);
        }
        match intent {
            EditIntent::Paste {
                spots,
                register,
                count,
            } => match spots.iter().find(|(at, _)| *at == edit.start_byte) {
                Some((_, prefix)) => self.apply_paste(start + prefix, register, *count),
                None => Ok(()),
            },
            EditIntent::Plain | EditIntent::Delete { .. } | EditIntent::ChangeLines => Ok(()),
        }
    }

    /// The rows that take the place of a change spanning several rows.
    fn replacement_rows(
        &mut self,
        touched: Touched,
        inserted: &str,
        drop_last: bool,
    ) -> Result<Vector<Row>, String> {
        let (first_origin, last_origin) = touched.surviving_origins(drop_last)?;
        let Touched {
            column, new_lines, ..
        } = touched;
        let pieces: Vec<_> = inserted.split('\n').collect();
        if pieces.len() != new_lines + 1 {
            return Err("filename payload and edit geometry disagree".into());
        }
        let suffix = touched.last.bytes - touched.end_column;
        let (first, last) = (touched.first, touched.last);
        let mut replacement = Vector::new();
        if new_lines == 0 {
            if first_origin.is_some() && last_origin.is_some() && first_origin != last_origin {
                return Err("joining different source entries loses their one-row identity".into());
            }
            let origin = first_origin.or(last_origin);
            let mut row = if column > 0 { first } else { last };
            row.origin = origin;
            row.bytes = column + pieces[0].len() + suffix;
            replacement.push_back(row);
            return Ok(replacement);
        }
        for (index, piece) in pieces.iter().enumerate() {
            let bytes = piece.len()
                + if index == 0 { column } else { 0 }
                + if index == new_lines { suffix } else { 0 };
            let row = if index == 0 && first_origin.is_some() {
                Row {
                    id: first.id,
                    origin: first_origin.clone(),
                    bytes,
                }
            } else if index == new_lines && last_origin.is_some() {
                Row {
                    id: last.id,
                    origin: last_origin.clone(),
                    bytes,
                }
            } else {
                self.allocate_row(None, bytes)?
            };
            replacement.push_back(row);
        }
        Ok(replacement)
    }

    fn apply_paste(
        &mut self,
        start: usize,
        register: &FileRegister,
        count: usize,
    ) -> Result<(), String> {
        let rows = register
            .rows
            .len()
            .checked_mul(count)
            .ok_or("filename paste count overflow")?;
        if rows > ROW_LIMIT
            || start
                .checked_add(rows)
                .is_none_or(|end| end > self.geometry.rows.len())
        {
            return Err("filename paste provenance exceeds its rows".into());
        }
        for offset in 0..rows {
            let entry = &register.rows[offset % register.rows.len()];
            if self.geometry.rows[start + offset].origin.is_some() {
                return Err("linewise paste did not form a separate filename row".into());
            }
            let origin = if let Some(entry) = entry {
                if entry.source.location.filesystem != self.root.filesystem {
                    return Err(
                        "cross-namespace filename transfers require an explicit operation".into(),
                    );
                }
                if entry.source.draft == self.id
                    && self
                        .base
                        .get(entry.source.entry)
                        .is_some_and(|source| source.as_ref() == entry.source.as_ref())
                {
                    let exists = self
                        .geometry
                        .rows
                        .iter()
                        .any(|row| row.origin == Some(Origin::Original(entry.source.entry)));
                    Some(if exists {
                        Origin::Copy(entry.source.clone())
                    } else {
                        Origin::Original(entry.source.entry)
                    })
                } else {
                    if entry.cut {
                        return Err("cross-directory cuts require the explicit Move action".into());
                    }
                    Some(Origin::Copy(entry.source.clone()))
                }
            } else {
                None
            };
            if let Some(row) = self.geometry.rows.get_mut(start + offset) {
                row.origin = origin;
            }
        }
        Ok(())
    }
}
