//! `:tab-size` / `:indent-style` (0051 R08): per-buffer indent
//! overrides and the compact selector. Overrides win over detection
//! and config, survive reloads and config refreshes, and never rewrite
//! existing buffer bytes — they change rendering and new indentation.

use strop_picker::{IndentChoice, Item, Kind, Payload, Picker};

use super::document::IndentSource;
use super::Editor;
use crate::config::IndentStyle;

impl Editor {
    /// One effective setting for source editing, projected rows and carets.
    pub(crate) fn indentation_at(
        &self,
        document: strop_core::id::DocumentId,
        byte: usize,
    ) -> super::document::Indent {
        let source = self.indent_target_at(document, byte).unwrap_or(document);
        self.doc(source).indent
    }

    /// Shift one line's indentation by `amount` columns, as Vim's
    /// `shift_line` does: measure the leading blanks with the tab width
    /// (`strop_core::indent::reach`), add or remove the columns, and write
    /// the indentation back in the document's style (`layout`). An empty
    /// line gets no indent.
    pub(crate) fn shift_line(&mut self, line: usize, right: bool, amount: usize) {
        use strop_core::indent::{layout, reach};
        let start = self.buf().line_start(line);
        let end = self.buf().line_end(line);
        if right && end == start {
            return;
        }
        let indent = self.cur_indent();
        let mut blanks = Vec::new();
        while start + blanks.len() < end {
            match self.buf().byte(start + blanks.len()) {
                byte @ (b' ' | b'\t') => blanks.push(byte),
                _ => break,
            }
        }
        let columns = |width: usize| u32::try_from(width).unwrap_or(u32::MAX);
        let tab = columns(indent.tab);
        let reached = reach(&blanks, tab);
        let target = if right {
            reached.saturating_add(columns(amount))
        } else {
            reached.saturating_sub(columns(amount))
        };
        let lead = layout(target, tab, indent.style.core_style());
        let mut replacement = "\t".repeat(lead.tabs as usize);
        replacement.push_str(&" ".repeat(lead.spaces as usize));
        if replacement.as_bytes() != blanks.as_slice() {
            self.apply_placed(
                vec![strop_core::Replacement::new(
                    strop_core::Range::charwise(start, start + blanks.len()),
                    replacement,
                )],
                crate::editor::transact::EditIntent::Plain,
            );
        }
    }

    pub(crate) fn tab_width_for_location(
        &self,
        location: &strop_core::workspace::ResourceLocation,
    ) -> usize {
        let Ok(target) = crate::files::FileTarget::from_location(location) else {
            return self.world.config.tab_size;
        };
        self.world
            .docs
            .iter()
            .find(|(_, document)| document.matches_target(&target))
            .map_or(self.world.config.tab_size, |(_, document)| {
                document.indent.tab
            })
    }

    pub(crate) fn tab_widths(&self) -> crate::view::TabWidths {
        let default = self.world.config.tab_size;
        let mut overrides = Vec::new();
        for (_, document) in self.world.docs.iter() {
            if document.indent.tab == default {
                continue;
            }
            match &document.source {
                super::document::DocumentSource::Remote(source) => {
                    overrides.push((
                        strop_core::workspace::ResourceLocation::remote(
                            source.file.endpoint().clone(),
                            source.file.path().to_path_buf(),
                        ),
                        document.indent.tab,
                    ));
                }
                super::document::DocumentSource::Directory(source) => {
                    overrides.push((source.location.clone(), document.indent.tab));
                }
                super::document::DocumentSource::File => {
                    if let Some(path) = document.buf().path.as_deref() {
                        overrides.push((
                            strop_core::workspace::ResourceLocation::local(path.to_path_buf()),
                            document.indent.tab,
                        ));
                    }
                    if let Some(id) = document.buf().file_identity() {
                        if document.buf().path.as_deref() != Some(id) {
                            overrides.push((
                                strop_core::workspace::ResourceLocation::local(id.to_path_buf()),
                                document.indent.tab,
                            ));
                        }
                    }
                }
                _ => {}
            }
        }
        crate::view::TabWidths::new(default, overrides)
    }

