---
rfc: "2026-11-29-indent-detection"
title: "Detect a file's indentation from its lines, fall back to the language, and keep tab width apart from indent width"
status: "accepted"
implementation: "complete"
authors: ["Fable"]
created: "2026-11-29"
updated: "2026-11-29"
issue: "https://github.com/stropdev/strop/issues/331"
milestone: "v0.80.0"
supersedes: []
superseded_by: []
blocked_on: []
---

# RFC: Detect a file's indentation from its lines, fall back to the language, and keep tab width apart from indent width

## Problem and observable outcome

Tracking issue: [#331](https://github.com/stropdev/strop/issues/331). It amends the indentation part (R08) of [the whole-editor polish RFC](2026-09-12-whole-editor-polish-and-query-language.md) and takes the `.editorconfig` slice of [the project indentation policy draft](2026-11-20-project-indentation-policy.md) as a later layer; nothing else in either record changes.

The owner's report: other editors pick the right indentation, strop needs `:tab-size` typed by hand. The shipped detector ([`document/indentation.rs`](../../crates/strop-engine/src/editor/document/indentation.rs) at `2e8793d`, compiled unmodified into a probe) was run over files on a development machine. Only files that have indentation are counted. The Helix and VS Code columns are their published rules re-implemented (`auto_detect_indent_style` in helix-core's `indent.rs`, `guessIndentation` in VS Code's `indentationGuesser.ts`), not the editors run. "Rule here" is a prototype of the rule this RFC proposes.

| Files | No verdict: strop today | Helix | VS Code | Rule here |
|---|---|---|---|---|
| Go standard library, 2,743 | 285 | 3 | 0 | 0 |
| Makefiles, 126 | 43 | 0 | 0 | 1 |
| Python standard library, 563 | 85 | 3 | 4 | 17 |
| Rust crates, 2,736 | 268 | 10 | 1 | 6 |
| YAML, 1,673 | 68 | 41 | 0 | 6 |
| C and C++ sources, 2,794 | 399 | 178 | 11 | 56 |
| Shell scripts, 159 | 65 | 2 | 1 | 4 |
| Vim runtime, 1,374 | 953 | 104 | 2 | 41 |

No verdict means the buffer gets the configured `Spaces:4`, whatever the file is. For Rust that is right by luck. For a Go file it is the wrong style, and in a Makefile `Tab` then types four spaces into a recipe.

### The causes, each with a file that shows it

| File | Today | Why | Wanted |
|---|---|---|---|
| YAML workflow, 2-space, with `branches: ['release/**']` | no verdict | `/*` inside the quoted glob opens a block comment that never closes: [`:196`](../../crates/strop-engine/src/editor/document/indentation.rs). 762 of 768 lines of containerd's `ci.yml` are skipped | Spaces 2 |
| Shell script with `for f in src/*.c` | no verdict | the same `/*` | by content |
| Rust or C, 2-space, containing `'"'` | no verdict | a `"` opens a string that runs to the next `"`; every line after is prose: `:210` | Spaces 2 |
| Vim script | no verdict (953 of 1,374) | `"` is Vim's comment character | by content |
| Python, 2-space, with `re.compile(r"\w+")` | no verdict | any `r"` or `R"` abandons the file: `:206`. 131 of 3,000 Rust files sampled, 50 of 585 Python files | Spaces 2 |
| C, body lines `*p = 1;` or `/* 0 */ x,` | no verdict | a line starting `*`, `#`, `;`, `--`, `/*` is called a comment: `:380` | by content |
| Go, three tab-indented lines | no verdict, `Spaces:4` | fewer than four evidence lines: `:149`. Nothing knows the file is Go | Tabs |
| Makefile, two recipes | no verdict, `Spaces:4` | the same | Tabs |
| New empty `.yml`, `.lean`, `.lua`, `.json` | `Spaces:4` | no content, no language default, no project file; strop does not read `.editorconfig` | 2 |
| Python, 4-space, one `if` block at 2 | Spaces 2 | a width that divides everything a wider one divides always covers at least as much, and more coverage wins: `:357`. `tempfile.py`, 769 indented lines | Spaces 4 |
| Markdown with numbered lists | Spaces 3 | low confidence is recorded and ignored: [`io/indent.rs:39`](../../crates/strop-engine/src/editor/io/indent.rs). Eleven `.md` files in this repository | 2 |
| GNU-style C (2-space indent, eight columns stored as a tab) | Spaces 2, tabs drawn 2 wide | one number is the indent width and the drawn width of a tab: [`normal/bind.rs:20`](../../crates/strop-engine/src/editor/normal/bind.rs), [`render/buffer/rows/mod.rs:137`](../../crates/strop/src/render/buffer/rows/mod.rs). 373 of the 437 libstdc++ headers that contain tabs, where `gd` from C++ lands | Spaces 2, tabs drawn 8 wide |
| Any file changed on disk and reloaded | the verdict from before the reload | detection runs in the document constructors only; reload replaces the text and re-detects the syntax, not the indent: [`document/snapshot.rs:109`](../../crates/strop-engine/src/editor/document/snapshot.rs). `:tab-size auto` re-reads the old verdict | detected again |

### Outcome

A file opens with the indentation its lines show. When they show nothing, the language decides, then the configuration. A tab is drawn at the tab width, which a detected indent width no longer changes. `:tab-size` and `:indent-style` still win over everything and are needed only to disagree with the file.

Non-goals: converting a file's existing whitespace (`:retab`), an indent unit that mixes tabs and spaces when typing, inferring style from neighbouring files, a per-language formatter profile (the access-label policy of the 2026-11-20 draft), and any change to structural indentation ([the structural indentation RFC](2026-10-25-structural-indentation.md)), which keeps consuming the resolved unit.

## Proof and test obligations

Stated before the design. New module `crates/strop-kernel/src/indent.rs`: plain safe Rust, explicit loops over slices, no closures, no iterator adaptors, counts with `saturating_add`, comparisons widened before multiplying, so every function is total in the Aeneas model.

### The functions

```rust
/// The leading whitespace of one sampled line: `tabs` tabs, then `spaces` spaces.
pub struct Lead { pub tabs: u32, pub spaces: u32 }

/// Candidate indent widths, widest first.
pub const WIDTHS: [u32; 4] = [8, 4, 3, 2];

/// What a sample shows. `steps[i]` and `off[i]` are per `WIDTHS[i]`.
pub struct Tally {
    pub tab_led: u32,    // lines that start with a tab
    pub space_led: u32,  // lines that start with two or more spaces
    pub wide: u32,       // of those, lines with eight or more spaces
    pub steps: [u32; 4], // lines exactly that many spaces deeper than the line before them
    pub off: [u32; 4],   // space-led lines whose depth is not a multiple of it
}

pub enum Verdict {
    Unknown,
    Tabs,
    Spaces { width: u32 },
    /// Space indentation of `width` in a file that stores eight columns as a tab.
    SpacesAndTabs { width: u32 },
}

pub fn tally(lines: &[Lead]) -> Tally;
pub fn verdict(tally: &Tally) -> Verdict;

pub enum Style { Spaces, Tabs }
/// What one source says; `None` leaves a property to the next source.
pub struct Say { pub style: Option<Style>, pub width: Option<u32>, pub tab: Option<u32> }
/// The resolved indent, and for each property the index of the source it came from.
pub struct Indent { pub style: Style, pub width: u32, pub tab: u32, pub from: [u32; 3] }
/// `sources` strongest first; `fallback` is the configured style and width.
pub fn resolve(sources: &[Say], fallback_style: Style, fallback_width: u32) -> Indent;
```

`tally` reads a step only between two lines that both start without a tab, and only when the second is deeper. `verdict`:

1. No tab-led and no space-led line: `Unknown`.
2. The width `w` is the first of `WIDTHS` with `steps ≥ 1` and `5 · off ≤ space_led`; there may be none.
3. No space-led line: `Tabs`. No tab-led line: `Spaces w`, or `Unknown` without a `w`.
4. Both kinds: `SpacesAndTabs w` when `w < 8`, `10 · wide ≤ space_led` and `4 · space_led ≥ tab_led` (space lines stop below eight columns and are a real share of the file); else `Tabs` when `tab_led ≥ 2 · space_led`; else `Spaces w` when `space_led ≥ 2 · tab_led`; else `Unknown`.

`resolve` takes each property from the first source that names it, the fallback otherwise; a `Tabs` style makes `width` equal `tab`; both widths are clamped to 1–16.

### Theorems (`proofs/Kernel/Indent.lean`, each in `claims` of `proofs/Audit.lean`)

| Claim | Statement |
|---|---|
| `tally_spec` | `tally` returns the counts of the model: `tab_led`, `space_led`, `wide`, `off` are counts over the list, `steps[i]` counts the adjacent pairs without a tab whose second is exactly `WIDTHS[i]` deeper |
| `verdict_no_evidence` | no tab-led and no space-led line gives `Unknown` |
| `verdict_tabs_only` | at least one tab-led line and no space-led line gives `Tabs` |
| `verdict_width_witnessed` | `Spaces w` or `SpacesAndTabs w` implies `w ∈ {2, 3, 4, 8}`, some sampled line is exactly `w` spaces deeper than the line before it, and at least four fifths of the space-led lines sit at a multiple of `w` |
| `verdict_widest` | and no wider candidate has both |
| `verdict_uniform` | over lines with no tab, every depth a multiple of `k ∈ WIDTHS`, at least one line deeper than the line before it, and every increase between adjacent lines exactly `k`: `verdict (tally lines) = Spaces k` (as built: the draft said "at least one indented line", which a sample with no shallower line before its indented ones contradicts) |
| `verdict_mixed_majority` | with both kinds present, `Tabs` implies `tab_led ≥ 2 · space_led` and `Spaces w` implies `space_led ≥ 2 · tab_led` |
| `resolve_first_say` | each property is the first source's that names it, else the fallback, and `from` is that source's index |
| `resolve_tabs_one_width` | a resolved `Tabs` style has `width = tab` |
| `resolve_bounds` | `1 ≤ width ≤ 16` and `1 ≤ tab ≤ 16` |
| `reach_spec` (as built) | `reach` is the column a line's leading blanks reach, a tab advancing to the next multiple of the tab width |
| `layout_reach` (as built) | the whitespace `layout` writes for a column reaches exactly that column, and a space style writes no tab |

### Mutants (`proofs/mutants.py`)

| Mutant | Change | Must break |
|---|---|---|
| `indent-tabs-need-two` | `Tabs` without space-led lines needs two tab-led lines | `verdict_tabs_only` |
| `indent-unwitnessed-width` | drop `steps ≥ 1` | `verdict_width_witnessed` |
| `indent-coverage-half` | `2 · off ≤ space_led` | `verdict_width_witnessed` |
| `indent-narrowest-first` | walk `WIDTHS` from the narrow end | `verdict_widest` |
| `indent-steps-count-dedents` (paired) | `tally` counts a step in either direction, model patched the same way | `verdict_uniform` |
| `indent-any-tab-majority` | `Tabs` when `tab_led ≥ space_led` | `verdict_mixed_majority` |
| `indent-last-say-wins` | `resolve` keeps the last source that names a property | `resolve_first_say` |
| `indent-tabs-keep-width` | a `Tabs` style keeps the named width | `resolve_tabs_one_width` |
| `indent-unclamped` | no clamp | `resolve_bounds` |
| `indent-one-space-leads` (as built) | a line with one space counts as space-led | `tally_spec` |
| `indent-no-evidence-tabs` (as built) | no indented line reads as `Tabs` | `verdict_no_evidence` |
| `indent-tab-fixed-advance` (as built) | a tab advances a whole tab width wherever it starts | `reach_spec` |
| `indent-layout-drops-remainder` (as built) | a tab layout drops the columns past its last tab stop | `layout_reach` |

A mutant may reach a second property (dropping the step witness also breaks `verdict_uniform`); its `fails` tuple names every theorem the calibration shows it reaches.

### Outside the proof

- **The sampler** (bytes to `Lead`s) stays in the engine and is not proved. Property test: any bytes, never a panic, never past 1,000 lines or 256 KiB. Property test: a generated block tree printed at `k` spaces or with tabs, with comment lines, strings containing `"`, `/*`, `r"` and blank lines scattered through it, detects as printed. Table test: the files of the table above as fixtures, one per cause, with the wanted verdict. That table is the recorded catch.
- **Neovim.** Detection has no Neovim counterpart to diff against. The width split has: the differential harness pins `shiftwidth=4 tabstop=4 expandtab` today ([`differential/main.rs:200`](../../crates/strop/tests/differential/main.rs)), which cannot see the conflation. A corpus run under `shiftwidth=2 tabstop=8` over text with tabs (`>>`, `<<`, `|`, `$`, `j`/`k` column keeping, Visual-block edges) must diff clean.
- **The cell grid.** A golden frame of a GNU-style fixture shows tabs 8 wide with the modeline `Spaces:2`.
- **The language table** is data in `strop-syntax`; a test walks every registered language and asserts a row or an explicit "configured" entry, so a new language cannot ship without the decision.

## Decision and alternatives

### Sampling

The engine reads at most 1,000 lines and 256 KiB, where it does today (the document constructors). It keeps one bit of state. A line whose first non-blank bytes are `/*` with no `*/` after them starts a block comment; lines up to and including the one holding `*/` are skipped. Blank lines are skipped. A line with a space before a tab in its leading whitespace is skipped. Every other line becomes a `Lead`. There is no string lexer and no table of comment characters: a comment line indented with the code is evidence like the code, and prose inside a long string moves the verdict only if it steps the way a fifth of the file's lines do not contradict.

`SampleState`, `comment_start`, the continuation heuristic, `Confidence` and `DetectionFailure` are deleted. `:explain` prints the tally instead: `detection: spaces 2 — 41 of 44 space-indented lines, 12 steps of 2; tabs 0`.

### Where the answer comes from

Per property, strongest first. This list is the `sources` slice of `resolve`.

| Source | Style | Indent width | Tab width |
|---|---|---|---|
| `:tab-size N`, `:indent-style` on the buffer | yes | yes | yes, the same `N` |
| `.editorconfig` (later slice) | `indent_style` | `indent_size` | `tab_width`, else `indent_size` |
| The file's lines, unless `indent_detect = false` or the language's row says not to | `Tabs`, `Spaces` | the detected width | 8 for `SpacesAndTabs`, otherwise nothing |
| `[language.<name>]` in `config.toml` | yes | yes | yes |
| The built-in language row | yes | yes | no |
| `tab_size`, `indent_style` in `config.toml`, else spaces 4 | yes | yes | yes |

A language outranks the flat keys, as in VS Code and Helix, because the flat keys are the answer for a file nobody knows anything about. The owner's recourse against a row is `[language.<name>]`.

### The language rows

Data beside the registry in `strop-syntax`, matched by filename first (so a Makefile needs no grammar), then by language.

| Rows | Default |
|---|---|
| Go; `Makefile`, `makefile`, `GNUmakefile`, `*.mk` | tabs. For Makefiles the content is not consulted: a recipe needs a tab whatever the other lines do |
| YAML, JSON, TOML, Lua, Lean, JavaScript, TypeScript, TSX, HTML, CSS, Ruby, Bash, CMake, C, C++ | spaces 2 |
| Markdown | spaces 2, content not consulted: a list continuation is as wide as its marker (3 under `1.`), which is not an indent unit |
| Rust, Python, Java, C#, PHP, Fish, SQL | spaces 4 |
| Sovel, Weft, Splicery, anything unregistered | the configuration |

The values follow Helix's `languages.toml`, whose queries strop already vendors, with Java and C# at 4. They are checked against the vendored revision when the table lands. Neovim's runtime makes the same kind of choice per filetype (`make.vim`: `noexpandtab`; `yaml.vim`: `shiftwidth=2`; `rust.vim`, `python.vim`: 4).

### Two widths

`Indent` gains `tab`: the columns a tab advances to, Vim's `tabstop`. `width` stays the indent width, Vim's `shiftwidth`. Cell columns, the cursor's column, the renderer, the picker preview and the analysis margin read `tab`. `Tab` in Insert, `>>`, `<<`, autoindent, structural indentation and the LSP formatting request read `style` and `width`. `>` and `<` measure existing whitespace with `tab` and shift by `width`. A `Tabs` style has one width (`resolve_tabs_one_width`), so nothing changes for tab-indented files.

In a `SpacesAndTabs` file new indentation is typed as spaces. It draws identically, existing bytes are untouched, and an indent unit that packs eight columns into a tab while typing is a non-goal.

The modeline keeps `Spaces:2` and `Tabs:4`. `:explain` adds the tab width and its source when it differs from the indent width.

### When detection runs

At open, as today. Again when a reload replaces the text, and when `:tab-size auto` or `:indent-style auto` clears an override. Not while editing: an indent that changes under an Insert session is worse than a stale one (R08). When the language of a buffer changes (first save of a scratch buffer, `:saveas`), the language row is resolved again.

### Alternatives

- **Do nothing.** The table above.
- **Keep the scoring, fix the lexer per language.** The lexer exists to keep prose out of a depth count. Every language needs its own string, raw-string and comment rules, the registry has 29 languages and files have more, and each gap blinds a whole file. Counting steps rather than depths removes the need: a run of prose is one step however long it is.
- **Take evidence from the syntax tree.** Accurate where a grammar exists, but the tree arrives after the buffer is shown, so the indent would change after open, and unregistered files (Makefiles, Vim script) get nothing.
- **Helix's rule as is** (most frequent increase, tabs doubled, runner-up under two thirds). It includes a width of 1 (`Spaces1` on TypeScript's `lib.*.d.ts` in the prototype), and takes 4 for Google-style C, where continuation lines step by 4 more often than blocks step by 2 (`rsa_test.cc`: 39 steps of 4, 20 of 2, 375 lines at depth 2).
- **VS Code's rule as is.** It never declines, so a language default never gets a say; it patches the Google-style case with "2 wins if it has half of 4's count"; and by default it draws tabs at the detected indent width, the conflation this RFC removes.
- **vim-sleuth's neighbouring files.** Reading sibling files at open is new IO for a case the language row and `.editorconfig` cover.

