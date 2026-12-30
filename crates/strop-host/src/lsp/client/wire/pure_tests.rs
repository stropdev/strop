use super::*;
use std::io::Write;
use strop_core::workspace::ResourceLocation;

fn location_at(path: &std::path::Path, line: usize) -> ServerLocation {
    ServerLocation {
        doc: ResourceLocation::local(path.to_path_buf()),
        position: ServerPosition {
            line: LineIndex::new(line),
            column: strop_lsp::protocol::ServerColumn::new(0),
        },
    }
}

fn file_with(dir: &std::path::Path, name: &str, text: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::File::create(&path)
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    path
}

#[test]
fn rows_show_the_line_each_location_points_at() {
    let dir = tempfile::tempdir().unwrap();
    let a = file_with(dir.path(), "a.rs", "zero\none\ntwo\n");
    let b = file_with(dir.path(), "b.rs", "bee\n");
    let lines = source_lines(
        crate::cap::mint_host_caps().files,
        &[
            location_at(&a, 1),
            location_at(&b, 0),
            location_at(&a, 2),
            location_at(&a, 9),
        ],
    );
    assert_eq!(lines, ["one", "bee", "two", ""]);
}

#[test]
fn unreadable_remote_and_large_sources_leave_the_row_empty() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.rs");
    let big = file_with(dir.path(), "big.rs", &"x\n".repeat(SOURCE_BYTES as usize));
    let exact = file_with(dir.path(), "exact.rs", &"y".repeat(SOURCE_BYTES as usize));
    let remote = ServerLocation {
        doc: ResourceLocation::remote(
            strop_core::workspace::RemoteEndpoint::parse("ssh://h:22").unwrap(),
            PathBuf::from("/srv/a.rs"),
        ),
        position: ServerPosition {
            line: LineIndex::new(0),
            column: strop_lsp::protocol::ServerColumn::new(0),
        },
    };
    let lines = source_lines(
        crate::cap::mint_host_caps().files,
        &[
            location_at(&missing, 0),
            location_at(dir.path(), 0),
            location_at(&big, 0),
            location_at(&exact, 0),
            remote,
        ],
    );
    assert_eq!(lines[0], "");
    assert_eq!(lines[1], "");
    assert_eq!(lines[2], "");
    // A file of exactly the byte bound is still read.
    assert_eq!(lines[3].len(), SOURCE_BYTES as usize);
    assert_eq!(lines[4], "");
}

#[test]
fn only_the_first_sixty_four_files_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<PathBuf> = (0..SOURCE_FILES + 1)
        .map(|n| file_with(dir.path(), &format!("f{n}.rs"), "text\n"))
        .collect();
    let items: Vec<ServerLocation> = paths.iter().map(|path| location_at(path, 0)).collect();
    let lines = source_lines(crate::cap::mint_host_caps().files, &items);
    assert!(lines[..SOURCE_FILES].iter().all(|line| line == "text"));
    assert_eq!(lines[SOURCE_FILES], "");
    // A file already known is still served once the table is full.
    let mut again = items.clone();
    again.push(location_at(&paths[0], 0));
    assert_eq!(
        source_lines(crate::cap::mint_host_caps().files, &again)[SOURCE_FILES + 1],
        "text"
    );
}

#[test]
fn the_first_goto_location_is_taken_from_each_response_shape() {
    let at = |line: u32| lt::Location {
        uri: lt::Url::parse("file:///a.rs").unwrap(),
        range: lt::Range::new(lt::Position::new(line, 0), lt::Position::new(line, 1)),
    };
    let first = |response| first_location(response).map(|l| l.range.start.line);
    assert_eq!(first(lt::GotoDefinitionResponse::Scalar(at(4))), Some(4));
    assert_eq!(
        first(lt::GotoDefinitionResponse::Array(vec![at(5), at(6)])),
        Some(5)
    );
    assert_eq!(first(lt::GotoDefinitionResponse::Array(vec![])), None);
    let link = |line: u32| lt::LocationLink {
        origin_selection_range: None,
        target_uri: lt::Url::parse("file:///l.rs").unwrap(),
        target_range: lt::Range::new(lt::Position::new(0, 0), lt::Position::new(9, 0)),
        target_selection_range: lt::Range::new(
            lt::Position::new(line, 2),
            lt::Position::new(line, 3),
        ),
    };
    assert_eq!(
        first(lt::GotoDefinitionResponse::Link(vec![link(7), link(8)])),
        Some(7)
    );
}

#[test]
fn locations_count_what_could_not_be_mapped() {
    let workspace = strop_lsp::target::Workspace::Local {
        root: PathBuf::from("/w"),
    };
    let good = lt::Location {
        uri: lt::Url::parse("file:///w/a.rs").unwrap(),
        range: lt::Range::default(),
    };
    let foreign = lt::Location {
        uri: lt::Url::parse("https://example.com/a.rs").unwrap(),
        range: lt::Range::default(),
    };
    let (items, dropped) = locations(
        vec![good.clone(), foreign.clone(), good, foreign],
        &workspace,
    );
    assert_eq!(items.len(), 2);
    assert_eq!(dropped, 2);
    assert_eq!(items[0].doc.path, PathBuf::from("/w/a.rs"));
}
