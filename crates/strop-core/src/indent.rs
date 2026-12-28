//! Indentation detection and resolution (indent detection RFC, #331): what
//! a file's leading whitespace shows, and which source decides each
//! property of the buffer's indent.
//!
//! The engine samples a file into `Lead`s (one per evidence line), `tally`
//! counts them, `verdict` reads the counts, and `resolve` takes each
//! property from the strongest source that names it: an override, the
//! file's lines, the language, the configuration.
//!
//! Contracts (pinned by unit and property tests below):
//!
//! - `tally` counts tab-led, space-led and wide lines, lines off each
//!   candidate width's grid, and steps of each width between adjacent
//!   lines without a tab (saturating at `u32::MAX`);
//! - no indented line gives `Unknown`; tab-led lines alone give `Tabs`;
//! - a space width is one of `WIDTHS`, some line steps exactly that far
//!   past the line before it, four fifths of the space-led lines sit on its
//!   grid, and no wider candidate has both;
//! - a file printed at one width `k` with no tab detects as `Spaces { width: k }`;
//! - with both kinds present, tabs or spaces win only by two to one;
//! - `resolve` takes each property from the first source naming it, a tab
//!   style has one width, and both widths are 1 to 16;
//! - `reach` is the column leading whitespace reaches, and the whitespace
//!   `layout` writes for a column reaches exactly that column.

/// The leading whitespace of one sampled line: `tabs` tabs, then `spaces`
/// spaces.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Lead {
    pub tabs: u32,
    pub spaces: u32,
}

/// Candidate indent widths, widest first.
pub const WIDTHS: [u32; 4] = [8, 4, 3, 2];

/// What a sample shows. `steps[i]` and `off[i]` are per `WIDTHS[i]`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tally {
    /// Lines that start with a tab.
    pub tab_led: u32,
    /// Lines that start with two or more spaces.
    pub space_led: u32,
    /// Of those, lines with eight or more spaces.
    pub wide: u32,
    /// Lines exactly that many spaces deeper than the line before them,
    /// neither starting with a tab.
    pub steps: [u32; 4],
    /// Space-led lines whose depth is not a multiple of the width.
    pub off: [u32; 4],
}

/// What a file's lines say about its indentation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Unknown,
    Tabs,
    Spaces {
        width: u32,
    },
    /// Space indentation of `width` in a file that stores eight columns as
    /// a tab.
    SpacesAndTabs {
        width: u32,
    },
}

/// How new indentation is typed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    Spaces,
    Tabs,
}

/// What one source says; `None` leaves a property to the next source.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Say {
    pub style: Option<Style>,
    pub width: Option<u32>,
    pub tab: Option<u32>,
}

/// The resolved indent: the style, the indent width (Vim's `shiftwidth`),
/// the columns a tab advances (Vim's `tabstop`), and for style, width and
/// tab the index of the source each came from (`sources.len()` for the
/// fallback).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Indent {
    pub style: Style,
    pub width: u32,
    pub tab: u32,
    pub from: [usize; 3],
}

/// Count the space-led line at depth `spaces` off each width's grid.
fn count_off(mut off: [u32; 4], spaces: u32) -> [u32; 4] {
    let mut k = 0;
    while k < 4 {
        let rest = spaces % WIDTHS[k];
        if rest != 0 {
            off[k] = off[k].saturating_add(1);
        }
        k += 1;
    }
    off
}

/// How many spaces deeper `line` is than `before`, when neither starts with
/// a tab; 0 otherwise.
fn rise(before: Lead, line: Lead) -> u32 {
    if before.tabs != 0 || line.tabs != 0 {
        return 0;
    }
    line.spaces.saturating_sub(before.spaces)
}

/// Count a step of `rise` spaces against the width it equals.
fn count_step(mut steps: [u32; 4], rise: u32) -> [u32; 4] {
    let mut k = 0;
    while k < 4 {
        if rise == WIDTHS[k] {
            steps[k] = steps[k].saturating_add(1);
        }
        k += 1;
    }
    steps
}

