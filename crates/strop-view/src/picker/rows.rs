//! Picker result rows (0050, 0088 §2): per-kind composers over structured
//! payload fields — symbol chips, file basename-first, grep hits grouped
//! under one header per file (U7), diagnostics as severity + message +
//! location (U8). The selected LOGICAL row paints one full band (marker,
//! fields, trailing blanks) and query/match evidence is accent+bold on
//! top of it. Nothing here re-searches text or reparses display strings
//! beyond the fields the engine wrote.
use std::collections::HashMap;
use std::path::Path;

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Wrap};
use ratatui::Frame;

use super::super::card::{band, row_marker};
use super::super::file_name::{Label, Role};
use super::super::style::Tokens;
use strop_engine::view::clip;

mod file;
mod jump;
mod location;
mod search;
#[cfg(test)]
mod tests;

use file::file_row;
use search::{file_header, search_row, with_header, SearchMode};
use strop_engine::view::rows::place::{file_name_column, PlaceRow};

/// The main results list: one display line per logical row, plus a
/// header line wherever a Search hit opens a new file group.
#[expect(
    clippy::too_many_arguments,
    reason = "renders picker rows from resolved view pieces so unit tests can invoke it without an Editor"
)]
pub(super) fn render_results(
    frame: &mut Frame,
    t: &Tokens,
    area: Rect,
    picker: &strop_picker::Picker,
    replacer: Option<&strop_picker::Replacer>,
    git_marks: &HashMap<String, char>,
    root: &Path,
    tab_for_path: &impl Fn(&strop_core::workspace::ResourceLocation) -> usize,
) {
    let height = usize::from(area.height);
    if teaches(picker) {
        render_vocabulary(frame, t, area, picker);
        return;
    }
    let mut lines: Vec<Line> = Vec::with_capacity(height);
    lines.extend(empty_lines(t, picker));
    let name_column = if matches!(
        picker.kind,
        strop_picker::Kind::Files | strop_picker::Kind::Buffers
    ) {
        file_name_column(picker)
    } else {
        0
    };
    let results = Results {
        t,
        width: area.width,
        picker,
        replacer,
        git_marks,
        root,
        tab_for_path,
        name_column,
        jumps: (picker.kind == strop_picker::Kind::Jumps)
            .then(|| strop_engine::view::rows::place::JumpColumns::measure(picker, area.width)),
    };
    // the lines of the list come from `strop_engine::view::results`, which a click
    // on the list reads too
    for slot in strop_engine::view::results::lines(picker, height) {
        if lines.len() >= height {
            break;
        }
        lines.extend(results.line(slot));
    }
    lines.truncate(height);
    frame.render_widget(
        Paragraph::new(lines).style(Style::default().bg(t.surface)),
        area,
    );
}

/// An untouched Files or Search field: the list shows what to type.
fn teaches(picker: &strop_picker::Picker) -> bool {
    picker.rows.is_empty()
        && picker.inputs.search.text().is_empty()
        && matches!(
            picker.kind,
            strop_picker::Kind::Files | strop_picker::Kind::Search
        )
}

/// 0051 R02: the empty field teaches the vocabulary, read from the
/// surface's schema (0109 decision 7).
fn render_vocabulary(frame: &mut Frame, t: &Tokens, area: Rect, picker: &strop_picker::Picker) {
    let schema = picker.kind.schema();
    let lines = vec![
        quiet(t, schema.examples()),
        quiet(t, schema.bare.describe()),
    ];
    let help = Paragraph::new(lines)
        .style(Style::default().bg(t.surface))
        .wrap(Wrap { trim: true });
    frame.render_widget(help, area);
}

