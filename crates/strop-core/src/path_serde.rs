//! Versioned native path representation. No lossy round-trip can select a file.
use serde::{Deserialize, Serialize};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("unsupported path encoding version")]
    Encoding,
    #[error("path is empty or contains a native NUL")]
    Invalid,
}

#[tauten::persisted]
#[derive(Serialize, Deserialize)]
#[serde(tag = "encoding", deny_unknown_fields)]
enum Native {
    #[serde(rename = "unix-bytes")]
    Unix { version: u32, bytes: Vec<u8> },
}

pub fn serialize<S: serde::Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    Native::Unix {
        version: 1,
        bytes: path.as_os_str().as_bytes().to_vec(),
    }
    .serialize(serializer)
}

pub fn deserialize<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    decode(Native::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

fn decode(native: Native) -> Result<PathBuf, PathError> {
    let Native::Unix { version, bytes } = native;
    if version != 1 {
        return Err(PathError::Encoding);
    }
    let path = PathBuf::from(std::ffi::OsString::from_vec(bytes));
    validate(&path)?;
    Ok(path)
}

pub fn validate(path: &Path) -> Result<(), PathError> {
    if path.as_os_str().is_empty() || path.as_os_str().as_bytes().contains(&0) {
        return Err(PathError::Invalid);
    }
    Ok(())
}

pub mod option {
    use super::*;
    #[tauten::persisted]
    struct PathRef<'a>(&'a Path);
    impl Serialize for PathRef<'_> {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            super::serialize(self.0, serializer)
        }
    }
    pub fn serialize<S: serde::Serializer>(
        path: &Option<PathBuf>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        path.as_deref().map(PathRef).serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PathBuf>, D::Error> {
        Option::<Native>::deserialize(deserializer)?
            .map(decode)
            .transpose()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Holder {
        #[serde(with = "super")]
        path: PathBuf,
        #[serde(with = "super::option")]
        maybe: Option<PathBuf>,
    }

    fn holder(path: &str, maybe: Option<&str>) -> Holder {
        Holder {
            path: path.into(),
            maybe: maybe.map(PathBuf::from),
        }
    }

    #[test]
    fn paths_round_trip_as_versioned_bytes() {
        let value = holder("/tmp/a b", Some("rel/x"));
        let text = serde_json::to_string(&value).unwrap();
        assert!(text.contains("\"encoding\":\"unix-bytes\""), "{text}");
        assert!(text.contains("\"version\":1"), "{text}");
        assert_eq!(serde_json::from_str::<Holder>(&text).unwrap(), value);
        let none = holder("/x", None);
        let text = serde_json::to_string(&none).unwrap();
        assert!(text.contains("\"maybe\":null"), "{text}");
        assert_eq!(serde_json::from_str::<Holder>(&text).unwrap(), none);
        // bytes that are not UTF-8 survive
        let raw = Holder {
            path: PathBuf::from(std::ffi::OsString::from_vec(vec![b'/', 0xff, 0xfe])),
            maybe: None,
        };
        let text = serde_json::to_string(&raw).unwrap();
        assert_eq!(serde_json::from_str::<Holder>(&text).unwrap(), raw);
    }

    #[test]
    fn a_path_that_cannot_select_a_file_is_refused() {
        let wire = |version: u32, bytes: &str| {
            format!(
                "{{\"path\":{{\"encoding\":\"unix-bytes\",\"version\":{version},\"bytes\":{bytes}}},\"maybe\":null}}"
            )
        };
        assert!(serde_json::from_str::<Holder>(&wire(1, "[47,97]")).is_ok());
        let refused = |text: String| {
            serde_json::from_str::<Holder>(&text)
                .unwrap_err()
                .to_string()
        };
        assert!(refused(wire(2, "[47,97]")).contains("unsupported path encoding version"));
        assert!(refused(wire(0, "[47,97]")).contains("unsupported path encoding version"));
        assert!(refused(wire(1, "[]")).contains("empty or contains a native NUL"));
        assert!(refused(wire(1, "[47,0,97]")).contains("empty or contains a native NUL"));
        // the optional form validates too
        let maybe = "{\"path\":{\"encoding\":\"unix-bytes\",\"version\":1,\"bytes\":[47]},\"maybe\":{\"encoding\":\"unix-bytes\",\"version\":3,\"bytes\":[47]}}";
        assert!(refused(maybe.into()).contains("unsupported path encoding version"));
        assert!(serde_json::from_str::<Holder>(&wire(1, "[47]").replace(
            "\"maybe\":null",
            "\"maybe\":{\"encoding\":\"unix-bytes\",\"version\":1,\"bytes\":[]}"
        ))
        .is_err());
    }

    #[test]
    fn validation_wants_a_non_empty_path_without_nul() {
        assert_eq!(validate(Path::new("a")), Ok(()));
        assert_eq!(validate(Path::new("")), Err(PathError::Invalid));
        assert_eq!(
            validate(Path::new(std::ffi::OsStr::from_bytes(b"a\0b"))),
            Err(PathError::Invalid)
        );
        assert_eq!(
            decode(Native::Unix {
                version: 7,
                bytes: b"a".to_vec()
            })
            .unwrap_err(),
            PathError::Encoding
        );
    }
}
