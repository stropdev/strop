//! Incremental immutable row/text publication. Old inspection snapshots remain
//! valid while the worker trims history or replaces the live screen tail.
use crate::model::Row;
use crate::model::{ProjectedRow, MAX_HISTORY_LINES, MAX_PROJECTION_BYTES};
use crate::Error;
use imbl::Vector;
use ropey::Rope;
use std::sync::Arc;

pub(crate) const ROW_STORAGE_LIMIT: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub struct Projection {
    pub rows: Vector<ProjectedRow>,
    pub rope: Rope,
    pub origin: u64,
    pub history: usize,
    storage: usize,
}

impl Projection {
    pub fn reset(&mut self) -> Result<(), Error> {
        self.origin = self
            .origin
            .checked_add(self.rope.len_bytes() as u64)
            .and_then(|origin| origin.checked_add(1))
            .ok_or(Error::Capacity("terminal text identity exhausted"))?;
        self.rows.clear();
        self.rope = Rope::new();
        self.history = 0;
        self.storage = 0;
        Ok(())
    }

    pub fn replace(
        &mut self,
        drop_history: usize,
        added_history: impl IntoIterator<Item = Result<Arc<Row>, Error>>,
        screen: impl IntoIterator<Item = Arc<Row>>,
    ) -> Result<(), Error> {
        if drop_history > self.history {
            return Err(Error::Protocol(
                "history retirement exceeds owned projection".into(),
            ));
        }
        let screen_start = self
            .rows
            .get(self.history)
            .map_or(self.rope.len_bytes(), |entry| {
                entry.absolute_start.saturating_sub(self.origin) as usize
            });
        // The screen is the tail: cut it off and keep the history.
        drop(self.rope.split_off(self.rope.byte_to_char(screen_start)));
        for _ in self.history..self.rows.len() {
            if let Some(entry) = self.rows.pop_back() {
                self.storage -= cost(&entry.row);
            }
        }
        self.drop_history(drop_history)?;
        for row in added_history {
            self.push(row?)?;
            self.history += 1;
            self.trim()?;
        }
        for row in screen {
            self.push(row)?;
        }
        self.trim()?;
        if self.storage > ROW_STORAGE_LIMIT || self.rope.len_bytes() > MAX_PROJECTION_BYTES {
            return Err(Error::Capacity(
                "visible terminal projection exceeds its byte budget",
            ));
        }
        Ok(())
    }

    fn push(&mut self, row: Arc<Row>) -> Result<(), Error> {
        let absolute_start = self
            .origin
            .checked_add(self.rope.len_bytes() as u64)
            .ok_or(Error::Capacity("terminal text identity exhausted"))?;
        let new_bytes = row
            .text
            .len()
            .checked_add(usize::from(!row.wrapped))
            .ok_or(Error::Capacity("terminal row size overflow"))?;
        if new_bytes > MAX_PROJECTION_BYTES {
            return Err(Error::Capacity("terminal row exceeds projection budget"));
        }
        self.storage = self
            .storage
            .checked_add(cost(&row))
            .ok_or(Error::Capacity("terminal row storage overflow"))?;
        self.rope.append(Rope::from_str(&row.text));
        if !row.wrapped {
            self.rope.append(Rope::from_str("\n"));
        }
        self.rows.push_back(ProjectedRow {
            absolute_start,
            row,
        });
        Ok(())
    }

    fn trim(&mut self) -> Result<(), Error> {
        // Only the history present on entry may be retired, never the screen.
        for _ in 0..self.history {
            if self.history <= MAX_HISTORY_LINES
                && self.storage <= ROW_STORAGE_LIMIT
                && self.rope.len_bytes() <= MAX_PROJECTION_BYTES
            {
                break;
            }
            self.drop_history(1)?;
        }
        Ok(())
    }

    fn drop_history(&mut self, count: usize) -> Result<(), Error> {
        if count == 0 {
            return Ok(());
        }
        let bytes = self.rows.get(count).map_or(self.rope.len_bytes(), |entry| {
            entry.absolute_start.saturating_sub(self.origin) as usize
        });
        self.origin = self
            .origin
            .checked_add(bytes as u64)
            .ok_or(Error::Capacity("terminal text identity exhausted"))?;
        // Retire the oldest rows: the rope keeps what follows them.
        self.rope = self.rope.split_off(self.rope.byte_to_char(bytes));
        for _ in 0..count {
            if let Some(entry) = self.rows.pop_front() {
                self.storage -= cost(&entry.row);
            }
        }
        self.history -= count;
        Ok(())
    }
}

pub(crate) fn cost(row: &Row) -> usize {
    row.text.capacity()
        + row.cells.capacity() * std::mem::size_of::<crate::model::Cell>()
        + std::mem::size_of::<Row>()
        + 64
}

#[cfg(test)]
mod tests;
