//! Left-margin chrome (0011, 0032 §3): the blame column.

use ratatui::style::Style;

use super::super::style::Tokens;
use strop_engine::view::clip;

/// Blame gutter width: `sha˟7 author˟9 age˟3` + separators — the
/// engine-owned constant preparation's left inset clamps against.
/// Younger than this counts as "recent" → secondary (0011 §3).
const RECENT_SECS: i64 = 30 * 86400;
/// The blame cell for one buffer line, appended to `out`: `sha7
/// author9 age3`; returns its ink, muted for old commits, secondary for
/// recent ones and uncommitted lines (`0000000 you now`). Author clipping
/// and padding are display-cell work, so a wide name cannot change the
/// column's width.
pub(crate) fn blame_cell(
    t: &Tokens,
    line: &strop_git::memory::BlameLine,
    now: i64,
    out: &mut String,
) -> Style {
    let uncommitted = line.is_uncommitted();
    let recent = line.ts > 0 && now.saturating_sub(line.ts) < RECENT_SECS;
    let fg = if uncommitted || recent {
        t.secondary
    } else {
        t.muted
    };
    if uncommitted {
        out.push_str("0000000");
    } else {
        out.extend(line.sha.chars().take(7));
    }
    out.push(' ');
    let author = out.len();
    clip::push_end(out, &line.author, 9);
    let author_cells = clip::width(&out[author..]);
    out.extend(std::iter::repeat_n(
        ' ',
        9usize.saturating_sub(author_cells),
    ));
    out.push(' ');
    let age = line.age.chars().take(3);
    out.extend(std::iter::repeat_n(' ', 3 - age.clone().count()));
    out.extend(age);
    out.push(' ');
    Style::default().fg(fg)
}