/// Why the list has no rows.
fn empty_lines(t: &Tokens, picker: &strop_picker::Picker) -> Vec<Line<'static>> {
    if !picker.rows.is_empty() {
        return Vec::new();
    }
    if picker.inputs.search.text().is_empty() {
        let why = if picker.streaming {
            " loading…"
        } else if !picker.items.is_empty() {
            " preparing results…"
        } else {
            " no entries available"
        };
        return vec![quiet(t, why)];
    }
    // 0050 §8: an empty filtered set is explained, never a blank card
    // with a nonzero count
    let noun = match picker.kind {
        strop_picker::Kind::Search => "matches".to_string(),
        strop_picker::Kind::Jumps
        | strop_picker::Kind::Symbols
        | strop_picker::Kind::WorkspaceSymbols
        | strop_picker::Kind::Files
        | strop_picker::Kind::Buffers
        | strop_picker::Kind::Diagnostics
        | strop_picker::Kind::Locations
        | strop_picker::Kind::RemoteHosts
        | strop_picker::Kind::RemoteAddress
        | strop_picker::Kind::Actions
        | strop_picker::Kind::TabSize
        | strop_picker::Kind::Theme
        | strop_picker::Kind::Branches => format!("{} match", picker.kind.title().trim()),
    };
    vec![
        Line::from(Span::styled(
            format!(" No {noun} “{}”", picker.inputs.search.text()),
            Style::default().fg(t.secondary),
        )),
        quiet(t, " edit query"),
    ]
}

/// What each line of one result list is composed from.
struct Results<'a, F: Fn(&strop_core::workspace::ResourceLocation) -> usize> {
    t: &'a Tokens,
    width: u16,
    picker: &'a strop_picker::Picker,
    replacer: Option<&'a strop_picker::Replacer>,
    git_marks: &'a HashMap<String, char>,
    root: &'a Path,
    tab_for_path: &'a F,
    name_column: usize,
    jumps: Option<strop_engine::view::rows::place::JumpColumns>,
}

impl<F: Fn(&strop_core::workspace::ResourceLocation) -> usize> Results<'_, F> {
    fn line(&self, slot: strop_engine::view::results::Line) -> Option<Line<'static>> {
        use strop_engine::view::results::Part;
        let picker = self.picker;
        let row = picker.rows.get(slot.row)?;
        let item = picker.items.get(row.item)?;
        let grep = match (picker.kind == strop_picker::Kind::Search, &item.payload) {
            (true, strop_picker::Payload::Grep { location, .. }) => Some(location),
            (_, _) => None,
        };
        let active = slot.row == picker.selected;
        match (slot.part, grep) {
            (Part::Header, Some(location)) => {
                let header = if picker.inputs.replacement_visible {
                    with_header
                } else {
                    file_header
                };
                Some(header(
                    self.t,
                    location,
                    self.root,
                    picker.file_match_count(row.item),
                    self.width,
                ))
            }
            (Part::Row, Some(location)) => Some(search_row(
                self.t,
                item,
                if picker.inputs.replacement_visible {
                    SearchMode::With(self.replacer)
                } else {
                    SearchMode::Find
                },
                picker.is_excluded(row.item),
                self.width,
                active,
                (self.tab_for_path)(location),
            )),
            (Part::Row, None) => self.row(row, item, active),
            (Part::Header, None) => None,
        }
    }

    /// A row of any list but Search's hits, by the list's kind.
    fn row(
        &self,
        row: &strop_picker::Row,
        item: &strop_picker::Item,
        active: bool,
    ) -> Option<Line<'static>> {
        let (t, picker, width) = (self.t, self.picker, self.width);
        let match_cols = picker.match_columns(row);
        Some(match picker.kind {
            strop_picker::Kind::Symbols | strop_picker::Kind::WorkspaceSymbols => {
                symbol_row(t, item, match_cols, width, active)
            }
            strop_picker::Kind::Files | strop_picker::Kind::Buffers => file_row(
                t,
                self.place(item),
                match_cols,
                self.name_column,
                width,
                active,
            ),
            strop_picker::Kind::Diagnostics => diagnostic_row(t, item, self.root, width, active),
            strop_picker::Kind::Locations => {
                location::location_row(t, item, match_cols, self.root, width, active)
            }
            strop_picker::Kind::Theme => match &item.payload {
                strop_picker::Payload::ThemeChoice(id) => {
                    theme_row(t, *id, match_cols, width, active)
                }
                strop_picker::Payload::File(_)
                | strop_picker::Payload::Buffer(_)
                | strop_picker::Payload::Grep { .. }
                | strop_picker::Payload::Symbol { .. }
                | strop_picker::Payload::Remote { .. }
                | strop_picker::Payload::WorkspaceRoot(_)
                | strop_picker::Payload::RemoteDirectory(_)
                | strop_picker::Payload::RemoteConnect(_)
                | strop_picker::Payload::Action(_)
                | strop_picker::Payload::Jump { .. }
                | strop_picker::Payload::IndentChoice(_)
                | strop_picker::Payload::ProjectStatus(_)
                | strop_picker::Payload::Branch(_) => {
                    generic_row(t, item, match_cols, width, active)
                }
            },
            strop_picker::Kind::Jumps => {
                let Some((place, slots)) = picker.jump_row(row.item).zip(self.jumps) else {
                    debug_assert!(false, "jump without its place");
                    return None;
                };
                jump::jump_row(t, place, match_cols, slots, width, active)
            }
            strop_picker::Kind::Actions => action_row(t, item, match_cols, width, active),
            strop_picker::Kind::RemoteHosts => remote_row(t, item, match_cols, width, active),
            strop_picker::Kind::Search
            | strop_picker::Kind::RemoteAddress
            | strop_picker::Kind::TabSize
            | strop_picker::Kind::Branches => generic_row(t, item, match_cols, width, active),
        })
    }

    /// A Files or Buffers row's facts.
    fn place<'i>(&'i self, item: &'i strop_picker::Item) -> PlaceRow<'i> {
        let picker = self.picker;
        PlaceRow::new(
            &item.text,
            picker.open_row(item),
            picker.kind,
            picker.inputs.search.text().is_empty(),
        )
        .with_git_mark(
            (picker.kind == strop_picker::Kind::Files)
                .then(|| self.git_marks.get(&item.text).copied())
                .flatten(),
        )
    }
}

