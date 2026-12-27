//! Frontend conformance (#486): the same scenario through `strop headless`,
//! `--ui-stdio` and the terminal paints the same cells. This binary runs the
//! bridge against the headless oracle; the terminal runner lives in the
//! `terminal_editor` binary (tests/terminal_editor/conformance.rs) because it
//! needs the PTY harness. Both read `scenarios/`.
mod bridge;
mod scenario;

macro_rules! scenarios {
    ($($name:ident),* $(,)?) => {
        $( #[test] fn $name() { bridge::conform(stringify!($name)) } )*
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
fn every_scenario_file_is_a_test() {
    assert_eq!(
        scenario::names(),
        LISTED,
        "list each scenarios/*.strop in `scenarios!`"
    );
}
