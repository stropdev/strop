//! Which file a command-line operand names. A pure decision, so it is tested
//! without WSL or a Windows filesystem: the caller supplies the Windows current
//! directory and an "exists" probe.

/// What to do with the operand.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    /// Convert this absolute Windows path with `wslpath -u`.
    Convert(String),
    /// Hand the operand to strop unchanged, to resolve against the WSL `cwd`.
    PassThrough,
    /// The operand names nothing in either place; say so instead of opening a
    /// buffer whose name has a backslash in it.
    Refuse(String),
}

/// `C:` or `\\server`: a Windows prefix, so the operand is already absolute
/// (or drive-relative) and `wslpath` is the right tool.
fn has_prefix(operand: &str) -> bool {
    let b = operand.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':') || operand.starts_with("\\\\")
}

/// Join an operand to the Windows current directory, as `cwd\operand`. A rooted
/// operand (`\src\a.rs`) keeps only the drive of `cwd`.
fn join(cwd: &str, operand: &str) -> String {
    if operand.starts_with('\\') || operand.starts_with('/') {
        let drive = cwd.get(..2).filter(|d| has_prefix(d)).unwrap_or("");
        return format!("{drive}{operand}");
    }
    format!("{}\\{operand}", cwd.trim_end_matches(['\\', '/']))
}

/// The rule (docs/gui.md): an operand with a Windows prefix is converted. Any
/// other operand that exists relative to the Windows current directory is made
/// absolute there and converted. Otherwise it passes through relative to the WSL
/// `cwd`, unless it contains a backslash (it can only be a Windows path), in
/// which case it is refused with a message naming both places.
pub fn decide(
    operand: &str,
    windows_cwd: Option<&str>,
    wsl_cwd: &str,
    exists: impl Fn(&str) -> bool,
) -> Decision {
    if has_prefix(operand) {
        return Decision::Convert(operand.into());
    }
    if let Some(cwd) = windows_cwd {
        let candidate = join(cwd, operand);
        if exists(&candidate) {
            return Decision::Convert(candidate);
        }
    }
    if operand.contains('\\') {
        let here = windows_cwd.unwrap_or("(unknown)");
        return Decision::Refuse(format!(
            "{operand} does not exist relative to the Windows directory {here} or the WSL directory {wsl_cwd}"
        ));
    }
    Decision::PassThrough
}

#[cfg(test)]
mod tests {
    use super::*;
    const CWD: &str = "C:\\work\\rel";
    fn with(files: &'static [&'static str]) -> impl Fn(&str) -> bool {
        move |p| files.contains(&p)
    }
    #[test]
    fn prefixed_operands_convert_without_probing() {
        for op in ["C:\\src\\a.rs", "d:/x", "\\\\server\\share\\f", "C:rel.txt"] {
            assert_eq!(
                decide(op, Some(CWD), "~", |_| panic!("probed")),
                Decision::Convert(op.into())
            );
        }
    }
    #[test]
    fn relative_file_in_the_windows_directory_is_made_absolute() {
        let exists = with(&["C:\\work\\rel\\winonly.txt", "C:\\work\\src\\main.rs"]);
        assert_eq!(
            decide(
                ".\\winonly.txt",
                Some(CWD),
                "~",
                with(&["C:\\work\\rel\\.\\winonly.txt"])
            ),
            Decision::Convert("C:\\work\\rel\\.\\winonly.txt".into())
        );
        assert_eq!(
            decide("winonly.txt", Some(CWD), "~", &exists),
            Decision::Convert("C:\\work\\rel\\winonly.txt".into())
        );
        assert_eq!(
            decide(
                "..\\src\\main.rs",
                Some("C:\\work\\rel\\"),
                "~",
                with(&["C:\\work\\rel\\..\\src\\main.rs"])
            ),
            Decision::Convert("C:\\work\\rel\\..\\src\\main.rs".into())
        );
    }
    #[test]
    fn rooted_operand_keeps_the_drive_of_the_windows_directory() {
        assert_eq!(
            decide("\\src\\a.rs", Some(CWD), "~", with(&["C:\\src\\a.rs"])),
            Decision::Convert("C:\\src\\a.rs".into())
        );
    }
    #[test]
    fn a_name_missing_from_the_windows_directory_belongs_to_the_wsl_cwd() {
        assert_eq!(
            decide("Cargo.toml", Some(CWD), "~/proj", |_| false),
            Decision::PassThrough
        );
        assert_eq!(
            decide("sub/x.rs", None, "~", |_| false),
            Decision::PassThrough
        );
    }
    #[test]
    fn the_windows_directory_wins_when_both_have_the_name() {
        assert_eq!(
            decide("Cargo.toml", Some(CWD), "~/proj", |_| true),
            Decision::Convert("C:\\work\\rel\\Cargo.toml".into())
        );
    }
    #[test]
    fn a_backslash_operand_found_nowhere_is_refused_naming_both_places() {
        let Decision::Refuse(m) = decide("sub\\gone.txt", Some(CWD), "~/proj", |_| false) else {
            panic!("expected a refusal");
        };
        assert!(
            m.contains("sub\\gone.txt") && m.contains(CWD) && m.contains("~/proj"),
            "{m}"
        );
        assert!(matches!(
            decide("sub\\gone.txt", None, "~", |_| false),
            Decision::Refuse(_)
        ));
    }
}