## Compatibility and delivery

- `tab_size`, `indent_style`, `indent_detect`, `:tab-size` and `:indent-style` keep their spelling and meaning. `tab_size` is now read as "the width of a tab, and the indent width when nothing else decides". `[language.<name>]` is new and optional.
- Files that opened as `Spaces:4` by fallback may open as what they are. Go and Makefiles become `Tabs`; a new YAML, JSON, Lua or Lean file becomes 2.
- A space-indented file that contains tabs draws them at `tab_size`, not at its indent width.
- Session files and traces record manual overrides only; nothing persisted changes.
- No new dependency. `.editorconfig`, when it lands, is read by a job at open in the document's own workspace (local or SSH), stops at the project root, and is parsed in-tree or with a dependency-free crate, to be decided in its issue.

Order, one lane, no file shared with the v0.80.0 git-view fixes:

1. [#332](https://github.com/stropdev/strop/issues/332): the kernel module, its proofs and mutants.
2. [#333](https://github.com/stropdev/strop/issues/333): the sampler on the kernel, the fixtures, detection on reload and on `auto`.
3. [#334](https://github.com/stropdev/strop/issues/334): the language rows and `[language.<name>]`, with `resolve` replacing the match in `io/indent.rs`.
4. [#335](https://github.com/stropdev/strop/issues/335): the tab width as its own property, `SpacesAndTabs`, the differential corpus.

Later, unscheduled: `.editorconfig` ([#336](https://github.com/stropdev/strop/issues/336)); `:set tabstop=`, `shiftwidth=`, `expandtab` as session spellings ([#337](https://github.com/stropdev/strop/issues/337), [the configuration RFC](2026-09-01-configuration.md) §3).

Finish line: every row of the cause table resolves to its wanted column in a test; the ten claims are proved and the nine mutants calibrated; the differential corpus at `shiftwidth=2 tabstop=8` diffs clean; `cargo fmt`, clippy and the compose `test` and `proofs` gates pass.

## Decision log and as-built notes

- 2026-11-29: drafted from the owner's report. Awaiting the maintainer's decision; a merged draft is not acceptance.
- 2026-11-29: accepted by the owner ("once fable investigates … groom them … then execute on them"), with the recommended answer to each open question:
  - The language table carries the rows listed above, Markdown at 2 without detection and C and C++ at 2, checked against the vendored Helix revision when #334 lands.
  - `:tab-size N` keeps setting both the indent width and the tab width, so the habit is unchanged.
  - In a space-indented file a tab is drawn at `tab_size` (4 by default), not Vim's 8, except in a `SpacesAndTabs` file, which stores eight columns as a tab.
- Thresholds (four fifths, the 2-to-1 majority, the `SpacesAndTabs` conditions) were chosen on the prototype over the corpora above: four fifths gave 2 of 563 Python files a width other than 4 and 17 no verdict; nine tenths gave 10 and 56. They are fixed by the theorem statements, and a change to one is a change to a claim.
- 2026-11-29, as built (#332–#335, branch `feat/indent-detection`). The kernel module, the sampler, the language rows, `[language.<name>]` and the two widths landed as specified, with these differences:
  - **`verdict_uniform` was false as stated, and its hypothesis is now "at least one line deeper than the line before it".** `tally` reads a step only between two sampled lines, so a sample whose only indented lines have no shallower line before them (one line at depth 4, or every line at depth 8) shows no step and is `Unknown`. "At least one indented line" does not exclude that; the hypothesis that every increase is exactly `k` holds vacuously there. The rule was kept and the claim fixed: a file printed at width `k` with one block opened detects as `Spaces k`, which is what the claim was for. A test fixture written as four lines at eight spaces with nothing before them now opens with the configured width.
  - **`verdict_widest` carries `lines.len() ≤ u32::MAX`.** `tally` saturates its counts at `u32::MAX`; once the space-led count saturates, "four fifths on the grid" in the saturated counts no longer says it about the lines. The sampler reads at most 1,000 lines. `tally_spec` states the counts as the model's counts held at `u32::MAX`, so it needs no hypothesis and is the totality theorem for `tally`; `verdict_width_witnessed` needs none either.
  - **`Indent.from` is `[usize; 3]`, not `[u32; 3]`:** a source index is a slice index, and `sources.len()` names the fallback. Nothing else reads it as a number.
  - **Eleven mutants, not nine.** The nine named calibrate their claims; no mutant in the table could break `tally_spec` or `verdict_no_evidence`, and the gate refuses a claim no mutant breaks. `indent-one-space-leads` (a line with one space counts as space-led) breaks `tally_spec`; `indent-no-evidence-tabs` (no indented line reads as tabs) breaks `verdict_no_evidence`. As the RFC allows, mutants reach more than one theorem: `indent-unwitnessed-width` and `indent-narrowest-first` break both width lemmas, `indent-tabs-need-two` also breaks the lemma that relates the verdict's width to `width`, `indent-unclamped` breaks the clamp bridge and the bounds lemma, and the paired `indent-steps-count-dedents` breaks the step-witness lemma and `uniform_rise` (it patches the bridge proof of `rise` as well as the model, since the mutated code has two checked subtractions).
  - **The shift's column arithmetic moved into the kernel too (two more claims, two more mutants).** `reach` (the column a line's leading blanks reach, a tab advancing to the next tab stop: Vim's indent of a line) and `layout` (the whitespace for a column in a style: Vim's `set_indent`) are proved by `reach_spec` and `layout_reach` (the whitespace `layout` writes reaches exactly that column, and a space style writes no tab), calibrated by `indent-tab-fixed-advance` and `indent-layout-drops-remainder`. `>>`, `<<`, `:>` and `:<` measure with the first and write with the second, as Vim's `shift_line` does: a shift now rewrites the whole indentation in the buffer's style instead of inserting or stripping one unit at the margin, so `>>` on `"    x"` under `:indent-style tabs` gives `"\t\tx"` as in Vim, and `>>` on a tab-led line in a space-indented file writes spaces.
  - **The audit treats a translated public constant as a value.** `WIDTHS` is translated as a public definition that is not a program (its type has no `Result`), so it cannot fail and has no totality theorem; `auditTotality` logs it as `CONSTANT` instead of demanding one. It still has to appear in a claim's statement (`tally_spec` names `WIDTHS[j]`).
  - **No vendored Helix `languages.toml`.** The repository vendors Helix's queries, not its language table, so the rows are this RFC's table. `MarkdownInline`, `MarkdownRustdoc` (injection-only grammars), Sovel, Weft and Splicery are "configured". The rows live in `strop-syntax/src/indent_defaults.rs`; the language match is exhaustive and a test walks the registry. The Makefile row is named `make` for `[language.make]`.
  - **Detected `SpacesAndTabs` says tab width 8** as a source; every other verdict leaves the tab width to `[language.<name>]` and then `tab_size`. The modeline still shows `Spaces:2`; `:explain` adds `tab width: 8 (detected)`.
  - **The block-comment opener counts.** A line whose first non-blank bytes are `/*` with no `*/` after them is itself evidence (it is indented with the code, as in the prototype); the lines after it through the one holding `*/` are skipped.
  - Every row of the cause table resolves to its wanted column in `every_cause_resolves_to_its_wanted_indent`; the shell script of the table (`for f in src/*.c \` with a continuation line) shows no consistent step of its own and takes the Bash row's 2. The Neovim corpus `widths/` (21 cases: `>>`, `<<`, counts and dot-repeat, Visual `>`/`<`, `:>`/`:<`, `|` inside and after a tab, `$`, `j`/`k` column keeping, Visual-block yank and delete across tab edges) runs the GNU fixture under `shiftwidth=2 tabstop=8 expandtab`; strop reads the same widths from the text.