/// The counts with one more line, apart from its step.
fn count_line(mut t: Tally, line: Lead) -> Tally {
    if line.tabs != 0 {
        t.tab_led = t.tab_led.saturating_add(1);
    } else if line.spaces >= 2 {
        t.space_led = t.space_led.saturating_add(1);
        if line.spaces >= 8 {
            t.wide = t.wide.saturating_add(1);
        }
        t.off = count_off(t.off, line.spaces);
    }
    t
}

/// The counts of a sample.
pub fn tally(lines: &[Lead]) -> Tally {
    let mut t = Tally {
        tab_led: 0,
        space_led: 0,
        wide: 0,
        steps: [0; 4],
        off: [0; 4],
    };
    let mut i = 0;
    while i < lines.len() {
        t = count_line(t, lines[i]);
        if i > 0 {
            t.steps = count_step(t.steps, rise(lines[i - 1], lines[i]));
        }
        i += 1;
    }
    t
}

/// The widest candidate some line steps by with four fifths of the
/// space-led lines on its grid; 0 when there is none.
fn width(t: &Tally) -> u32 {
    let mut found = 0;
    let mut k = 0;
    while found == 0 && k < 4 {
        if t.steps[k] >= 1 && 5 * (t.off[k] as u64) <= t.space_led as u64 {
            found = WIDTHS[k];
        }
        k += 1;
    }
    found
}

/// What the counts say.
pub fn verdict(t: &Tally) -> Verdict {
    if t.space_led == 0 {
        return if t.tab_led == 0 {
            Verdict::Unknown
        } else {
            Verdict::Tabs
        };
    }
    let w = width(t);
    if t.tab_led == 0 {
        return if w == 0 {
            Verdict::Unknown
        } else {
            Verdict::Spaces { width: w }
        };
    }
    let tabs = t.tab_led as u64;
    let spaces = t.space_led as u64;
    // space lines stop below eight columns and are a real share of the file
    let packed = w != 0 && w < 8 && 10 * (t.wide as u64) <= spaces && 4 * spaces >= tabs;
    if packed {
        Verdict::SpacesAndTabs { width: w }
    } else if tabs >= 2 * spaces {
        Verdict::Tabs
    } else if w != 0 && spaces >= 2 * tabs {
        Verdict::Spaces { width: w }
    } else {
        Verdict::Unknown
    }
}

/// A width held to 1..=16 columns.
fn clamp(width: u32) -> u32 {
    if width == 0 {
        1
    } else if width > 16 {
        16
    } else {
        width
    }
}

/// One property after source `i`: what `say` names, unless an earlier
/// source already named it (`from` is not `n`).
fn first<T>(say: Option<T>, current: T, from: usize, i: usize, n: usize) -> (T, usize) {
    if from == n {
        if let Some(value) = say {
            return (value, i);
        }
    }
    (current, from)
}

/// Each property from the first of `sources` (strongest first) that names
/// it, the fallback style and width otherwise; a tab style has one width.
pub fn resolve(sources: &[Say], fallback_style: Style, fallback_width: u32) -> Indent {
    let n = sources.len();
    let mut style = fallback_style;
    let mut width = fallback_width;
    let mut tab = fallback_width;
    let mut style_from = n;
    let mut width_from = n;
    let mut tab_from = n;
    let mut i = 0;
    while i < n {
        let say = sources[i];
        (style, style_from) = first(say.style, style, style_from, i, n);
        (width, width_from) = first(say.width, width, width_from, i, n);
        (tab, tab_from) = first(say.tab, tab, tab_from, i, n);
        i += 1;
    }
    finish(style, style_from, width, width_from, tab, tab_from)
}

/// The resolved indent: a tab style has one width, and both widths are
/// held to 1..=16.
fn finish(
    style: Style,
    style_from: usize,
    mut width: u32,
    mut width_from: usize,
    tab: u32,
    tab_from: usize,
) -> Indent {
    if let Style::Tabs = style {
        width = tab;
        width_from = tab_from;
    }
    Indent {
        style,
        width: clamp(width),
        tab: clamp(tab),
        from: [style_from, width_from, tab_from],
    }
}

