//! The URI byte grammar shared by every address form: percent decoding,
//! native filename bytes and the canonical escape rules. Nothing here
//! interprets a path — metacharacters are data, and a `~` byte is just a
//! byte; whether it means "home" is decided by the *raw* spelling in
//! [`super::location`], never by the decoded value.

use super::error::AddressError;
use std::path::PathBuf;

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Decode a URI path region to native filename bytes. Raw bytes outside the
/// path grammar are refused (percent-encode them); raw non-ASCII UTF-8
/// passes through as data. Remote metacharacters are never special.
/// Decoding alone grants no authority and does not require an absolute path.
pub fn decode_path(text: &str) -> Result<PathBuf, AddressError> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0_usize;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'%' {
            let high = bytes.get(i.saturating_add(1)).copied().and_then(hex_value);
            let low = bytes.get(i.saturating_add(2)).copied().and_then(hex_value);
            match (high, low) {
                (Some(high), Some(low)) => {
                    out.push((high << 4) | low);
                    i = i.saturating_add(3);
                }
                _ => return Err(AddressError::MalformedPercentEscape),
            }
        } else if byte == 0 {
            return Err(AddressError::NulInPath);
        } else if is_raw_path_byte(byte) || byte >= 0x80 {
            out.push(byte);
            i = i.saturating_add(1);
        } else {
            return Err(AddressError::UnencodedPathByte);
        }
    }
    if out.contains(&0) {
        return Err(AddressError::NulInPath);
    }
    bytes_to_path(out)
}

/// Append the canonical URI spelling of native path bytes: only necessary
/// percent escapes, everything the grammar allows stays raw.
pub(crate) fn push_escaped(out: &mut String, bytes: &[u8]) {
    for &byte in bytes {
        if is_raw_path_byte(byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            push_hex_digit(out, byte >> 4);
            push_hex_digit(out, byte & 0x0F);
        }
    }
}

/// One uppercase hex digit of the low four bits of `nibble`.
fn push_hex_digit(out: &mut String, nibble: u8) {
    if let Some(&digit) = HEX.get(usize::from(nibble)) {
        out.push(char::from(digit));
    }
}

/// Lossless URI path spelling for resource references and native Trash metadata.
/// This encoder does not grant resource authority; admission still validates paths.
pub fn encode_path(path: &std::path::Path) -> String {
    let mut value = String::new();
    push_escaped(&mut value, path_bytes(path));
    value
}

/// The value of one hex digit, `None` for any other byte.
pub(super) fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte.saturating_sub(b'0')),
        b'a'..=b'f' => Some(byte.saturating_sub(b'a').saturating_add(10)),
        b'A'..=b'F' => Some(byte.saturating_sub(b'A').saturating_add(10)),
        _ => None,
    }
}

/// RFC 3986 pchar plus `/`: bytes a canonical URI carries raw.
pub(super) fn is_raw_path_byte(byte: u8) -> bool {
    matches!(
        byte,
        b'a'..=b'z'
            | b'A'..=b'Z'
            | b'0'..=b'9'
            | b'-'
            | b'.'
            | b'_'
            | b'~'
            | b'!'
            | b'$'
            | b'&'
            | b'\''
            | b'('
            | b')'
            | b'*'
            | b'+'
            | b','
            | b';'
            | b'='
            | b':'
            | b'@'
            | b'/'
    )
}

/// Drop one leading `/` from a decoded absolute path, yielding the bytes a
/// home query carries (`/~/log` -> `~/log`). The caller proved the slash.
pub(super) fn strip_leading_slash(path: PathBuf) -> PathBuf {
    let bytes = path_bytes(&path);
    debug_assert_eq!(bytes.first(), Some(&b'/'));
    let stripped = bytes.get(1..).unwrap_or_default().to_vec();
    use std::os::unix::ffi::OsStringExt as _;
    PathBuf::from(std::ffi::OsString::from_vec(stripped))
}

pub fn bytes_to_path(bytes: Vec<u8>) -> Result<PathBuf, AddressError> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

pub fn path_bytes(path: &std::path::Path) -> &[u8] {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn decoding_refuses_malformed_escapes_and_keeps_data_bytes() {
        assert_eq!(decode_path("/a%20b%2Fc").unwrap(), Path::new("/a b/c"));
        assert!(matches!(
            decode_path("/%zz"),
            Err(AddressError::MalformedPercentEscape)
        ));
        assert!(matches!(decode_path("/%00"), Err(AddressError::NulInPath)));
    }

    #[test]
    fn escaping_reproduces_only_necessary_escapes() {
        let mut out = String::new();
        push_escaped(&mut out, b"/var log/a#b%c?d");
        assert_eq!(out, "/var%20log/a%23b%25c%3Fd");
    }

    #[test]
    fn hex_digits_decode_in_either_case() {
        for (text, byte) in [
            ("%00a", None),
            ("/%61", Some(b'a')),
            ("/%2f", Some(b'/')),
            ("/%2F", Some(b'/')),
            ("/%aF", Some(0xAF)),
            ("/%Af", Some(0xAF)),
            ("/%ff", Some(0xFF)),
            ("/%0a", Some(0x0A)),
            ("/%A0", Some(0xA0)),
            ("/%f0", Some(0xF0)),
            ("/%19", Some(0x19)),
            ("/%90", Some(0x90)),
        ] {
            let decoded = decode_path(text)
                .ok()
                .map(|path| path_bytes(&path).to_vec());
            assert_eq!(decoded, byte.map(|b: u8| vec![b'/', b]), "{text}");
        }
        for digit in 0..=255u8 {
            let text = format!("/%{digit:02x}");
            if digit == 0 {
                assert!(decode_path(&text).is_err());
            } else {
                assert_eq!(path_bytes(&decode_path(&text).unwrap()), [b'/', digit]);
            }
            let upper = format!("/%{digit:02X}");
            assert_eq!(decode_path(&upper).ok(), decode_path(&text).ok());
        }
    }

    #[test]
    fn a_path_is_encoded_with_only_the_necessary_escapes() {
        assert_eq!(encode_path(Path::new("/tmp/a b")), "/tmp/a%20b");
        assert_eq!(encode_path(Path::new("/")), "/");
        assert_eq!(encode_path(Path::new("")), "");
        assert_eq!(encode_path(Path::new("/~user/x%y")), "/~user/x%25y");
    }
}
