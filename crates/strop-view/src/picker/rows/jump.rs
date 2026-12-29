//! Distances stay in walk order even when a query hides intermediate places.
use super::{emphasis, finish, plain, row_marker, Tokens};
use crate::file_name::{self, Role};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use strop_engine::view::{clip, rows::place::JumpColumns};
use strop_picker::JumpRow;

fn pad(spans: &mut Vec<Span<'static>>, start: usize) {
    let used = spans.iter().map(Span::width).fold(0, usize::saturating_add);
    if start > used {
        spans.push(plain(
            " ".repeat(start.saturating_sub(used)),
            Style::default(),
        ));
    }
}

/// Match coordinates count characters in `label:line  excerpt`, not screen
/// cells. A left-clipped folder retains the suffix's original coordinates.
fn columns(matches: &[u32], start: usize, hidden: usize) -> Vec<u32> {
    let offset = start.saturating_add(hidden);
    matches
        .iter()
        .filter_map(|&c| {
            let column = usize::try_from(c).ok()?.checked_sub(offset)?;
            if hidden > 0 && column == 0 {
                return None;
            }
            u32::try_from(column).ok()
        })
        .collect()
}

pub(super) fn jump_row(
    t: &Tokens,
    row: &JumpRow,
    matches: &[u32],
    slots: JumpColumns,
    width: u16,
    active: bool,
) -> Line<'static> {
    let cells = usize::from(width);
    let quiet = Style::default().fg(t.secondary);
    let mut spans = vec![
        row_marker(active, t),
        plain(" ", quiet),
        plain(row.lead.clone(), quiet),
    ];
    pad(&mut spans, slots.name);
    let suffix = format!(":{}", row.line);
    let room = cells
        .saturating_sub(slots.name)
        .saturating_sub(suffix.len());
    let name = clip::clip_end(&row.name, room);
    let folder_len = row.folder.chars().count();
    let name_len = row.name.chars().count();
    let number = folder_len.saturating_add(name_len);
    let subject = number.saturating_add(suffix.len()).saturating_add(2);
    spans.extend(emphasis(
        t,
        &name,
        &columns(matches, folder_len, 0),
        file_name::name_style(Role::Row, t),
    ));
    spans.extend(emphasis(t, &suffix, &columns(matches, number, 0), quiet));
    let end = slots
        .name
        .saturating_add(clip::width(&name))
        .saturating_add(suffix.len());
    if end.saturating_add(2) <= slots.folder {
        let stop = slots.excerpt.map_or(cells, |x| x.saturating_sub(2));
        let room = stop.saturating_sub(slots.folder);
        if room >= 2 && !row.folder.is_empty() {
            pad(&mut spans, slots.folder);
            let folder = clip::clip_start(&row.folder, room);
            let hidden = folder_len.saturating_sub(folder.chars().count());
            spans.extend(emphasis(
                t,
                &folder,
                &columns(matches, 0, hidden),
                file_name::dir_style(t),
            ));
        }
        if let Some(start) = slots.excerpt.filter(|_| !row.excerpt.is_empty()) {
            pad(&mut spans, start);
            spans.extend(emphasis(
                t,
                &row.excerpt,
                &columns(matches, subject, 0),
                quiet,
            ));
        }
    }
    finish(t, spans, width, active)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::style::Modifier;

    #[test]
    fn a_jump_clips_the_excerpt_then_the_folder_before_losing_a_name_or_line() {
        let mut row = JumpRow {
            lead: "2 back".into(),
            name: "界.rs".into(),
            folder: "crates/strop-engine/src/editor/picker/".into(),
            line: 123,
            excerpt: "start here".into(),
        };
        let mut slots = JumpColumns {
            name: 11,
            folder: 33,
            excerpt: Some(73),
        };
        let t = crate::tokens();
        let matched = u32::try_from(
            format!("{}{}:123  start ", row.folder, row.name)
                .chars()
                .count(),
        )
        .unwrap();
        let line = jump_row(&t, &row, &[matched], slots, 100, true);
        assert!(line
            .spans
            .iter()
            .any(|s| s.content == "h" && s.style.add_modifier.contains(Modifier::BOLD)));
        slots.excerpt = None;
        let text = jump_row(&t, &row, &[], slots, 48, true).to_string();
        assert!(
            text.contains("界.rs:123") && text.contains("picker/") && !text.contains("start here"),
            "{text}"
        );
        row.name = "長い".repeat(24);
        for w in 0..100 {
            let line = jump_row(&t, &row, &[], slots, w, false);
            assert!(line.width() <= usize::from(w));
            if w >= 18 {
                assert!(line.to_string().contains(":123"), "{w} {line}");
            }
        }
    }
}