fn quiet(t: &Tokens, text: impl Into<std::borrow::Cow<'static, str>>) -> Line<'static> {
    Line::from(Span::styled(text, Style::default().fg(t.muted)))
}

/// Pad a row to the full width and print every cell; the band covers
/// the blanks (0050 §4). Content past the width clips with an ellipsis.
fn finish(t: &Tokens, mut spans: Vec<Span<'static>>, width: u16, active: bool) -> Line<'static> {
    if width == 0 {
        return Line::default();
    }
    for span in &mut spans {
        if span.content.chars().any(char::is_control) {
            span.content = strop_core::layout::printable_text(span.content.as_ref())
                .into_owned()
                .into();
        }
    }
    let total: usize = spans.iter().map(Span::width).sum();
    let clipped = total > usize::from(width);
    let budget = usize::from(width).saturating_sub(usize::from(clipped));
    let mut used = 0usize;
    let mut output = Vec::new();
    for mut span in spans {
        if used >= budget {
            break;
        }
        if span.width() > budget.saturating_sub(used) {
            let mut prefix = String::new();
            for grapheme in
                unicode_segmentation::UnicodeSegmentation::graphemes(span.content.as_ref(), true)
            {
                let cells = clip::width(grapheme);
                if used.saturating_add(cells) > budget {
                    break;
                }
                prefix.push_str(grapheme);
                used = used.saturating_add(cells);
            }
            span.content = prefix.into();
            output.push(span);
            break;
        }
        used = used.saturating_add(span.width());
        output.push(span);
    }
    if clipped {
        output.push(Span::styled("…", Style::default().fg(t.muted)));
    }
    band(Line::from(output), width, active, t)
}

/// Emphasize the query match inside a field's text: bold text,
/// never background blocks (0001 §4). `cols` are char indices.
fn emphasis(t: &Tokens, value: &str, cols: &[u32], base: Style) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut character = 0usize;
    let mut run = String::new();
    let mut run_matched = false;
    let flush = |spans: &mut Vec<Span<'static>>, run: &mut String, matched: bool| {
        if run.is_empty() {
            return;
        }
        let style = if matched {
            base.fg(t.text)
                .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
        } else {
            base
        };
        spans.push(Span::styled(std::mem::take(run), style));
    };
    for (glyph, grapheme) in strop_core::layout::RopeGraphemes::new(value.into(), 4) {
        let end = character.saturating_add(grapheme.chars().count());
        let matched = cols.iter().any(|&column| {
            usize::try_from(column).is_ok_and(|column| character <= column && column < end)
        });
        character = end;
        if glyph.width == 0 {
            continue;
        }
        if matched != run_matched {
            flush(&mut spans, &mut run, run_matched);
            run_matched = matched;
        }
        run.push_str(strop_core::layout::printable_grapheme(&grapheme));
    }
    flush(&mut spans, &mut run, run_matched);
    spans
}

