//! The picker painted from a hand-built value: no `Editor` anywhere.

use ratatui::backend::TestBackend;
use ratatui::Terminal;
use strop_engine::view::geometry::{prepare_picker, PreparedPicker};
use strop_engine::view::{
    Cards, Focus, PaneLayout, PickerView, PreviewBody, PreviewView, TabLine, TabWidths, View,
    ViewGeometry,
};
use strop_picker::{Item, Kind, Payload, Picker};

use crate::tokens;

fn item(text: &str) -> Item {
    Item {
        text: text.to_owned(),
        payload: Payload::Action(0),
        badge: None,
        facts: Default::default(),
    }
}

fn paint(preview: Option<PreviewView>) -> String {
    let geometry = ViewGeometry {
        columns: 120,
        rows: 30,
    };
    let mut picker = Picker::new(Kind::Files, vec![item("alpha.rs"), item("beta.rs")], false);
    let ranking = strop_picker::rank::rank(&picker.filter_request(), || false)
        .unwrap()
        .unwrap();
    assert!(picker.install_ranking(ranking));
    let prepared: PreparedPicker = prepare_picker(&picker, geometry);
    let cwd = std::path::Path::new("/work");
    let empty_marks = std::collections::HashMap::new();
    let view = View {
        tab_line: TabLine::default(),
        bottom: None,
        cmdline: None,
        echo: None,
        caret: None,
        cards: Cards::default(),
        which_key: None,
        completion: None,
        focus: Focus {
            source_position: false,
            geometry,
            theme: strop_core::theme::ThemeId::Copper,
            text_input: false,
            active: None,
            picker: Some(Kind::Files),
            layout: PaneLayout::default(),
        },
        has_panes: true,
        now: 0,
        picker: Some(PickerView {
            picker: &picker,
            title: picker.kind.title().trim(),
            streaming: false,
            search_all_files: false,
            query_highlights: &[],
            query_diagnosed: false,
            status_row: "",
            search_modes: None,
            suggestions: None,
            prepared: Some(prepared),
            replacer: None,
            review_deletion: false,
            cwd,
            tab_widths: TabWidths::fixed(4),
            applied_theme: strop_core::theme::ThemeId::Copper,
            git_marks: &empty_marks,
            preview,
        }),
        undo: None,
        panes: Vec::new(),
    };
    let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
    let mut cursor = None;
    terminal
        .draw(|frame| super::render_picker(&view, &tokens(), frame, &mut cursor))
        .unwrap();
    assert!(cursor.is_some(), "the query field owns the caret");
    format!("{}", terminal.backend())
}

#[test]
fn rows_and_title_come_from_the_value() {
    let screen = paint(None);
    assert!(screen.contains("alpha.rs"), "{screen}");
    assert!(screen.contains("beta.rs"), "{screen}");
}

#[test]
fn preview_header_and_lines_come_from_the_value() {
    let preview = PreviewView {
        authority: None,
        path: "src/alpha.rs".to_owned(),
        language: Some("Rust"),
        focus_line: Some(2),
        body: PreviewBody::Source {
            rope: ropey::Rope::from_str("fn one() {}\nfn two() {}\n"),
            tab: 4,
            window: 0..2,
            spans: Vec::new(),
            matched: None,
            live_replace: None,
        },
    };
    let screen = paint(Some(preview));
    assert!(screen.contains("src/alpha.rs:2"), "{screen}");
    assert!(screen.contains("fn two() {}"), "{screen}");
}