    fn indent_target_at(
        &self,
        document: strop_core::id::DocumentId,
        byte: usize,
    ) -> Option<strop_core::id::DocumentId> {
        if let Some((source, _)) = self.source_position(document, byte) {
            return Some(source);
        }
        let view = self.world.docs.get(document)?;
        let collection = self.collect.collections.get(&document)?;
        match collection.rows.get(view.buf().line_of(byte)) {
            Some(super::collections::CollectionRow::Heading(index)) => collection
                .excerpts
                .get(*index)
                .map(|excerpt| excerpt.source),
            _ => None,
        }
    }

    fn indent_command_target(&mut self) -> Option<strop_core::id::DocumentId> {
        let target = self.indent_target_at(self.current(), self.head());
        if target.is_none() {
            self.world.message = "place the caret in a source excerpt to change indentation".into();
        }
        target
    }

    /// `:tab-size` — bare opens the selector; `N` sets a per-buffer
    /// width override (1–16, anything else refused visibly); `auto`
    /// clears the override and re-resolves from detection/config.
    pub(crate) fn tab_size_command(&mut self, arg: &str) {
        let arg = arg.trim();
        if arg.is_empty() {
            self.open_tab_size_picker();
            return;
        }
        let Some(document) = self.indent_command_target() else {
            return;
        };
        if arg.eq_ignore_ascii_case("auto") {
            self.set_width_override(document, None);
            return;
        }
        match arg.parse::<usize>() {
            Ok(width)
                if (crate::config::TAB_SIZE_MIN..=crate::config::TAB_SIZE_MAX).contains(&width) =>
            {
                self.set_width_override(document, Some(width));
            }
            _ => {
                self.world.message = format!(
                    "tab-size takes a width {}–{} or auto, not {arg:?}",
                    crate::config::TAB_SIZE_MIN,
                    crate::config::TAB_SIZE_MAX,
                );
            }
        }
    }

    /// `:indent-style spaces|tabs|auto` — the style side of the same
    /// override layer; bare opens the selector, which lists the styles.
    pub(crate) fn indent_style_command(&mut self, arg: &str) {
        if arg.trim().is_empty() {
            self.open_tab_size_picker();
            return;
        }
        let Some(document) = self.indent_command_target() else {
            return;
        };
        match arg.trim() {
            "spaces" => self.set_style_override(document, Some(IndentStyle::Spaces)),
            "tabs" => self.set_style_override(document, Some(IndentStyle::Tabs)),
            "auto" => self.set_style_override(document, None),
            other => {
                self.world.message =
                    format!("indent-style takes spaces, tabs or auto, not {other:?}")
            }
        }
    }

    /// The compact `:tab-size` selector (0051 R08): common widths, the
    /// style choices, Auto for both, and a pinned custom row that
    /// validates the typed number on accept. The current effective
    /// setting and its provenance are marked on the matching rows.
    pub(crate) fn open_tab_size_picker(&mut self) {
        let Some(document) = self.indent_command_target() else {
            return;
        };
        let indent = self.doc(document).indent;
        let current = |on: bool, source: IndentSource| {
            if on {
                format!(" — current ({})", source.label())
            } else {
                String::new()
            }
        };
        let mut items: Vec<Item> = [2usize, 3, 4, 8]
            .into_iter()
            .map(|width| Item {
                badge: Some(width.to_string().into()),
                text: format!(
                    "spaces per indent{}",
                    current(
                        indent.style == IndentStyle::Spaces && indent.width == width,
                        indent.width_source,
                    )
                ),
                payload: Payload::IndentChoice(IndentChoice::Width(width)),
                facts: Default::default(),
            })
            .collect();
        items.push(Item {
            badge: None,
            text: format!(
                "auto width — detect/configure{}",
                current(
                    indent.width_source != IndentSource::Manual,
                    indent.width_source
                )
            ),
            payload: Payload::IndentChoice(IndentChoice::AutoWidth),
            facts: Default::default(),
        });
        items.push(Item {
            badge: None,
            text: format!(
                "style: spaces{}",
                current(indent.style == IndentStyle::Spaces, indent.style_source)
            ),
            payload: Payload::IndentChoice(IndentChoice::Spaces),
            facts: Default::default(),
        });
        items.push(Item {
            badge: None,
            text: format!(
                "style: tabs{}",
                current(indent.style == IndentStyle::Tabs, indent.style_source)
            ),
            payload: Payload::IndentChoice(IndentChoice::Tabs),
            facts: Default::default(),
        });
        items.push(Item {
            badge: None,
            text: format!(
                "style: auto — detect/configure{}",
                current(
                    indent.style_source != IndentSource::Manual,
                    indent.style_source
                )
            ),
            payload: Payload::IndentChoice(IndentChoice::AutoStyle),
            facts: Default::default(),
        });
        // Pinned tail: filtering never hides the custom row, and the
        // typed text becomes the width on accept (validated there).
        items.push(Item {
            badge: None,
            text: format!(
                "custom width… — type {}–{}, enter",
                crate::config::TAB_SIZE_MIN,
                crate::config::TAB_SIZE_MAX
            ),
            payload: Payload::IndentChoice(IndentChoice::CustomWidth),
            facts: Default::default(),
        });
        let mut picker = Picker::new(Kind::TabSize, items, false);
        picker.pinned_tail = 1;
        let mut glue = super::picker::PickerGlue::diagnostics(picker);
        glue.indent_target = Some(document);
        self.set_picker(glue);
    }

