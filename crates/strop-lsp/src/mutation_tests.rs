use crate::protocol::{
    Diag, HoverSource, LocKind, RequestId, RequestKind, ResolvedDiag, ServerColumn, ServerId,
    Severity, WireVersion,
};
use crate::{
    checked_byte_offset, diag_from_lsp, registry, PositionEncoding, ServerCaps, ServerPosition,
    Workspace,
};
use async_lsp::lsp_types as lsp;
use std::path::{Path, PathBuf};
use strop_core::id::{ByteColumn, ByteOffset, LineIndex};

fn caps(capabilities: lsp::ServerCapabilities) -> ServerCaps {
    let caps = ServerCaps::default();
    caps.set(capabilities);
    caps
}

#[test]
fn completion_needs_a_completion_provider() {
    assert!(!ServerCaps::default().completion());
    assert!(!caps(lsp::ServerCapabilities::default()).completion());
    let with = caps(lsp::ServerCapabilities {
        completion_provider: Some(lsp::CompletionOptions::default()),
        ..Default::default()
    });
    assert!(with.completion());
    assert!(with.supports(RequestKind::Completion));
}

#[test]
fn completion_resolve_follows_the_provider_flag() {
    let resolve = |flag| {
        caps(lsp::ServerCapabilities {
            completion_provider: Some(lsp::CompletionOptions {
                resolve_provider: flag,
                ..Default::default()
            }),
            ..Default::default()
        })
        .completion_resolve()
    };
    assert!(resolve(Some(true)));
    assert!(!resolve(Some(false)));
    assert!(!resolve(None));
    assert!(!caps(lsp::ServerCapabilities::default()).completion_resolve());
}