fn plain(text: impl Into<String>, style: Style) -> Span<'static> {
    Span::styled(text.into(), style)
}

// ---- symbols --------------------------------------------------------------

/// The kind chip slot: 9 cells including padding, so names share one
/// left edge across `fn` and `variant` rows (0050 §5). Quiet semantic
/// foreground — never a saturated badge background.
const CHIP_W: usize = 9;

fn chip(t: &Tokens, badge: Option<&str>) -> Span<'static> {
    let label = badge.unwrap_or("");
    Span::styled(
        format!(" {:<7} ", label),
        Style::default().fg(t.kind(label)),
    )
}

/// ` chip  name  container                  :line` — location holds the
/// right edge; the container drops before the name truncates.
fn symbol_row(
    t: &Tokens,
    item: &strop_picker::Item,
    match_cols: &[u32],
    width: u16,
    active: bool,
) -> Line<'static> {
    let (name, container, location) = symbol_fields(item);
    let budget = usize::from(width).saturating_sub(CHIP_W.saturating_add(1));
    let loc_w = clip::width(&location);
    let name_w = if location.is_empty() {
        budget
    } else {
        budget.saturating_sub(loc_w.saturating_add(1))
    };
    let name_budget = name_w.saturating_sub(if container.is_empty() { 0 } else { 1 });
    let mut spans = vec![row_marker(active, t), chip(t, item.badge.as_deref())];
    let name_chars = clip::width(&name);
    if name_chars <= name_budget {
        spans.extend(emphasis(t, &name, match_cols, Style::default().fg(t.text)));
        let used = CHIP_W.saturating_add(1).saturating_add(name_chars);
        // container sits after the name; pad between the fields
        if !container.is_empty()
            && used
                .saturating_add(1)
                .saturating_add(clip::width(&container))
                .saturating_add(loc_w)
                < usize::from(width)
        {
            spans.push(plain(" ", Style::default()));
            spans.extend(emphasis(
                t,
                &container,
                &[],
                Style::default().fg(t.secondary),
            ));
        } else if used < usize::from(width) {
            spans.push(plain(" ", Style::default()));
        }
    } else {
        let clipped = clip::clip_end(&name, name_budget);
        spans.extend(emphasis(
            t,
            &clipped,
            match_cols,
            Style::default().fg(t.text),
        ));
    }
    if !location.is_empty() {
        let used: usize = spans.iter().map(Span::width).sum();
        let pad = usize::from(width).saturating_sub(used.saturating_add(loc_w).saturating_add(1));
        spans.push(plain(" ".repeat(pad.max(1)), Style::default()));
        spans.push(plain(&location, Style::default().fg(t.secondary)));
    }
    finish(t, spans, width, active)
}

