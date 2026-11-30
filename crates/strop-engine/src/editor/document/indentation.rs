//! Bounded indentation evidence and per-property provenance.

use strop_kernel::indent::{self, Lead, Tally, Verdict, WIDTHS};

/// Where one indent fact (style or width) came from (0051 R08).
/// Provenance is recorded separately for style and width — a manual
/// width over a detected style is a real combination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndentSource {
    /// `:tab-size N` / `:indent-style …` — wins over everything.
    Manual,
    /// The file's lines (config `indent_detect`).
    Detected,
    /// `[language.<name>]` in config.toml.
    LanguageConfig,
    /// The built-in row of the document's language (strop-syntax).
    Language,
    /// config.toml's `tab_size`/`indent_style` (or the embedded default).
    Configured,
}

impl IndentSource {
    pub fn label(self) -> &'static str {
        match self {
            IndentSource::Manual => "manual",
            IndentSource::Detected => "detected",
            IndentSource::LanguageConfig => "language config",
            IndentSource::Language => "language",
            IndentSource::Configured => "configured",
        }
    }
}

/// One document's indent: manual override → detection → language
/// config → language row → config (indent detection RFC). Resolved at
/// open/reload and after every `:tab-size`/`:indent-style`; overrides on
/// the document survive the re-resolution.
///
/// `width` is the indent width (Vim's `shiftwidth`): Tab in Insert, `>>`,
/// `<<`, autoindent, structural indentation and formatting read it with
/// `style`. `tab` is the columns a tab advances to (Vim's `tabstop`):
/// cell columns, the cursor's column and the renderer read it. A tab
/// style has one width (the kernel's `resolve_tabs_one_width`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Indent {
    pub style: crate::config::IndentStyle,
    pub width: usize,
    pub tab: usize,
    pub style_source: IndentSource,
    pub width_source: IndentSource,
    pub tab_source: IndentSource,
}

impl Default for Indent {
    /// The pre-config fallback (spaces, 4); the Editor re-resolves from
    /// config/content at open and reload.
    fn default() -> Self {
        Self {
            style: crate::config::IndentStyle::Spaces,
            width: 4,
            tab: 4,
            style_source: IndentSource::Configured,
            width_source: IndentSource::Configured,
            tab_source: IndentSource::Configured,
        }
    }
}

impl Indent {
    /// The whitespace for this many levels of the document's indentation.
    pub fn units(&self, levels: usize) -> String {
        match self.style {
            crate::config::IndentStyle::Spaces => " ".repeat(self.width * levels),
            crate::config::IndentStyle::Tabs => "\t".repeat(levels),
        }
    }

    /// The modeline segment: `Spaces:4` / `Tabs:4` (0051 R08).
    pub fn label(&self) -> String {
        let style = match self.style {
            crate::config::IndentStyle::Spaces => "Spaces",
            crate::config::IndentStyle::Tabs => "Tabs",
        };
        format!("{style}:{}", self.width)
    }
}

/// `:tab-size N` / `:indent-style …` (0051 R08): explicit per-buffer
/// choices. Each side wins over detection and config independently and
/// survives reloads and config refreshes; `None` defers to the
/// detection/config policy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndentOverride {
    pub width: Option<usize>,
    pub style: Option<crate::config::IndentStyle>,
}

/// What the last detection pass found (indent detection RFC): the counts
/// of the sample and the verdict `strop_kernel::indent::verdict` read from
/// them. `:explain` prints the counts, so a verdict is never a bare claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Detection {
    pub tally: Tally,
    pub verdict: Verdict,
}

impl Detection {
    /// The `:explain` line: the verdict, then the evidence it rests on.
    pub fn describe(&self) -> String {
        let t = &self.tally;
        let evidence = |width: u32| {
            let index = WIDTHS
                .iter()
                .position(|candidate| *candidate == width)
                .unwrap_or(0);
            let steps = t.steps[index];
            format!(
                "{} of {} space-indented lines, {steps} step{} of {width}",
                t.space_led.saturating_sub(t.off[index]),
                t.space_led,
                if steps == 1 { "" } else { "s" },
            )
        };
        match self.verdict {
            Verdict::Unknown => format!(
                "unknown — {} space-indented lines, no width witnessed; tabs {}",
                t.space_led, t.tab_led
            ),
            Verdict::Tabs => format!(
                "tabs — {} tab-indented lines; {} space-indented",
                t.tab_led, t.space_led
            ),
            Verdict::Spaces { width } => {
                format!("spaces {width} — {}; tabs {}", evidence(width), t.tab_led)
            }
            Verdict::SpacesAndTabs { width } => format!(
                "spaces {width}, eight columns stored as a tab — {}; tabs {}",
                evidence(width),
                t.tab_led
            ),
        }
    }
}

/// Sampling bounds (indent detection RFC): lines and bytes, so a minified
/// file's first thousand lines never read the whole rope.
pub(crate) const SAMPLE_LINES: usize = 1000;
pub(crate) const SAMPLE_BYTES: usize = 256 * 1024;

/// The leading whitespace of the first lines of `text`, one `Lead` per
/// evidence line. Blank lines, lines with a space before a tab in their
/// indentation, and the body of a block comment that opens a line (`/*`
/// with no `*/` after it, through the line holding `*/`) are skipped.
/// There is no lexer: a comment indented with the code is evidence like
/// the code, and prose can move the verdict only through steps.
pub fn sample(text: &ropey::Rope) -> Vec<Lead> {
    let mut leads = Vec::new();
    let mut sampled = 0usize;
    let mut in_comment = false;
    for line in text.lines().take(SAMPLE_LINES) {
        sampled += line.len_bytes();
        if sampled > SAMPLE_BYTES {
            break;
        }
        let len = line.len_bytes();
        let mut at = 0;
        let mut tabs = 0u32;
        let mut spaces = 0u32;
        let mut irregular = false;
        while at < len {
            match line.byte(at) {
                b'\t' if spaces == 0 => tabs = tabs.saturating_add(1),
                b'\t' => irregular = true,
                b' ' => spaces = spaces.saturating_add(1),
                _ => break,
            }
            at += 1;
        }
        if in_comment {
            in_comment = !holds(line, at, b"*/");
            continue;
        }
        if at == len || matches!(line.byte(at), b'\n' | b'\r') {
            continue;
        }
        if holds_at(line, at, b"/*") && !holds(line, at + 2, b"*/") {
            in_comment = true;
        }
        if !irregular {
            leads.push(Lead { tabs, spaces });
        }
    }
    leads
}

/// Whether `line` holds `pattern` at byte `at`.
fn holds_at(line: ropey::RopeSlice<'_>, at: usize, pattern: &[u8]) -> bool {
    at + pattern.len() <= line.len_bytes()
        && pattern
            .iter()
            .enumerate()
            .all(|(offset, byte)| line.byte(at + offset) == *byte)
}

/// Whether `line` holds `pattern` anywhere from byte `from` on.
fn holds(line: ropey::RopeSlice<'_>, from: usize, pattern: &[u8]) -> bool {
    (from..line.len_bytes()).any(|at| holds_at(line, at, pattern))
}

/// Detect a buffer's indent from its leading whitespace: the engine's
/// sample, the kernel's counts and verdict.
pub fn detect_indent(text: &ropey::Rope) -> Detection {
    let tally = indent::tally(&sample(text));
    Detection {
        tally,
        verdict: indent::verdict(&tally),
    }
}

#[cfg(test)]
mod tests;
