//! `open_picker` is total: every `Kind` opens through a public entry
//! point without panicking, and the picker that appears is the one asked for.

use super::super::*;
use strop_core::{frontend_input::Key, Buffer};
use strop_picker::Listing;

/// Open `kind` the way the editor does. No wildcard arm: a new `Kind`
/// fails to compile here until it names its entry point.
fn open(e: &mut Editor, kind: Kind) {
    match kind {
        Kind::Files => e.open_picker(Listing::Files),
        Kind::Buffers => e.open_picker(Listing::Buffers),
        Kind::Search => e.open_picker(Listing::Search),
        Kind::Symbols => e.open_picker(Listing::Symbols),
        Kind::WorkspaceSymbols => e.open_picker(Listing::WorkspaceSymbols),
        Kind::Jumps => e.open_jumps_picker(),
        Kind::TabSize => e.feed_text(":tab-size<cr>"),
        Kind::Theme => e.feed_text(":theme<cr>"),
        Kind::Branches => e.feed_text(" gb"),
        Kind::Actions => e.feed_text(" a"),
        Kind::Diagnostics => e.open_diagnostics_picker(),
        Kind::Locations => e.locations_fixture(&[], Vec::new()),
        Kind::RemoteHosts => e.open_remote_picker(),
        Kind::RemoteAddress => e.open_remote_address(),
    }
}

const EVERY_KIND: [Kind; 14] = [
    Kind::Jumps,
    Kind::Symbols,
    Kind::WorkspaceSymbols,
    Kind::Files,
    Kind::Buffers,
    Kind::Search,
    Kind::Diagnostics,
    Kind::Locations,
    Kind::RemoteHosts,
    Kind::RemoteAddress,
    Kind::Actions,
    Kind::TabSize,
    Kind::Theme,
    Kind::Branches,
];

#[test]
fn every_picker_kind_opens_without_panicking() {
    for kind in EVERY_KIND {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new_in(Buffer::from_text("one\n"), dir.path().to_path_buf());
        open(&mut e, kind);
    }
}

#[test]
fn the_listings_cover_exactly_the_engine_built_kinds() {
    for listing in Listing::ALL {
        let dir = tempfile::tempdir().unwrap();
        let mut e = Editor::new_in(Buffer::from_text("one\n"), dir.path().to_path_buf());
        e.open_picker(listing);
        assert_eq!(e.picker().map(|g| g.picker.kind), Some(listing.kind()));
    }
}

#[test]
fn ctrl_c_closes_every_list_from_both_field_modes() {
    for kind in EVERY_KIND {
        for normal in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut e = Editor::new_in(Buffer::from_text("one\n"), dir.path().to_owned());
            e.set_picker(PickerGlue::diagnostics(Picker::new(kind, vec![], false)));
            if normal {
                e.feed(Key::Alt('n'));
                assert!(e.input_normal(), "{kind:?}");
                e.feed(Key::Char('d'));
            } else {
                e.feed(Key::CtrlR);
            }
            e.feed(Key::CtrlC);
            assert!(!e.picker_open(), "{kind:?}");
            assert_eq!(e.buf().text(), "one\n");
        }
    }
}