/// (name, container, location) from the symbol row's own construction
/// fields — the text is `name  container · :line` from the Symbols arm.
fn symbol_fields(item: &strop_picker::Item) -> (String, String, String) {
    // the Symbols arm writes "name  container · :line" or "name  · :line";
    // status rows write "name  path · reason" (0063 §2)
    let text = item.text.trim_end();
    let (head, tail) = text.rsplit_once('·').unwrap_or((text, ""));
    let location = match &item.payload {
        // A project status row's right-edge field is its reason.
        strop_picker::Payload::ProjectStatus(_) => tail.trim().to_string(),
        strop_picker::Payload::File(_)
        | strop_picker::Payload::Buffer(_)
        | strop_picker::Payload::Grep { .. }
        | strop_picker::Payload::Symbol { .. }
        | strop_picker::Payload::Remote { .. }
        | strop_picker::Payload::WorkspaceRoot(_)
        | strop_picker::Payload::RemoteDirectory(_)
        | strop_picker::Payload::RemoteConnect(_)
        | strop_picker::Payload::Action(_)
        | strop_picker::Payload::Jump { .. }
        | strop_picker::Payload::IndentChoice(_)
        | strop_picker::Payload::ThemeChoice(_)
        | strop_picker::Payload::Branch(_) => item
            .facts()
            .line
            .map_or_else(String::new, |line| format!(":{line}")),
    };
    let mut parts = head.splitn(2, "  ");
    let name = parts.next().unwrap_or("").trim().to_string();
    let container = parts
        .next()
        .map(|c| c.trim().to_string())
        .unwrap_or_default();
    (name, container, location)
}

// ---- paths ----------------------------------------------------------------

/// Query matches fall on the directory or on the name: matches inside
/// the basename shift into the name's own coordinates, matches in the
/// directory emphasize the context field (0050 §6).
fn split_match_cols(match_cols: &[u32], dir_chars: usize, name_off: usize) -> (Vec<u32>, Vec<u32>) {
    let dir_cols = match_cols
        .iter()
        .copied()
        .filter(|c| usize::try_from(*c).is_ok_and(|c| c < dir_chars))
        .collect();
    let name_cols = match_cols
        .iter()
        .filter_map(|c| c.checked_sub(u32::try_from(name_off).unwrap_or(u32::MAX)))
        .collect();
    (dir_cols, name_cols)
}

// ---- themes ---------------------------------------------------------------

/// Selection and application are separate: the band marks the cursor and
/// `●` (rule 5) marks the live palette. Six swatches — base, surface,
/// text, secondary, keyword, string — preview the palette's planes and ink.
fn theme_row(
    t: &Tokens,
    id: strop_core::theme::ThemeId,
    match_cols: &[u32],
    width: u16,
    active: bool,
) -> Line<'static> {
    let applied = id == t.id;
    let mut spans = vec![row_marker(active, t), plain(" ", Style::default())];
    spans.extend(emphasis(
        t,
        id.label(),
        match_cols,
        Style::default().fg(if active { t.text } else { t.secondary }),
    ));
    if applied {
        spans.push(plain(" ●", Style::default().fg(t.text)));
    }
    // A complete strip is right-aligned only after the whole label fits.
    // Narrow rows retain the selection, application mark and name instead.
    let used: usize = spans.iter().map(Span::width).sum();
    let wide = usize::from(width);
    if wide >= 24 && wide >= used.saturating_add(8) {
        spans.push(plain(
            " ".repeat(wide.saturating_sub(used).saturating_sub(7)),
            Style::default(),
        ));
        let palette = id.palette();
        for role in [
            palette.bg.base,
            palette.bg.surface,
            palette.fg.text,
            palette.fg.secondary,
            palette.syn.keyword,
            palette.syn.string,
        ] {
            spans.push(Span::styled(
                "■",
                Style::default().fg(crate::style::color(role)),
            ));
        }
    }
    finish(t, spans, width, active)
}

// ---- diagnostics ------------------------------------------------------------

