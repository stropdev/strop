//! Editable filename fields use the lossless Directory spelling, not input URIs.
use std::path::PathBuf;
use std::str::Chars;
pub(super) fn decode(text: &str) -> Result<PathBuf, String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character == '\\' {
            decode_escape(&mut characters, &mut bytes)?;
            continue;
        }
        if character.is_control()
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            return Err("control characters in filenames must use visible escapes".into());
        }
        push_utf8(&mut bytes, character);
    }
    if bytes.contains(&0) {
        return Err("a filename cannot contain NUL".into());
    }
    let path = strop_core::workspace::addr::uri::bytes_to_path(bytes)
        .map_err(|error| error.to_string())?;
    if path.is_absolute() || path.has_root() {
        return Err("draft destinations are relative to their Directory; use Move for an absolute destination".into());
    }
    if path.file_name().is_none() {
        return Err("a filename needs a nonempty final component".into());
    }
    Ok(path)
}

fn push_utf8(bytes: &mut Vec<u8>, character: char) {
    let mut encoded = [0; 4];
    bytes.extend_from_slice(character.encode_utf8(&mut encoded).as_bytes());
}

/// The bytes the escape after a backslash stands for.
fn decode_escape(characters: &mut Chars<'_>, bytes: &mut Vec<u8>) -> Result<(), String> {
    match characters.next().ok_or("unfinished filename escape")? {
        '\\' => bytes.push(b'\\'),
        'n' => bytes.push(b'\n'),
        'r' => bytes.push(b'\r'),
        't' => bytes.push(b'\t'),
        'x' => {
            let high = hex_digit(characters)?;
            let low = hex_digit(characters)?;
            bytes.push(((high << 4) | low) as u8);
        }
        'u' => push_utf8(bytes, unicode_escape(characters)?),
        _ => return Err("unknown filename escape; use \\\\ for a literal backslash".into()),
    }
    Ok(())
}

fn hex_digit(characters: &mut Chars<'_>) -> Result<u32, String> {
    characters
        .next()
        .and_then(|value| value.to_digit(16))
        .ok_or_else(|| "\\x needs two hexadecimal digits".into())
}

/// `{HEX}` after `\u`: one to six digits naming a scalar.
fn unicode_escape(characters: &mut Chars<'_>) -> Result<char, String> {
    if characters.next() != Some('{') {
        return Err("Unicode filename escapes use \\u{HEX}".into());
    }
    let mut value = 0_u32;
    let mut count = 0;
    loop {
        let character = characters
            .next()
            .ok_or("unfinished Unicode filename escape")?;
        if character == '}' {
            break;
        }
        count += 1;
        if count > 6 {
            return Err("Unicode filename escape is too long".into());
        }
        value = value
            .checked_mul(16)
            .and_then(|value| {
                character
                    .to_digit(16)
                    .and_then(|digit| value.checked_add(digit))
            })
            .ok_or("invalid Unicode filename escape")?;
    }
    if count == 0 {
        return Err("empty Unicode filename escape".into());
    }
    char::from_u32(value).ok_or_else(|| "invalid Unicode scalar in filename".into())
}