#[test]
fn completion_triggers_are_single_characters() {
    let triggers = caps(lsp::ServerCapabilities {
        completion_provider: Some(lsp::CompletionOptions {
            trigger_characters: Some(vec![".".into(), "::".into()]),
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(triggers.completion_trigger('.'));
    assert!(!triggers.completion_trigger(':'));
    assert!(!triggers.completion_trigger('x'));
    assert!(!ServerCaps::default().completion_trigger('.'));
}

#[test]
fn file_renames_are_advertised_by_the_will_rename_option() {
    assert!(!ServerCaps::default().will_rename_files());
    assert!(!caps(lsp::ServerCapabilities::default()).will_rename_files());
    let renames = caps(lsp::ServerCapabilities {
        workspace: Some(lsp::WorkspaceServerCapabilities {
            workspace_folders: None,
            file_operations: Some(lsp::WorkspaceFileOperationsServerCapabilities {
                will_rename: Some(lsp::FileOperationRegistrationOptions { filters: vec![] }),
                ..Default::default()
            }),
        }),
        ..Default::default()
    });
    assert!(renames.will_rename_files());
    assert!(renames.supports(RequestKind::WillRenameFiles));
}

#[test]
fn the_encoding_is_utf16_unless_the_server_picks_utf8() {
    assert_eq!(ServerCaps::default().encoding(), PositionEncoding::Utf16);
    let encoding = |kind: Option<lsp::PositionEncodingKind>| {
        caps(lsp::ServerCapabilities {
            position_encoding: kind,
            ..Default::default()
        })
        .encoding()
    };
    assert_eq!(encoding(None), PositionEncoding::Utf16);
    assert_eq!(
        encoding(Some(lsp::PositionEncodingKind::UTF8)),
        PositionEncoding::Utf8
    );
    assert_eq!(
        encoding(Some(lsp::PositionEncodingKind::UTF16)),
        PositionEncoding::Utf16
    );
    assert_eq!(
        encoding(Some(lsp::PositionEncodingKind::UTF32)),
        PositionEncoding::Utf16
    );
}

fn hover(contents: lsp::HoverContents) -> HoverSource {
    lsp::Hover {
        contents,
        range: None,
    }
    .into()
}

fn code(language: &str, value: &str) -> lsp::MarkedString {
    lsp::MarkedString::LanguageString(lsp::LanguageString {
        language: language.into(),
        value: value.into(),
    })
}

#[test]
fn hover_format_comes_from_the_server_not_the_text() {
    let raw = "  # doc\r\n<b>café</b> `code`\n";
    let markup = |kind| {
        hover(lsp::HoverContents::Markup(lsp::MarkupContent {
            kind,
            value: raw.into(),
        }))
    };
    let plain = markup(lsp::MarkupKind::PlainText);
    assert_eq!(plain.page, raw);
    assert_eq!(plain.markdown, None);
    assert_eq!(HoverSource::from(raw), plain);
    assert_eq!(HoverSource::from(raw.to_owned()), plain);

    let markdown = markup(lsp::MarkupKind::Markdown);
    assert_eq!(markdown.page, raw);
    assert_eq!(markdown.markdown.as_deref(), Some(raw));
    assert_eq!(
        hover(lsp::HoverContents::Scalar(lsp::MarkedString::String(
            raw.into()
        ))),
        markdown
    );
}

#[test]
fn legacy_hover_fences_only_the_card_and_keeps_array_order() {
    let source = hover(lsp::HoverContents::Array(vec![
        lsp::MarkedString::String("# Example".into()),
        code("rust", "fn café() {}\n````\nend\n"),
        lsp::MarkedString::String("then".into()),
        code("c++", "int main();"),
    ]));
    assert_eq!(
        source.page,
        "# Example\nfn café() {}\n````\nend\n\nthen\nint main();"
    );
    assert_eq!(
        source.markdown.as_deref(),
        Some(
            "# Example\n`````rust\nfn café() {}\n````\nend\n`````\nthen\n```c++\nint main();\n```"
        )
    );
}

#[test]
fn legacy_hover_language_cannot_inject_markdown() {
    for label in [
        "rust\n```\n# injected",
        "rust`",
        "rust html",
        "rust\rpython",
    ] {
        let source = hover(lsp::HoverContents::Scalar(code(label, "value")));
        assert_eq!(source.page, "value");
        assert_eq!(source.markdown.as_deref(), Some("```\nvalue\n```"));
    }
}

#[test]
fn empty_hover_values_do_not_create_a_card_from_fences_or_separators() {
    for contents in [
        lsp::HoverContents::Array(vec![]),
        lsp::HoverContents::Scalar(code("rust", "")),
        lsp::HoverContents::Array(vec![
            code("rust", ""),
            lsp::MarkedString::String(" ".into()),
        ]),
        lsp::HoverContents::Markup(lsp::MarkupContent {
            kind: lsp::MarkupKind::Markdown,
            value: String::new(),
        }),
    ] {
        assert_eq!(hover(contents), HoverSource::default());
    }
}

#[test]
fn diagnostics_convert_with_their_severity() {
    let diagnostic = |severity| lsp::Diagnostic {
        range: lsp::Range::new(lsp::Position::new(1, 2), lsp::Position::new(3, 4)),
        severity,
        message: "msg".into(),
        ..Default::default()
    };
    let converted = diag_from_lsp(&diagnostic(Some(lsp::DiagnosticSeverity::ERROR)));
    assert_eq!(converted.line, LineIndex::new(1));
    assert_eq!(converted.col, ServerColumn::new(2));
    assert_eq!(converted.end_line, LineIndex::new(3));
    assert_eq!(converted.end_col, ServerColumn::new(4));
    assert_eq!(converted.message, "msg");
    for (given, wanted) in [
        (Some(lsp::DiagnosticSeverity::ERROR), Severity::Error),
        (Some(lsp::DiagnosticSeverity::WARNING), Severity::Warning),
        (
            Some(lsp::DiagnosticSeverity::INFORMATION),
            Severity::Information,
        ),
        (Some(lsp::DiagnosticSeverity::HINT), Severity::Hint),
        (None, Severity::Information),
    ] {
        assert_eq!(diag_from_lsp(&diagnostic(given)).severity, wanted);
    }
}

#[test]
fn identities_keep_their_value() {
    assert_eq!(ServerId::new(7).get(), 7);
    assert_eq!(RequestId::new(9).get(), 9);
    assert_eq!(WireVersion::new(5).get(), 5);
    assert_eq!(WireVersion::new(5).next(), Some(WireVersion::new(6)));
    assert_eq!(WireVersion::new(i32::MAX).next(), None);
}

#[test]
fn request_kinds_have_user_facing_labels() {
    assert_eq!(LocKind::References.label(), "references");
    assert_eq!(LocKind::Implementation.label(), "implementation");
    assert_eq!(LocKind::TypeDefinition.label(), "type definition");
    assert_eq!(LocKind::Declaration.label(), "declaration");
    assert_eq!(RequestKind::Goto.label(), "goto definition");
    assert_eq!(RequestKind::Hover.label(), "hover");
    assert_eq!(
        RequestKind::Locations(LocKind::References).label(),
        "references"
    );
    assert_eq!(
        RequestKind::WillRenameFiles.label(),
        "file rename preparation"
    );
    assert_eq!(
        RequestKind::CompletionResolve.label(),
        "completion item resolve"
    );
}

#[test]
fn resolved_diagnostics_report_their_severity_letter() {
    for (severity, letter) in [
        (Severity::Error, 'E'),
        (Severity::Warning, 'W'),
        (Severity::Information, 'I'),
        (Severity::Hint, 'H'),
    ] {
        let diag = ResolvedDiag {
            line: LineIndex::new(0),
            col: ByteColumn::new(0),
            end_line: LineIndex::new(0),
            end_col: ByteColumn::new(0),
            severity,
            message: String::new(),
        };
        assert_eq!(diag.severity_char(), letter);
    }
}

#[test]
fn diagnostics_resolve_each_end_against_its_own_line() {
    let buffer = strop_core::Buffer::from_text("héllo\nwörld\n");
    let diag = Diag {
        line: LineIndex::new(0),
        col: ServerColumn::new(2),
        end_line: LineIndex::new(1),
        end_col: ServerColumn::new(3),
        severity: Severity::Hint,
        message: "m".into(),
    };
    let resolved = diag.resolve(PositionEncoding::Utf16, &buffer);
    assert_eq!(resolved.col, ByteColumn::new(3));
    assert_eq!(resolved.end_col, ByteColumn::new(4));
    assert_eq!(resolved.end_line, LineIndex::new(1));
    let beyond = Diag {
        line: LineIndex::new(40),
        col: ServerColumn::new(0),
        end_line: LineIndex::new(50),
        end_col: ServerColumn::new(0),
        severity: Severity::Hint,
        message: "m".into(),
    };
    let clamped = beyond.resolve(PositionEncoding::Utf8, &buffer);
    assert_eq!(clamped.line, LineIndex::new(2));
    assert_eq!(clamped.end_line, LineIndex::new(2));
}

fn at(line: usize, column: usize) -> ServerPosition {
    ServerPosition {
        line: LineIndex::new(line),
        column: ServerColumn::new(column),
    }
}

#[test]
fn navigation_clamps_to_the_target_line() {
    let buffer = strop_core::Buffer::from_text("ab\ncd\u{e9}\n");
    let offset = |line, column, encoding| at(line, column).navigation_offset(&buffer, encoding);
    assert_eq!(offset(0, 1, PositionEncoding::Utf8), ByteOffset::new(1));
    assert_eq!(offset(1, 2, PositionEncoding::Utf8), ByteOffset::new(5));
    assert_eq!(offset(1, 3, PositionEncoding::Utf16), ByteOffset::new(7));
    assert_eq!(offset(1, 2, PositionEncoding::Utf16), ByteOffset::new(5));
    assert_eq!(offset(0, 99, PositionEncoding::Utf8), ByteOffset::new(2));
    assert_eq!(offset(99, 0, PositionEncoding::Utf8), ByteOffset::new(8));
}

#[test]
fn utf8_edit_columns_count_from_their_line() {
    let source = ropey::Rope::from_str("ab\ncd\nef\n");
    assert_eq!(
        checked_byte_offset(&source, at(1, 1), PositionEncoding::Utf8),
        Ok(ByteOffset::new(4))
    );
    assert_eq!(
        checked_byte_offset(&source, at(2, 2), PositionEncoding::Utf8),
        Ok(ByteOffset::new(8))
    );
}

#[test]
fn utf16_columns_inside_a_split_character_clamp_to_the_line() {
    let line = "a\u{e9}b";
    assert_eq!(
        crate::to_server_col_slice(line.into(), ByteColumn::new(2), PositionEncoding::Utf16).get(),
        3
    );
    assert_eq!(
        crate::to_server_col_slice(line.into(), ByteColumn::new(99), PositionEncoding::Utf16).get(),
        3
    );
    assert_eq!(
        crate::to_server_col_slice(line.into(), ByteColumn::new(3), PositionEncoding::Utf16).get(),
        2
    );
}

fn remote() -> Workspace {
    Workspace::Remote {
        endpoint: strop_core::workspace::RemoteEndpoint::parse("ssh://dev@host:22").unwrap(),
        root: PathBuf::from("/srv"),
    }
}

#[test]
fn a_remote_workspace_names_its_endpoint() {
    assert!(remote().endpoint().is_some());
}

#[test]
fn remote_uris_escape_everything_but_the_unreserved_set() {
    let workspace = remote();
    let uri = workspace
        .uri(Path::new("/srv/Az09-._~/dir/a b#c%d.rs"))
        .unwrap();
    assert_eq!(uri.as_str(), "file:///srv/Az09-._~/dir/a%20b%23c%25d.rs");
    assert_eq!(workspace.uri(Path::new("/srv/a\0b")), None);
}

#[test]
fn remote_decoding_accepts_an_escape_at_the_very_end() {
    let workspace = remote();
    let uri = async_lsp::lsp_types::Url::parse("file:///a%41").unwrap();
    assert_eq!(workspace.decode(&uri), Some(PathBuf::from("/aA")));
    let uri = async_lsp::lsp_types::Url::parse("file:///a%4").unwrap();
    assert_eq!(workspace.decode(&uri), None);
}

#[test]
fn the_registry_names_its_embedded_servers() {
    for (language, server) in [
        ("rust", "rust-analyzer"),
        ("c", "clangd"),
        ("cpp", "clangd"),
        ("python", "pyright"),
        ("lua", "lua-language-server"),
        ("go", "gopls"),
        ("javascript", "typescript-language-server"),
        ("typescript", "typescript-language-server"),
        ("json", "vscode-json-language-server"),
        ("shellscript", "bash-language-server"),
    ] {
        let (name, hint) = registry::embedded_server(language).unwrap();
        assert_eq!(name, server, "{language}");
        assert!(!hint.is_empty() && hint != "xyzzy", "{language}");
    }
    assert_eq!(registry::embedded_server("brainfuck"), None);
    assert!(registry::embedded_server("lua").unwrap().1.contains("lua"));
}

#[test]
fn extensions_map_to_languages() {
    assert_eq!(registry::language_for_extension_name("rs"), Some("rust"));
    assert_eq!(registry::language_for_extension_name("py"), Some("python"));
    assert_eq!(registry::language_for_extension_name("zzz"), None);
}

#[test]
fn a_spec_lists_its_command_then_arguments() {
    let languages = crate::languages::Languages::load_layers(None, None);
    let spec = registry::for_extension(".py", &languages).unwrap();
    let argv: Vec<_> = spec
        .argv()
        .iter()
        .map(|part| part.to_str().unwrap())
        .collect();
    assert_eq!(argv, ["pyright-langserver", "--stdio"]);
}