/// `▌ ● cannot find function …      editmap.rs:25` (U8). The badge and
/// filter subject survive both local and remote paths with spaces.
fn diagnostic_row(
    t: &Tokens,
    item: &strop_picker::Item,
    root: &Path,
    width: u16,
    active: bool,
) -> Line<'static> {
    let (location, line) = match &item.payload {
        strop_picker::Payload::Grep { location, line, .. } => {
            (Label::from_location(location, root), *line)
        }
        strop_picker::Payload::Remote {
            endpoint,
            path,
            line,
            ..
        } => (
            Label::from_location(
                &strop_core::workspace::ResourceLocation::remote(endpoint.clone(), path.clone()),
                root,
            ),
            *line,
        ),
        strop_picker::Payload::File(_)
        | strop_picker::Payload::Buffer(_)
        | strop_picker::Payload::Symbol { .. }
        | strop_picker::Payload::WorkspaceRoot(_)
        | strop_picker::Payload::RemoteDirectory(_)
        | strop_picker::Payload::RemoteConnect(_)
        | strop_picker::Payload::Action(_)
        | strop_picker::Payload::Jump { .. }
        | strop_picker::Payload::IndentChoice(_)
        | strop_picker::Payload::ThemeChoice(_)
        | strop_picker::Payload::ProjectStatus(_)
        | strop_picker::Payload::Branch(_) => return generic_row(t, item, &[], width, active),
    };
    let (glyph, color) = match item.badge.as_deref() {
        Some("E") => ("●", t.diag.error),
        Some("W") => ("▲", t.diag.warning),
        Some("I") => ("ℹ", t.diag.info),
        _ => ("·", t.diag.hint),
    };
    let mut spans = vec![
        row_marker(active, t),
        plain(format!(" {glyph} "), Style::default().fg(color)),
    ];
    let message = item.facts().text.replace('\n', " · ");
    let number = format!(":{line}");
    // After the marker and severity, the message gets first claim on half
    // the row. Clip the path from the left, never the authority or number.
    let budget = usize::from(width).saturating_sub(4);
    let reserve = clip::width(&message).min(budget.div_ceil(2));
    let path_room = budget.saturating_sub(reserve.saturating_add(2).saturating_add(number.len()));
    let place = location.clipped(path_room);
    let place_width = place.width();
    if place_width > path_room || (place.path == "…" && place.path != location.path) {
        spans.push(plain(message, Style::default().fg(t.text)));
        return finish(t, spans, width, active);
    }
    let left = budget.saturating_sub(place_width.saturating_add(number.len()));
    let message = clip::clip_end(&message, left.saturating_sub(2));
    let gap = left.saturating_sub(clip::width(&message));
    spans.push(plain(message.into_owned(), Style::default().fg(t.text)));
    spans.push(plain(" ".repeat(gap), Style::default()));
    spans.extend(place.spans(Role::Row, t));
    spans.push(plain(number, Style::default().fg(t.secondary)));
    finish(t, spans, width, active)
}

// ---- remote host rows ------------------------------------------------

fn remote_row(
    t: &Tokens,
    item: &strop_picker::Item,
    match_cols: &[u32],
    width: u16,
    active: bool,
) -> Line<'static> {
    match &item.payload {
        strop_picker::Payload::RemoteConnect(Some(_)) => {
            let base = Style::default().fg(t.text);
            let mut spans = vec![row_marker(active, t), plain(" ", Style::default())];
            if let Some(target) = item.text.strip_prefix("Connect to ") {
                spans.push(plain("Connect to ", base));
                spans.push(plain(target, base.add_modifier(Modifier::BOLD)));
            } else {
                spans.push(plain(item.text.as_str(), base.add_modifier(Modifier::BOLD)));
            }
            finish(t, spans, width, active)
        }
        strop_picker::Payload::RemoteConnect(None) => {
            let spans = vec![
                row_marker(active, t),
                plain(" ", Style::default()),
                plain(item.text.as_str(), Style::default().fg(t.text)),
            ];
            finish(t, spans, width, active)
        }
        strop_picker::Payload::File(_)
        | strop_picker::Payload::Buffer(_)
        | strop_picker::Payload::Grep { .. }
        | strop_picker::Payload::Symbol { .. }
        | strop_picker::Payload::Remote { .. }
        | strop_picker::Payload::WorkspaceRoot(_)
        | strop_picker::Payload::RemoteDirectory(_)
        | strop_picker::Payload::Action(_)
        | strop_picker::Payload::Jump { .. }
        | strop_picker::Payload::IndentChoice(_)
        | strop_picker::Payload::ThemeChoice(_)
        | strop_picker::Payload::ProjectStatus(_)
        | strop_picker::Payload::Branch(_) => generic_row(t, item, match_cols, width, active),
    }
}

// ---- generic rows ----------------------------------------------------

