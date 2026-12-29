//! The pure model, pinned function by function: what each accessor, parser
//! and classifier answers for every case it distinguishes (#529).

use std::path::PathBuf;

use strop_core::workspace::RemoteEndpoint;
use strop_kernel::lines::Region;

use crate::log::{LogRecords, LogRow, FIELD, RECORD};
use crate::memory::{
    age_at, is_uncommitted_sha, parse_summary, BlameCard, BlameLine, CommitSummary, FileStatus,
};
use crate::*;

fn line(origin: LineOrigin, text: &str, has_newline: bool) -> DiffLine {
    DiffLine {
        origin,
        old_lineno: None,
        new_lineno: None,
        text: text.as_bytes().to_vec(),
        has_newline,
    }
}

fn remote() -> RepoTarget {
    RepoTarget::Remote {
        endpoint: RemoteEndpoint::parse("ssh://fixture@box.example:2222").unwrap(),
        workdir: PathBuf::from("/srv/proj"),
    }
}

fn context(repo: RepoTarget) -> GitContext {
    GitContext {
        repo,
        head_sha: None,
        head_branch: None,
    }
}

// ---- context and target ----

#[test]
fn a_remote_repository_names_its_endpoint_and_a_local_one_does_not() {
    let target = remote();
    assert!(target.is_remote());
    assert_eq!(
        target.endpoint(),
        Some(&RemoteEndpoint::parse("ssh://fixture@box.example:2222").unwrap())
    );
    let local = RepoTarget::Local {
        workdir: PathBuf::from("/w"),
    };
    assert!(!local.is_remote());
    assert!(local.endpoint().is_none());
}

#[test]
fn a_context_answers_for_its_repository() {
    let remote = context(remote());
    assert!(remote.is_remote());
    assert!(remote.endpoint().is_some());
    assert_eq!(remote.workdir(), std::path::Path::new("/srv/proj"));
    let local = context(RepoTarget::Local {
        workdir: PathBuf::from("/w"),
    });
    assert!(!local.is_remote());
    assert!(local.endpoint().is_none());
}

#[test]
fn every_git_error_says_what_went_wrong() {
    assert_eq!(
        GitError::Native("bad index".into()).to_string(),
        "bad index"
    );
    assert_eq!(
        GitError::OutsideWorkdir.to_string(),
        "path is outside the repository workdir"
    );
    assert_eq!(
        GitError::NothingStaged.to_string(),
        "nothing staged — s stages a file in Space g g"
    );
}

// ---- status ----

#[test]
fn sections_are_titled_in_the_order_the_buffer_lists_them() {
    let titles: Vec<_> = Section::ALL.iter().map(|section| section.title()).collect();
    assert_eq!(titles, ["Conflicts", "Staged", "Unstaged", "Untracked"]);
}

#[test]
fn each_change_has_its_letter() {
    let letters: Vec<_> = [
        Change::Added,
        Change::Modified,
        Change::Deleted,
        Change::TypeChanged,
        Change::Conflicted,
        Change::Untracked,
    ]
    .iter()
    .map(|change| change.letter())
    .collect();
    assert_eq!(letters, ['A', 'M', 'D', 'T', 'U', '?']);
}

fn entry(section: Section, change: Change, rel: &str) -> StatusEntry {
    StatusEntry {
        section,
        change,
        rel: PathBuf::from(rel),
        marker_line: None,
        conflict_count: 0,
    }
}

#[test]
fn status_row_identity_ignores_only_marker_observations() {
    let old = entry(Section::Conflicts, Change::Conflicted, "a");
    let mut current = old.clone();
    current.marker_line = Some(5);
    current.conflict_count = 2;
    assert!(old.same_row(&current));
    assert!(!old.same_row(&entry(Section::Conflicts, Change::Conflicted, "b")));
    let working = entry(Section::Unstaged, Change::Modified, "a");
    assert!(!working.same_row(&entry(Section::Staged, Change::Modified, "a")));
    assert!(!working.same_row(&entry(Section::Unstaged, Change::Deleted, "a")));
}

#[test]
fn a_conflict_blocks_commit_even_with_staged_work_and_no_markers() {
    let mut tree = WorkingTree::default();
    assert_eq!(tree.require_resolved(), Ok(()));
    tree.entries
        .push(entry(Section::Staged, Change::Modified, "b"));
    assert_eq!(tree.require_resolved(), Ok(()));
    tree.entries
        .push(entry(Section::Conflicts, Change::Conflicted, "a"));
    assert_eq!(tree.require_resolved(), Err(GitError::Unmerged));
    assert_eq!(
        GitError::Unmerged.to_string(),
        "resolve and stage all conflicts before committing"
    );
}