    /// A selector row's choice. `draft` is the typed filter text — the
    /// custom row's width candidate, validated here (visible refusal).
    pub(crate) fn accept_indent_choice(
        &mut self,
        document: strop_core::id::DocumentId,
        choice: IndentChoice,
        draft: &str,
    ) {
        match choice {
            IndentChoice::Width(width) => self.set_width_override(document, Some(width)),
            IndentChoice::AutoWidth => self.set_width_override(document, None),
            IndentChoice::Spaces => self.set_style_override(document, Some(IndentStyle::Spaces)),
            IndentChoice::Tabs => self.set_style_override(document, Some(IndentStyle::Tabs)),
            IndentChoice::AutoStyle => self.set_style_override(document, None),
            IndentChoice::CustomWidth => match draft.parse::<usize>() {
                Ok(width)
                    if (crate::config::TAB_SIZE_MIN..=crate::config::TAB_SIZE_MAX)
                        .contains(&width) =>
                {
                    self.set_width_override(document, Some(width));
                }
                _ if draft.is_empty() => {
                    self.world.message = format!(
                        "type a width {}–{} first, then enter",
                        crate::config::TAB_SIZE_MIN,
                        crate::config::TAB_SIZE_MAX,
                    );
                }
                _ => {
                    self.world.message = format!(
                        "tab-size takes a width {}–{}, not {draft:?}",
                        crate::config::TAB_SIZE_MIN,
                        crate::config::TAB_SIZE_MAX,
                    );
                }
            },
        }
    }

    fn set_width_override(&mut self, document: strop_core::id::DocumentId, width: Option<usize>) {
        let Some(doc) = self.world.docs.get_mut(document) else {
            self.world.message = "indentation source was closed".into();
            return;
        };
        doc.indent_override.width = width;
        if width.is_none() {
            doc.redetect_indent();
        }
        self.resolve_indent_for(document);
        self.world.message = self.indent_status(document);
    }

    fn set_style_override(
        &mut self,
        document: strop_core::id::DocumentId,
        style: Option<IndentStyle>,
    ) {
        let Some(doc) = self.world.docs.get_mut(document) else {
            self.world.message = "indentation source was closed".into();
            return;
        };
        doc.indent_override.style = style;
        if style.is_none() {
            doc.redetect_indent();
        }
        self.resolve_indent_for(document);
        self.world.message = self.indent_status(document);
    }

    /// The post-command feedback: effective setting with per-side
    /// provenance — `Spaces:8 (width manual, style detected)`.
    fn indent_status(&self, document: strop_core::id::DocumentId) -> String {
        let indent = self.doc(document).indent;
        format!(
            "{}: {} (width {}, style {})",
            self.doc(document).label(&self.world.cwd),
            indent.label(),
            indent.width_source.label(),
            indent.style_source.label(),
        )
    }
}
