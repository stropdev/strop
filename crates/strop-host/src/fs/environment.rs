//! Pure captured platform context. Workers never change process-global environment.
use std::path::PathBuf;
pub use strop_core::fs::Environment;

pub(crate) fn capture_environment() -> Environment {
    Environment {
        home: std::env::var_os("HOME").map(PathBuf::from),
        data_home: std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
    }
}
