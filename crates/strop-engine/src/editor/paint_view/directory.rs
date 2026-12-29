//! A folder listing answering the rows' per-line questions.

use crate::view::rows::directory::{DirectoryRow, DirectoryRows, Placeholder};
use strop_core::id::LineIndex;
use strop_core::workspace::ListingState;

use crate::editor::document::Directory;
use crate::editor::filesystem::draft::RowChange;

impl DirectoryRows for Directory {
    fn row(&self, line: usize, name: &str) -> Option<DirectoryRow<'_>> {
        match &self.draft {
            Some(draft) => Some(match draft.row_change(line, name) {
                RowChange::Unchanged(source) => DirectoryRow::Entry(&source.observation),
                RowChange::Renamed(source) => DirectoryRow::Renamed {
                    observation: &source.observation,
                    was: &source.text,
                },
                RowChange::Copy(source) => DirectoryRow::Copy {
                    observation: &source.observation,
                    of: Directory::relative_label(&self.location, &source.location),
                },
                RowChange::New | RowChange::Blank => DirectoryRow::New,
            }),
            None => self
                .entry(LineIndex::new(line))
                .map(|entry| DirectoryRow::Entry(&entry.observation)),
        }
    }

    fn name_width(&self) -> usize {
        self.name_width
    }

    fn nothing_visible(&self) -> bool {
        self.visible.is_empty()
    }

    fn placeholder(&self) -> Placeholder {
        match self.state {
            ListingState::Complete if self.entries.is_empty() => Placeholder::EmptyFolder,
            ListingState::Complete if !self.filter.is_empty() => Placeholder::NothingMatches,
            ListingState::Complete => Placeholder::OnlyDotfiles,
            ListingState::Limited { .. } => Placeholder::CutShort,
            ListingState::Failed { .. } => Placeholder::Incomplete,
        }
    }

    fn failed(&self, line: usize) -> bool {
        let entry = match &self.draft {
            Some(draft) => draft
                .source(line)
                .and_then(|source| self.entry_index(&source.location))
                .and_then(|index| self.entries.get(index)),
            None => self.entry(LineIndex::new(line)),
        };
        entry.is_some_and(|entry| entry.error.is_some())
    }
}
