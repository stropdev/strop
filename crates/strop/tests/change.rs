//! Journeys on the real binary (plans/0094 §4, the 0091 acceptance tests):
//! every way of changing many places is one surface with one undo. Each
//! runs the shipped `strop headless` in a tempdir and reads the disk.
use std::path::Path;
use std::process::Command;

/// Run `script` against the project at `root`, opening `file`. The script
/// and the editor's own state live beside the project, never inside the
/// tree it searches.
fn run(root: &Path, script: &str, file: &str) -> String {
    let outside = root.parent().unwrap();
    let steps = outside.join("steps");
    std::fs::write(&steps, script).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_strop"))
        .current_dir(root)
        .env("HOME", outside.join("home"))
        .env("XDG_CONFIG_HOME", outside.join("config"))
        .env("XDG_STATE_HOME", outside.join("state"))
        .env_remove("STROP_LOG")
        .arg("headless")
        .arg(&steps)
        .arg(file)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Every `state` the script printed, in order.
fn states(output: &str) -> Vec<serde_json::Value> {
    output
        .lines()
        .filter_map(|line| line.strip_prefix("─── state "))
        .map(|state| serde_json::from_str(state).unwrap())
        .collect()
}

fn read(root: &Path, name: &str) -> String {
    std::fs::read_to_string(root.join(name)).unwrap()
}

/// Search → collect → `cw` on three excerpts in two files → `:w` → both
/// files changed on disk and no buffer dirty; one `u` in the collection
/// reverts one edit in its source.
#[test]
fn excerpts_edit_their_sources_and_w_writes_the_files() {
    let directory = tempfile::tempdir().unwrap();
    let root = &directory.path().join("project");
    std::fs::create_dir(root).unwrap();
    std::fs::write(root.join("origin.txt"), "start here\n").unwrap();
    let a = "fn first() {\n    needle_one();\n}\n\n\n\n\n\n\nfn second() {\n    needle_two();\n}\n";
    let b = "fn third() {\n    needle_three();\n}\n";
    std::fs::write(root.join("a.rs"), a).unwrap();
    std::fs::write(root.join("b.rs"), b).unwrap();
    let output = run(
        root,
        "keys <space>/\npaste \"needle_\"\nsettle\nkeys <c-o>\nsettle\nframe\n\
         keys /needle_one<cr>cwalpha<esc>\nsettle\n\
         keys /needle_two<cr>cwbeta<esc>\nsettle\n\
         keys /needle_three<cr>cwgamma<esc>\nsettle\n\
         frame\nkeys :w<cr>\nsettle\nstate\n\
         keys u\nsettle\nframe\nstate\n",
        "origin.txt",
    );
    let frames: Vec<&str> = output.split("─── frame ").collect();
    assert!(
        frames[1].contains("search needle_ — 3 hits in 2 files"),
        "{}",
        frames[1]
    );
    assert!(frames[1].contains("needle_one();"), "{}", frames[1]);
    assert!(frames[2].contains("alpha();"), "{}", frames[2]);
    assert!(frames[2].contains("gamma();"), "{}", frames[2]);

    // `:w` wrote both files and left nothing dirty
    let states = states(&output);
    assert_eq!(states[0]["message"], "collection: wrote 2 file(s)");
    assert_eq!(states[0]["dirty_buffers"], 0);
    // one `u` in the collection reverted one edit, in its source
    assert_eq!(states[1]["dirty_buffers"], 1);
    assert!(frames[3].contains("needle_three();"), "{}", frames[3]);
    assert!(frames[3].contains("beta();"), "{}", frames[3]);

    assert_eq!(
        read(root, "a.rs"),
        a.replace("needle_one", "alpha")
            .replace("needle_two", "beta")
    );
    assert_eq!(read(root, "b.rs"), b.replace("needle_three", "gamma"));
}

/// Enter reviews 102 replacements; Enter writes all 34 files and returns
/// to the origin. `u` in the diff reopened from Actions restores every byte.
#[test]
fn replace_is_two_steps_and_u_restores_every_file() {
    const FILES: usize = 34;
    let directory = tempfile::tempdir().unwrap();
    let root = &directory.path().join("project");
    std::fs::create_dir(root).unwrap();
    std::fs::write(root.join("origin.txt"), "start here\n").unwrap();
    let original = |index: usize| {
        format!("// module {index}\nfn open_picker_{index}() {{}}\nlet next = open_picker;\n\ttab\tindented open_picker\n")
    };
    for index in 0..FILES {
        std::fs::write(root.join(format!("mod_{index:02}.rs")), original(index)).unwrap();
    }
    let apply = "keys <space>R\npaste \"open_picker\"\nsettle\n\
                 keys <tab>\npaste \"open_the_picker\"\nsettle\n\
                 keys <cr>\nsettle\nframe\nstate\n\
                 keys <cr>\nsettle\nframe\nstate\n";
    let output = run(root, apply, "origin.txt");
    let frames: Vec<&str> = output.split("─── frame ").collect();
    let review = frames[1];
    for text in [
        "Replace open_picker with open_the_picker",
        "102 in 34 files",
        "mod_00.rs",
        "+3 -3",
        "-fn open_picker_0() {}",
        "+fn open_the_picker_0() {}",
        "enter write 34 files",
    ] {
        assert!(review.contains(text), "missing {text:?} in {review}");
    }
    let receipt = "Replaced 102 in 34 files, all written.";
    let origin = frames[2].split_once("─── state ").unwrap().0;
    assert!(origin.contains("start here"), "{origin}");
    assert!(origin.contains(receipt), "{origin}");
    assert!(origin.contains("space a undo or show the diff"), "{origin}");
    let states = states(&output);
    assert_eq!(states[0]["dirty_buffers"], 0, "a review changes nothing");
    assert_eq!(states[1]["dirty_buffers"], 0, "apply wrote what it changed");
    assert_eq!(states[1]["message"], receipt);
    for index in 0..FILES {
        assert_eq!(
            read(root, &format!("mod_{index:02}.rs")),
            original(index).replace("open_picker", "open_the_picker")
        );
    }

    // We can inspect disk only after the run ends. Repeat the replacement
    // from the original tree, then press `u` in the diff, not in origin.txt.
    for index in 0..FILES {
        std::fs::write(root.join(format!("mod_{index:02}.rs")), original(index)).unwrap();
    }
    let undo = "keys <space>a\nsettle\npaste \"show replacement diff\"\nsettle\n\
                keys <cr>\nsettle\nframe\nkeys u\nsettle\nframe\nstate\n";
    let output = run(root, &format!("{apply}{undo}"), "origin.txt");
    let frames: Vec<&str> = output.split("─── frame ").collect();
    let diff = frames[3];
    assert!(diff.contains(receipt), "{diff}");
    assert!(diff.contains("+fn open_the_picker_0() {}"), "{diff}");
    assert!(frames[4].contains("Replacement undone"), "{}", frames[4]);
    let undone = states_last(&output);
    assert_eq!(undone["message"], "undo replacement: wrote 34 file(s)");
    assert_eq!(undone["dirty_buffers"], 0);
    for index in 0..FILES {
        assert_eq!(
            std::fs::read(root.join(format!("mod_{index:02}.rs"))).unwrap(),
            original(index).into_bytes(),
            "mod_{index:02}.rs is byte-identical"
        );
    }
}

fn states_last(output: &str) -> serde_json::Value {
    states(output).pop().unwrap()
}

/// 0097: `Ctrl-O` typed before the search has finished still collects, with
/// the cursor on the first hit; `]q` steps the hits inside the collection
/// and `Enter` opens the file at the one under the cursor.
#[test]
fn collect_waits_for_the_search_and_enter_opens_the_hit() {
    let directory = tempfile::tempdir().unwrap();
    let root = &directory.path().join("project");
    std::fs::create_dir(root).unwrap();
    std::fs::write(root.join("origin.txt"), "start here\n").unwrap();
    std::fs::write(root.join("a.rs"), "fn first() {\n    needle_one();\n}\n").unwrap();
    std::fs::write(
        root.join("b.rs"),
        "fn second() {\n    let x = 1;\n    needle_two(needle_three());\n}\n",
    )
    .unwrap();
    let output = run(
        root,
        "keys <space>/\npaste \"needle_\"\nkeys <c-o>\nsettle\nframe\nstate\n\
         keys ]q]q\nsettle\nframe\nstate\nkeys <cr>\nsettle\nframe\nstate\n",
        "origin.txt",
    );
    let frames: Vec<&str> = output.split("─── frame ").collect();
    let states = states(&output);
    assert!(
        frames[1].contains("search needle_ — 3 hits in 2 files"),
        "{}",
        frames[1]
    );
    let heading = |name: &str, count: &str| {
        frames[1].lines().any(|row| {
            let row = row.trim_end_matches([' ', '▐']);
            row.contains(name) && row.contains(" ━") && row.ends_with(count)
        })
    };
    assert!(heading("a.rs", " 1 hit"), "{}", frames[1]);
    assert!(heading("b.rs", " 2 hits"), "{}", frames[1]);
    assert_eq!(
        states[0]["message"],
        "3 hits in 2 files — ]q next, Enter opens the file, :w writes"
    );
    // on the first hit's matched text: title, blank, heading, `fn first`,
    // the hit
    assert_eq!(
        (&states[0]["line"], &states[0]["col"]),
        (&5.into(), &5.into())
    );
    // two steps on: still the collection, on the second hit of b.rs
    assert!(frames[2].contains("search needle_"), "{}", frames[2]);
    assert_eq!(states[1]["message"], "hit 3 of 3: b.rs:3");
    // Enter: b.rs itself, at that hit
    assert!(!frames[3].contains("search needle_"), "{}", frames[3]);
    assert!(frames[3].contains("b.rs"), "{}", frames[3]);
    assert_eq!(
        (&states[2]["line"], &states[2]["col"]),
        (&3.into(), &16.into())
    );
}

/// The quickfix names over the same list: `:cdo s/…/…/` at every hit,
/// `:cfdo w` to write, and the files on disk agree.
#[test]
fn cdo_changes_every_hit_and_cfdo_writes() {
    let directory = tempfile::tempdir().unwrap();
    let root = &directory.path().join("project");
    std::fs::create_dir(root).unwrap();
    std::fs::write(root.join("origin.txt"), "start here\n").unwrap();
    for name in ["a.txt", "b.txt", "c.txt"] {
        std::fs::write(root.join(name), "keep\nold value\nkeep\n").unwrap();
    }
    let output = run(
        root,
        "keys <space>/\npaste \"old value\"\nsettle\nkeys <c-o>\nsettle\n\
         keys :cdo s/old/new/<cr>\nsettle\nstate\nkeys :cfdo w<cr>\nsettle\nstate\n\
         keys ]q\nsettle\nstate\n",
        "origin.txt",
    );
    let states = states(&output);
    assert_eq!(
        states[0]["message"],
        ":cdo s/old/new/ — ran on 3 lines in 3 files"
    );
    assert_eq!(states[1]["dirty_buffers"], 0);
    assert!(
        states[2]["message"]
            .as_str()
            .unwrap()
            .starts_with("hit 2 of 3: b.txt:2"),
        "{}",
        states[2]["message"]
    );
    for name in ["a.txt", "b.txt", "c.txt"] {
        assert_eq!(read(root, name), "keep\nnew value\nkeep\n");
    }
}

/// 0091 B2/B6 on the real binary: `\C` in a `:s` pattern makes case count
/// (an all-lowercase pattern alone is smart case, 0093 §3.7), and an 8-row
/// terminal draws the command line instead of panicking.
#[test]
fn substitute_matches_case_when_asked_and_survives_a_tiny_terminal() {
    let directory = tempfile::tempdir().unwrap();
    let root = &directory.path().join("project");
    std::fs::create_dir(root).unwrap();
    std::fs::write(root.join("graph.rs"), "struct Edge;\nlet edge = Edge;\n").unwrap();
    let output = run(
        root,
        "resize 90 8\nkeys :%s/edge\\C/rim/g\nframe\nkeys <cr>\nsettle\nkeys :w<cr>\nsettle\nstate\n",
        "graph.rs",
    );
    let frame = output.split("─── frame ").nth(1).unwrap();
    assert!(frame.contains("%s/edge\\C/rim/g"), "{frame}");
    assert_eq!(read(root, "graph.rs"), "struct Edge;\nlet rim = Edge;\n");
}