/// A tab stop every `tab` columns; a zero width is one column.
fn stop(tab: u32) -> u32 {
    if tab == 0 {
        1
    } else {
        tab
    }
}

/// The column the leading whitespace of `line` reaches (Vim's indent of a
/// line): a space advances one column, a tab to the next multiple of `tab`;
/// the first other byte ends the indentation. Saturates at `u32::MAX`.
pub fn reach(line: &[u8], tab: u32) -> u32 {
    let tab = stop(tab);
    let mut column: u32 = 0;
    let mut i = 0;
    while i < line.len() && (line[i] == b' ' || line[i] == b'\t') {
        if line[i] == b'\t' {
            column = column.saturating_add(tab - column % tab);
        } else {
            column = column.saturating_add(1);
        }
        i += 1;
    }
    column
}

/// Indentation `columns` wide written in `style` (Vim's `set_indent`): a
/// tab style fills whole tab stops with tabs and the rest with spaces, a
/// space style writes spaces only.
pub fn layout(columns: u32, tab: u32, style: Style) -> Lead {
    let tab = stop(tab);
    match style {
        Style::Spaces => Lead {
            tabs: 0,
            spaces: columns,
        },
        Style::Tabs => Lead {
            tabs: columns / tab,
            spaces: columns % tab,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lead(tabs: u32, spaces: u32) -> Lead {
        Lead { tabs, spaces }
    }

    fn spaces(depths: &[u32]) -> Vec<Lead> {
        depths.iter().map(|&d| lead(0, d)).collect()
    }

    #[test]
    fn counts_steps_only_upward_between_space_lines() {
        let t = tally(&[
            lead(0, 0),
            lead(0, 4),
            lead(0, 8),
            lead(0, 0),
            lead(1, 0),
            lead(0, 4),
        ]);
        assert_eq!(t.tab_led, 1);
        assert_eq!(t.space_led, 3);
        assert_eq!(t.wide, 1);
        assert_eq!(t.steps, [0, 2, 0, 0]);
        assert_eq!(t.off, [2, 0, 3, 0]);
    }

    #[test]
    fn widest_witnessed_width_wins() {
        assert_eq!(
            verdict(&tally(&spaces(&[0, 4, 8, 4, 0]))),
            Verdict::Spaces { width: 4 }
        );
        assert_eq!(
            verdict(&tally(&spaces(&[0, 2, 4, 2, 0]))),
            Verdict::Spaces { width: 2 }
        );
        // one stray block at 2 in a 4-space file stays 4
        let mut lines = spaces(&[0, 4, 4, 8, 8, 4, 4, 8, 4, 0]);
        lines.extend(spaces(&[0, 2, 0]));
        assert_eq!(verdict(&tally(&lines)), Verdict::Spaces { width: 4 });
    }

    #[test]
    fn no_evidence_and_tabs() {
        assert_eq!(verdict(&tally(&spaces(&[0, 1, 0]))), Verdict::Unknown);
        assert_eq!(verdict(&tally(&[lead(1, 0)])), Verdict::Tabs);
    }

    #[test]
    fn eight_columns_as_tabs_under_space_indentation() {
        // GNU style: 2, 4, 6 as spaces, 8 as a tab, 10 as a tab and 2 spaces
        let lines = [
            lead(0, 0),
            lead(0, 2),
            lead(0, 4),
            lead(0, 6),
            lead(1, 0),
            lead(1, 2),
            lead(0, 4),
            lead(0, 2),
        ];
        assert_eq!(verdict(&tally(&lines)), Verdict::SpacesAndTabs { width: 2 });
    }

    #[test]
    fn first_naming_source_wins_and_tabs_have_one_width() {
        let none = Say {
            style: None,
            width: None,
            tab: None,
        };
        let sources = [
            Say {
                tab: Some(8),
                ..none
            },
            Say {
                style: Some(Style::Spaces),
                width: Some(2),
                tab: Some(3),
            },
            none,
        ];
        let r = resolve(&sources, Style::Tabs, 4);
        assert_eq!(
            (r.style, r.width, r.tab, r.from),
            (Style::Spaces, 2, 8, [1, 1, 0])
        );
        let r = resolve(&[none], Style::Tabs, 40);
        assert_eq!(
            (r.style, r.width, r.tab, r.from),
            (Style::Tabs, 16, 16, [1, 1, 1])
        );
        let tabs = [Say {
            style: Some(Style::Tabs),
            width: Some(2),
            tab: None,
        }];
        let r = resolve(&tabs, Style::Spaces, 0);
        assert_eq!(
            (r.style, r.width, r.tab, r.from),
            (Style::Tabs, 1, 1, [0, 1, 1])
        );
    }

    #[test]
    fn whitespace_reaches_its_columns_and_layout_writes_them_back() {
        assert_eq!(reach(b"\t  x", 8), 10);
        assert_eq!(reach(b"  \tx", 8), 8);
        assert_eq!(reach(b"   \t\t", 4), 8);
        assert_eq!(reach(b"x\t", 4), 0);
        assert_eq!(reach(b"\t", 0), 1);
        assert_eq!(layout(10, 8, Style::Tabs), lead(1, 2));
        assert_eq!(layout(10, 8, Style::Spaces), lead(0, 10));
        for columns in 0..40 {
            for tab in 1..10 {
                for style in [Style::Spaces, Style::Tabs] {
                    let l = layout(columns, tab, style);
                    let mut text = vec![b'\t'; l.tabs as usize];
                    text.extend(std::iter::repeat_n(b' ', l.spaces as usize));
                    assert_eq!(reach(&text, tab), columns);
                }
            }
        }
    }

    fn counts(tab_led: u32, space_led: u32, wide: u32, steps: [u32; 4], off: [u32; 4]) -> Tally {
        Tally {
            tab_led,
            space_led,
            wide,
            steps,
            off,
        }
    }

    // `steps` naming only the width 2 (the last of WIDTHS), nothing off its grid.
    const TWO: [u32; 4] = [0, 0, 0, 1];
    const NONE: [u32; 4] = [0; 4];

    #[test]
    fn a_width_needs_a_step_and_four_fifths_of_the_lines_on_its_grid() {
        // lines indented with no step to witness a width say nothing
        assert_eq!(verdict(&counts(0, 4, 0, NONE, NONE)), Verdict::Unknown);
        // a step that most lines do not sit on says nothing either
        assert_eq!(verdict(&counts(0, 4, 0, [1; 4], [4; 4])), Verdict::Unknown);
        assert_eq!(
            verdict(&counts(0, 5, 0, [1; 4], [1, 1, 1, 1])),
            Verdict::Spaces { width: 8 }
        );
        assert_eq!(
            verdict(&counts(0, 5, 0, [1; 4], [2, 2, 2, 1])),
            Verdict::Spaces { width: 2 }
        );
        assert_eq!(
            verdict(&counts(0, 4, 0, TWO, NONE)),
            Verdict::Spaces { width: 2 }
        );
    }

    #[test]
    fn spaces_under_eight_columns_in_a_tab_file_read_as_tabs_at_eight() {
        // a few wide lines and tabs enough: tabs store the eighth column
        assert_eq!(
            verdict(&counts(2, 8, 0, TWO, NONE)),
            Verdict::SpacesAndTabs { width: 2 }
        );
        // no width, no pairing
        assert_eq!(verdict(&counts(2, 8, 0, NONE, NONE)), Verdict::Unknown);
        // a width of eight is the tab's own width
        assert_eq!(
            verdict(&counts(2, 8, 0, [1, 0, 0, 0], NONE)),
            Verdict::Spaces { width: 8 }
        );
        // a tenth of the lines wide is the limit
        assert_eq!(
            verdict(&counts(2, 10, 1, TWO, NONE)),
            Verdict::SpacesAndTabs { width: 2 }
        );
        assert_eq!(
            verdict(&counts(2, 9, 1, TWO, NONE)),
            Verdict::Spaces { width: 2 }
        );
        assert_eq!(
            verdict(&counts(2, 8, 8, TWO, NONE)),
            Verdict::Spaces { width: 2 }
        );
        // the space lines must be a quarter of the tab lines
        assert_eq!(
            verdict(&counts(20, 5, 0, TWO, NONE)),
            Verdict::SpacesAndTabs { width: 2 }
        );
        assert_eq!(verdict(&counts(21, 5, 0, TWO, NONE)), Verdict::Tabs);
    }

    #[test]
    fn tabs_or_spaces_win_a_mixed_file_only_by_two_to_one() {
        // no width: tabs at exactly twice the space lines, not one fewer
        assert_eq!(verdict(&counts(6, 3, 3, NONE, NONE)), Verdict::Tabs);
        assert_eq!(verdict(&counts(5, 3, 3, NONE, NONE)), Verdict::Unknown);
        assert_eq!(verdict(&counts(1, 3, 3, NONE, NONE)), Verdict::Unknown);
        // a width: spaces at exactly twice the tab lines, not one fewer
        assert_eq!(
            verdict(&counts(2, 4, 4, TWO, NONE)),
            Verdict::Spaces { width: 2 }
        );
        assert_eq!(verdict(&counts(3, 5, 5, TWO, NONE)), Verdict::Unknown);
        assert_eq!(
            verdict(&counts(1, 5, 5, TWO, NONE)),
            Verdict::Spaces { width: 2 }
        );
        // spaces with no width never win
        assert_eq!(verdict(&counts(2, 4, 4, NONE, NONE)), Verdict::Unknown);
    }

    /// Property sweep (#1175): uniform space files detect as their width,
    /// `resolve` always stays within 1..=16 and gives `Style::Tabs` one width,
    /// and any witnessed verdict width satisfies the grid/step contract.
    #[test]
    fn property_verdict_and_resolve_invariants() {
        for &w in &WIDTHS {
            let uniform = spaces(&[0, w, 2 * w, w, 0, w, 2 * w, 3 * w, 2 * w, w]);
            assert_eq!(verdict(&tally(&uniform)), Verdict::Spaces { width: w });
        }
        let mut seed: u64 = 0x1d37_1175;
        let mut next = || -> u32 {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (seed >> 32) as u32
        };
        for _ in 0..500 {
            let n = (next() % 24) as usize;
            let sample: Vec<Lead> = (0..n)
                .map(|_| Lead {
                    tabs: if next() % 4 == 0 { next() % 4 } else { 0 },
                    spaces: next() % 16,
                })
                .collect();
            let t = tally(&sample);
            match verdict(&t) {
                Verdict::Spaces { width: w } | Verdict::SpacesAndTabs { width: w } => {
                    let idx = WIDTHS.iter().position(|&cand| cand == w).unwrap();
                    assert!(t.steps[idx] >= 1);
                    assert!(5 * u64::from(t.off[idx]) <= u64::from(t.space_led));
                }
                Verdict::Tabs => assert!(t.tab_led >= 1),
                Verdict::Unknown => {}
            }
            let sources: Vec<Say> = (0..(next() % 5))
                .map(|_| Say {
                    style: match next() % 3 {
                        0 => None,
                        1 => Some(Style::Spaces),
                        _ => Some(Style::Tabs),
                    },
                    width: (next() % 2 == 0).then(|| next() % 32),
                    tab: (next() % 2 == 0).then(|| next() % 32),
                })
                .collect();
            let fallback_style = if next() % 2 == 0 {
                Style::Spaces
            } else {
                Style::Tabs
            };
            let resolved = resolve(&sources, fallback_style, next() % 32);
            assert!((1..=16).contains(&resolved.width));
            assert!((1..=16).contains(&resolved.tab));
            if resolved.style == Style::Tabs {
                assert_eq!(resolved.width, resolved.tab);
                assert_eq!(resolved.from[1], resolved.from[2]);
            }
        }
    }
}