#[test]
fn only_a_trailing_slash_makes_an_entry_a_directory() {
    assert!(entry(Section::Untracked, Change::Untracked, "build/").is_directory());
    assert!(!entry(Section::Untracked, Change::Untracked, "build").is_directory());
    assert!(!entry(Section::Staged, Change::Added, "a/b.rs").is_directory());
}

#[test]
fn a_section_lists_only_its_own_entries() {
    let tree = WorkingTree {
        head: Some("main".into()),
        in_progress: None,
        tracking: None,
        entries: vec![
            entry(Section::Staged, Change::Added, "a"),
            entry(Section::Unstaged, Change::Modified, "a"),
            entry(Section::Staged, Change::Deleted, "b"),
            entry(Section::Untracked, Change::Untracked, "c"),
        ],
    };
    let staged: Vec<_> = tree.section(Section::Staged).map(|e| e.change).collect();
    assert_eq!(staged, [Change::Added, Change::Deleted]);
    assert_eq!(tree.section(Section::Unstaged).count(), 1);
    assert_eq!(tree.section(Section::Untracked).count(), 1);
    assert_eq!(tree.section(Section::Conflicts).count(), 0);
}

#[test]
fn line_stats_are_read_from_the_edge_of_the_entrys_section() {
    let stat = |added, deleted| LineStat {
        added,
        deleted,
        binary: false,
    };
    let mut stats = LineStats::default();
    stats.staged.insert(PathBuf::from("a"), stat(1, 2));
    stats.worktree.insert(PathBuf::from("a"), stat(3, 4));
    stats.worktree.insert(PathBuf::from("new"), stat(5, 0));
    let of = |section, rel| stats.of(&entry(section, Change::Modified, rel));
    assert_eq!(of(Section::Staged, "a"), Some(stat(1, 2)));
    assert_eq!(of(Section::Unstaged, "a"), Some(stat(3, 4)));
    assert_eq!(of(Section::Untracked, "new"), Some(stat(5, 0)));
    assert_eq!(of(Section::Conflicts, "a"), None);
    assert_eq!(of(Section::Staged, "new"), None);
}

// ---- diff ----

#[test]
fn a_diff_line_keeps_its_terminator_only_when_the_source_had_one() {
    assert_eq!(
        line(LineOrigin::Context, "x", true).bytes_with_terminator(),
        b"x\n"
    );
    assert_eq!(
        line(LineOrigin::Context, "x", false).bytes_with_terminator(),
        b"x"
    );
    assert_eq!(
        line(LineOrigin::Context, "", true).bytes_with_terminator(),
        b"\n"
    );
    assert_eq!(
        line(LineOrigin::Context, "", false).bytes_with_terminator(),
        b""
    );
}

#[test]
fn a_hunks_kind_comes_from_its_line_origins() {
    let kind = |origins: &[LineOrigin]| {
        let lines = origins.iter().map(|o| line(*o, "x", true)).collect();
        Hunk::build(1, 1, 1, 1, lines).kind
    };
    use LineOrigin::*;
    assert_eq!(kind(&[Context, Addition]), HunkKind::Add);
    assert_eq!(kind(&[Deletion, Context]), HunkKind::Delete);
    assert_eq!(kind(&[Deletion, Addition]), HunkKind::Change);
    assert_eq!(kind(&[Context]), HunkKind::Change);
}

#[test]
fn a_file_diff_counts_additions_and_deletions_apart() {
    use LineOrigin::*;
    let hunk = Hunk::build(
        1,
        4,
        1,
        5,
        vec![
            line(Context, "c", true),
            line(Addition, "a1", true),
            line(Addition, "a2", true),
            line(Deletion, "d", true),
            line(Addition, "a3", true),
        ],
    );
    // context lines are neither: with these two the three origins count 1, 3 and 2 lines
    let other = Hunk::build(
        9,
        3,
        10,
        2,
        vec![
            line(Context, "c2", true),
            line(Context, "c3", true),
            line(Deletion, "d2", true),
        ],
    );
    let diff = FileDiff::from_hunks(PathBuf::from("f"), vec![hunk, other]);
    assert_eq!((diff.added, diff.deleted), (3, 2));
    assert_eq!(diff.hunks.len(), 2);
}

#[test]
fn a_hunk_header_is_the_unified_header() {
    let hunk = Hunk::build(3, 4, 5, 6, Vec::new());
    assert_eq!(hunk.header(), "@@ -3,4 +5,6 @@");
}