fn action_row(
    t: &Tokens,
    item: &strop_picker::Item,
    match_cols: &[u32],
    width: u16,
    active: bool,
) -> Line<'static> {
    let Some(subject) = &item.facts.subject else {
        return generic_row(t, item, match_cols, width, active);
    };
    let split = usize::try_from(subject.start)
        .ok()
        .filter(|&byte| item.text.is_char_boundary(byte))
        .map(|byte| item.text[..byte].chars().count())
        .unwrap_or(0);
    if split == 0 {
        return generic_row(t, item, match_cols, width, active);
    }
    let text = clip::clip_end(&item.text, usize::from(width.saturating_sub(2)));
    let base = Style::default().fg(if active { t.text } else { t.secondary });
    let mut spans = vec![row_marker(active, t), plain(" ", Style::default())];
    let total = text.chars().count();
    let (label, detail) = split_chars(&text, split.min(total));
    spans.extend(emphasis(t, label, match_cols, base));
    let detail_cols: Vec<u32> = match_cols
        .iter()
        .filter_map(|c| c.checked_sub(u32::try_from(split).unwrap_or(u32::MAX)))
        .collect();
    spans.extend(emphasis(t, detail, &detail_cols, base.fg(t.muted)));
    finish(t, spans, width, active)
}

fn generic_row(
    t: &Tokens,
    item: &strop_picker::Item,
    match_cols: &[u32],
    width: u16,
    active: bool,
) -> Line<'static> {
    let text = clip::clip_end(&item.text, usize::from(width.saturating_sub(2)));
    let dim_prefix = locator_prefix_chars(item);
    let base = Style::default().fg(if active { t.text } else { t.secondary });
    let mut spans = vec![row_marker(active, t), plain(" ", Style::default())];
    let total = text.chars().count();
    let (locator, rest) = split_chars(&text, dim_prefix.min(total));
    spans.extend(emphasis(t, locator, match_cols, base.fg(t.muted)));
    let rest_cols: Vec<u32> = match_cols
        .iter()
        .filter_map(|c| c.checked_sub(u32::try_from(dim_prefix).unwrap_or(u32::MAX)))
        .collect();
    spans.extend(emphasis(t, rest, &rest_cols, base));
    finish(t, spans, width, active)
}

fn split_chars(text: &str, chars: usize) -> (&str, &str) {
    let byte = text
        .char_indices()
        .nth(chars)
        .map_or(text.len(), |(byte, _)| byte);
    text.split_at(byte)
}

/// Chars of the row text that form the locator (dimmed): computed from
/// the payload's structured fields, never by parsing the text.
fn locator_prefix_chars(item: &strop_picker::Item) -> usize {
    use strop_picker::Payload;
    match &item.payload {
        // file rows: dim the directory portion, the name stays bright
        Payload::File(path) => {
            let text = path.display().to_string();
            text.rfind('/')
                .map_or(0, |i| text[..i.saturating_add(1)].chars().count())
        }
        // grep hits render "{path}:{line} · …": dim through the number
        Payload::Grep { location, line, .. } => location
            .label()
            .chars()
            .count()
            .saturating_add(1)
            .saturating_add(digits(*line)),
        Payload::Jump { .. } => 0,
        // remote hits render "{endpoint}{path}:{line}"
        Payload::Remote {
            endpoint,
            path,
            line,
            ..
        } => endpoint
            .to_string()
            .chars()
            .count()
            .saturating_add(path.display().to_string().chars().count())
            .saturating_add(1)
            .saturating_add(digits(*line)),
        Payload::Buffer(_)
        | Payload::Symbol { .. }
        | Payload::WorkspaceRoot(_)
        | Payload::RemoteDirectory(_)
        | Payload::RemoteConnect(_)
        | Payload::Action(_)
        | Payload::IndentChoice(_)
        | Payload::ThemeChoice(_)
        | Payload::ProjectStatus(_)
        | Payload::Branch(_) => 0,
    }
}

fn digits(mut n: usize) -> usize {
    let mut d = 1usize;
    while n >= 10 {
        n = n.checked_div(10).unwrap_or(0);
        d = usize::saturating_add(d, 1);
    }
    d
}
