use super::{assert_golden, frame, settle_analysis, workspace, ThemeId};
use crate::editor::Editor;
use strop_core::Buffer;

const LEDGER: &str = "\
use std::collections::BTreeMap;

/// One dated line of the ledger. Amounts are whole cents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub date: String,
    pub account: String,
    pub cents: i64,
}

#[derive(Debug, Default)]
pub struct Ledger {
    entries: Vec<Entry>,
}

impl Ledger {
    pub fn push(&mut self, entry: Entry) {
        self.entries.push(entry);
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The sum of every entry, in cents.
    pub fn total_cents(&self) -> i64 {
        self.entries.iter().map(|entry| entry.cents).sum()
    }

    /// The sum per account, in account order.
    pub fn by_account(&self) -> BTreeMap<&str, i64> {
        let mut totals = BTreeMap::new();
        for entry in &self.entries {
            *totals.entry(entry.account.as_str()).or_insert(0) += entry.cents;
        }
        totals
    }
}
";

#[test]
fn substitute_confirm_shows_question_progress_and_five_keys_at_design_widths() {
    for (w, h) in [(100, 30), (80, 24), (48, 18)] {
        let root = workspace();
        let ledger = root.path().join("src/ledger.rs");
        std::fs::write(&ledger, LEDGER).unwrap();
        let mut e = Editor::new_in(Buffer::from_text(""), root.path().to_path_buf());
        e.set_theme(ThemeId::Copper);
        e.open_fixture(&ledger).unwrap();
        e.wait_analysis();
        e.feed_text(":%s/entries/rows/gc<cr>yn");
        let grid = frame(&mut e, &mut settle_analysis(), (w, h));
        let question = (0..h)
            .map(|y| crate::row_symbols(&grid, y).collect::<String>())
            .find(|row| row.contains("replace entries with rows?"))
            .expect("question row painted");
        assert!(question.contains("3 of 7"), "{w}x{h}: {question:?}");
        let bottom: String = crate::row_symbols(&grid, h - 1).collect();
        assert!(bottom.contains("CONFIRM"), "{w}x{h}: {bottom:?}");
        for essential in ["y yes", "n no", "q stop"] {
            assert!(bottom.contains(essential), "{w}x{h}: {bottom:?}");
        }
        if w >= 80 {
            assert!(bottom.contains("a all the rest"), "{w}x{h}: {bottom:?}");
            assert!(bottom.contains("l this and stop"), "{w}x{h}: {bottom:?}");
        } else {
            assert!(!bottom.contains("all the rest"), "{w}x{h}: {bottom:?}");
            assert!(!bottom.contains("this and stop"), "{w}x{h}: {bottom:?}");
        }
        assert_golden(&format!("substitute-1-copper-{w}x{h}"), &grid);
    }
}