#[test]
fn a_hunks_first_line_is_zero_based_and_an_empty_side_names_the_gap() {
    let first =
        |new_start, new_count| Hunk::build(1, 1, new_start, new_count, Vec::new()).new_first();
    assert_eq!(first(5, 3), 4);
    assert_eq!(first(1, 1), 0);
    assert_eq!(first(0, 0), 0);
    assert_eq!(first(7, 0), 7);
}

#[test]
fn a_hunks_regions_are_its_runs_of_changed_lines() {
    use LineOrigin::*;
    let hunk = Hunk::build(
        3,
        4,
        3,
        4,
        vec![
            line(Context, "c", true),
            line(Deletion, "d", true),
            line(Addition, "a", true),
            line(Context, "c", true),
        ],
    );
    let mut regions = Vec::new();
    hunk.regions(&mut regions);
    assert_eq!(
        regions,
        [Region {
            old: 3,
            old_len: 1,
            new: 3,
            new_len: 1
        }]
    );
}

#[test]
fn a_regions_signs_follow_its_additions_and_deletions() {
    let signs = |old_len, new, new_len| {
        Sign::of_region(&Region {
            old: 1,
            old_len,
            new,
            new_len,
        })
        .collect::<Vec<_>>()
    };
    assert_eq!(signs(0, 7, 2), [(7, Sign::Add), (8, Sign::Add)]);
    assert_eq!(signs(1, 7, 2), [(7, Sign::Change), (8, Sign::Change)]);
    assert_eq!(signs(2, 4, 0), [(4, Sign::DeleteAfter)]);
    assert_eq!(signs(0, 4, 0), [(4, Sign::DeleteAfter)]);
}

// ---- log ----

fn commit_row(graph: &str, sha: &str, refs: &str, subject: &str) -> String {
    format!(
        "{graph}{RECORD}{sha}{FIELD}{short}{FIELD}Ada{FIELD}1700000000{FIELD}{refs}{FIELD}{subject}\n",
        short = &sha[..3]
    )
}

#[test]
fn a_log_row_names_its_commit_or_nothing() {
    let mut records = LogRecords::new(false);
    let rows =
        records.push(commit_row("* ", "abcdef", "HEAD -> main, tag: v1", "first").as_bytes());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sha(), Some("abcdef"));
    let commit = rows[0].commit.as_ref().unwrap();
    assert_eq!(commit.short, "abc");
    assert_eq!(commit.author, "Ada");
    assert_eq!(commit.time, 1_700_000_000);
    assert_eq!(commit.subject, "first");
    assert_eq!(commit.refs, ["HEAD -> main", "tag: v1"]);
    assert_eq!(rows[0].graph, "* ");
    let connector = LogRow {
        graph: "|\\".into(),
        commit: None,
    };
    assert_eq!(connector.sha(), None);
}

#[test]
fn connector_rows_are_rows_and_blank_lines_are_not() {
    let mut records = LogRecords::new(false);
    let rows = records.push(b"|\\\n\n|/\n");
    let graphs: Vec<_> = rows.iter().map(|row| row.graph.as_str()).collect();
    assert_eq!(graphs, ["|\\", "|/"]);
    assert!(rows.iter().all(|row| row.commit.is_none()));
}

#[test]
fn rows_arrive_whole_whatever_the_chunk_boundaries() {
    let text = commit_row("* ", "abcdef", "", "one") + &commit_row("* ", "123456", "", "two");
    let (head, tail) = text.as_bytes().split_at(text.len() / 2 + 3);
    let mut records = LogRecords::new(false);
    let mut rows = records.push(head);
    assert_eq!(rows.len(), 1, "only the row whose newline arrived");
    rows.extend(records.push(tail));
    let shas: Vec<_> = rows.iter().filter_map(|row| row.sha()).collect();
    assert_eq!(shas, ["abcdef", "123456"]);
    assert_eq!(records.finish(), None, "nothing is left over");
}

#[test]
fn a_chunk_without_a_newline_waits() {
    let mut records = LogRecords::new(false);
    assert!(records.push(b"|\\").is_empty());
    let rows = records.push(b"\n");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].graph, "|\\");
}

#[test]
fn the_end_of_the_stream_yields_a_last_row_without_its_newline() {
    let mut records = LogRecords::new(false);
    let line = commit_row("* ", "abcdef", "", "last");
    assert!(records.push(line.trim_end().as_bytes()).is_empty());
    let row = records.finish().expect("the pending row");
    assert_eq!(row.sha(), Some("abcdef"));
    assert_eq!(LogRecords::new(false).finish(), None);
}

