//! Real POSIX shell round-trip tests for `strop_core::remote::remote_line`.
use std::process::Command;
use strop_core::remote::remote_line;

/// The line a real POSIX shell parses back into exactly the argv
/// that was quoted: `printf '%s\0'` echoes each word NUL-terminated.
fn round_trip(words: &[&[u8]]) -> Vec<Vec<u8>> {
    let mut argv: Vec<&[u8]> = vec![b"printf", b"%s\\0"];
    argv.extend_from_slice(words);
    let line = remote_line(&argv, Some(b"/"));
    use std::os::unix::ffi::OsStrExt;
    let output = Command::new("sh")
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(&line))
        .output()
        .expect("sh runs");
    assert!(output.status.success(), "{output:?}");
    let mut parsed: Vec<Vec<u8>> = output
        .stdout
        .split(|byte| *byte == 0)
        .map(<[u8]>::to_vec)
        .collect();
    assert_eq!(parsed.pop(), Some(Vec::new()), "NUL-terminated words");
    parsed
}

#[test]
fn hostile_words_survive_the_remote_shell_exactly() {
    let words: [&[u8]; 9] = [
        b"plain",
        b"two words",
        b"it's",
        b"'",
        b"$HOME `id` $(id) \\n",
        b"semi; rm -rf / && echo |",
        b"line\nbreak",
        b"*?[glob]~",
        b"bytes-\xff\xfe",
    ];
    assert_eq!(round_trip(&words), words.map(<[u8]>::to_vec));
}

#[test]
fn empty_words_stay_words() {
    assert_eq!(
        round_trip(&[b"", b"x", b""]),
        vec![vec![], b"x".to_vec(), vec![]]
    );
}
