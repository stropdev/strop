//! Files dropped on the window (#409), as pure decisions: which file opens, what the strip
//! says about the rest, and what the file's name must be before it is converted. The
//! conversion itself (`wslpath`) is `platform::dropped_path`, and the open is the bridge's
//! `Client::Open` (docs/specs/bridge.md, "Opening a file").
use crate::operand::{self, Decision};
use std::path::{Path, PathBuf};

/// What a drop asks for: one file, and how many others came with it.
#[derive(Debug, PartialEq, Eq)]
pub struct Dropped {
    pub first: PathBuf,
    pub others: usize,
}

/// The first dropped file in the order the system reports, or `None` for an empty drop. `:e`
/// takes one file and an open is asynchronous, so a second `Open` would meet the first's
/// unsaved-work rule or replace it unseen: the rest are counted and named in the strip.
pub fn plan(paths: &[PathBuf]) -> Option<Dropped> {
    let (first, rest) = paths.split_first()?;
    Some(Dropped {
        first: first.clone(),
        others: rest.len(),
    })
}

/// What the strip says when other files were dropped too; nothing for one file.
pub fn note(first: &Path, others: usize) -> Option<String> {
    // Split on both separators: a Windows path names its file after `\`, whichever host
    // this is compiled for.
    let text = first.to_string_lossy();
    let name = text.rsplit(['\\', '/']).next().unwrap_or(&text);
    match others {
        0 => None,
        1 => Some(format!("opened {name}; 1 other dropped file not opened")),
        n => Some(format!("opened {name}; {n} other dropped files not opened")),
    }
}

/// The Windows path to hand to `wslpath -u`: valid Unicode with a drive or a UNC prefix. A
/// path the system reports for a drop always has one, so anything else is refused here rather
/// than guessed at on the editor's side.
pub fn operand(path: &Path) -> Result<String, String> {
    let Some(text) = path.to_str() else {
        return Err(format!(
            "cannot open {}: the name is not valid Unicode",
            path.display()
        ));
    };
    match operand::decide(text, None, "", |_| false) {
        Decision::Convert(absolute) => Ok(absolute),
        Decision::PassThrough | Decision::Refuse(_) => {
            Err(format!("cannot open {text}: not an absolute Windows path"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<PathBuf> {
        names.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn the_first_file_opens_and_the_rest_are_counted() {
        assert_eq!(plan(&[]), None);
        assert_eq!(
            plan(&paths(&["C:\\a\\one.rs"])),
            Some(Dropped {
                first: "C:\\a\\one.rs".into(),
                others: 0
            })
        );
        let many = plan(&paths(&["C:\\a\\one.rs", "C:\\b\\two.rs", "D:\\three.rs"])).unwrap();
        assert_eq!((many.first, many.others), ("C:\\a\\one.rs".into(), 2));
    }

    #[test]
    fn the_strip_names_the_file_only_when_others_were_left() {
        let first = Path::new("C:\\a\\one.rs");
        assert_eq!(note(first, 0), None);
        assert_eq!(
            note(first, 1).as_deref(),
            Some("opened one.rs; 1 other dropped file not opened")
        );
        assert_eq!(
            note(first, 3).as_deref(),
            Some("opened one.rs; 3 other dropped files not opened")
        );
    }

    #[test]
    fn only_a_windows_absolute_path_is_converted() {
        for ok in ["C:\\work\\a b.rs", "d:/x/y.txt", "\\\\server\\share\\f"] {
            assert_eq!(operand(Path::new(ok)), Ok(ok.into()));
        }
        for bad in ["relative.rs", "sub\\file.rs", "/mnt/c/a.rs", ""] {
            let message = operand(Path::new(bad)).unwrap_err();
            assert!(
                message.contains("not an absolute Windows path"),
                "{message}"
            );
        }
    }
}