#[test]
fn a_ranged_history_keeps_only_commit_rows() {
    let mut records = LogRecords::new(true);
    let text = format!(
        "|\\\ndiff --git a b\n+patch with a {RECORD} separator\n{}",
        commit_row("", "abcdef", "", "kept")
    );
    let rows = records.push(text.as_bytes());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].sha(), Some("abcdef"));
    assert_eq!(rows[0].graph, "");
}

// ---- memory ----

#[test]
fn an_all_zero_sha_is_the_uncommitted_worktree() {
    assert!(is_uncommitted_sha(
        "0000000000000000000000000000000000000000"
    ));
    assert!(is_uncommitted_sha("0"));
    assert!(!is_uncommitted_sha(""));
    assert!(!is_uncommitted_sha(
        "0000000000000000000000000000000000000001"
    ));
    assert!(!is_uncommitted_sha("1000"));
}

#[test]
fn blame_rows_know_whether_they_are_uncommitted() {
    let card = |sha: &str| BlameCard {
        sha: sha.into(),
        short_sha: String::new(),
        author: String::new(),
        age: String::new(),
        summary: String::new(),
        line: 1,
    };
    let blame = |sha: &str| BlameLine {
        sha: sha.into(),
        author: String::new(),
        age: String::new(),
        ts: 0,
    };
    assert!(card("0000").is_uncommitted());
    assert!(!card("abc0").is_uncommitted());
    assert!(blame("0000").is_uncommitted());
    assert!(!blame("abc0").is_uncommitted());
}

#[test]
fn git_status_letters_map_to_their_statuses_and_back() {
    for (letter, status) in [
        (b'A', FileStatus::Added),
        (b'C', FileStatus::Copied),
        (b'D', FileStatus::Deleted),
        (b'M', FileStatus::Modified),
        (b'R', FileStatus::Renamed),
        (b'T', FileStatus::TypeChanged),
        (b'U', FileStatus::Unmerged),
        (b'X', FileStatus::Other),
        (b'B', FileStatus::Other),
    ] {
        assert_eq!(
            FileStatus::from_letter(letter),
            status,
            "{}",
            letter as char
        );
    }
    assert_eq!(FileStatus::Other.letter(), 'X');
    assert_eq!(FileStatus::Deleted.letter(), 'D');
}

#[test]
fn a_commit_header_splits_into_its_fields() {
    let summary =
        parse_summary(b"abc123\0Ada Lovelace\x001700000000\0the subject\0body line\nmore\n\n")
            .unwrap();
    assert_eq!(
        summary,
        CommitSummary {
            sha: "abc123".into(),
            author: "Ada Lovelace".into(),
            time: 1_700_000_000,
            subject: "the subject".into(),
            body: "body line\nmore".into(),
        }
    );
    assert!(parse_summary(b"abc\0Ada\0notatime\0s\0b").is_err());
    assert!(parse_summary(b"abc\0Ada").is_err());
}

const NOW: i64 = 1_800_000_000;

fn age_of(seconds_ago: i64) -> String {
    age_at(NOW, NOW - seconds_ago)
}

#[test]
fn an_age_is_worded_in_its_largest_whole_unit() {
    const DAY: i64 = 86_400;
    for (seconds, words) in [
        (0, "0m"),
        (59, "0m"),
        (60, "1m"),
        (3_599, "59m"),
        (3_600, "1h"),
        (DAY - 1, "23h"),
        (DAY, "1d"),
        (30 * DAY - 1, "29d"),
        (30 * DAY, "1mo"),
        (365 * DAY - 1, "12mo"),
        (365 * DAY, "1y"),
        (3 * 365 * DAY, "3y"),
    ] {
        assert_eq!(age_of(seconds), words, "{seconds}s ago");
    }
    assert_eq!(
        age_of(-500),
        "0m",
        "a commit from the future is not negative"
    );
}

// ---- numstat ----

#[test]
fn a_numstat_row_is_binary_only_when_both_counts_are_dashes() {
    use crate::numstat::parse_numstat;
    let binary = parse_numstat(b"-\t-\timg.png\0").unwrap();
    assert!(binary[0].binary);
    assert!(parse_numstat(b"-\t3\ta.rs\0").is_err());
    assert!(parse_numstat(b"3\t-\ta.rs\0").is_err());
    let text = parse_numstat(b"3\t4\ta.rs\0").unwrap();
    assert!(!text[0].binary);
    assert_eq!((text[0].added, text[0].deleted), (3, 4));
}
