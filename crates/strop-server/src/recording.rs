//! One recording around a CLI command. Full replay and metadata export
//! consume existing recordings instead, outside this boundary.
use std::{ffi::OsString, fmt::Display, io, path::Path};
use strop_trace_io::{record_with, EventKind, TraceError, TraceOptions};

pub use strop_trace::{export::metadata, ContentPolicy};

pub fn run<E: Display + From<TraceError>>(
    arguments: &[OsString],
    trace_path: Option<&Path>,
    content: ContentPolicy,
    terminal_capture: bool,
    headless: bool,
    execute: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    let trace_session = trace_path
        .map(|path| {
            strop_trace_io::start(
                path,
                TraceOptions {
                    content,
                    // a headless script has no wall time: two recordings are identical
                    clock: if headless {
                        strop_trace_io::Clock::Logical
                    } else {
                        strop_trace_io::Clock::Wall
                    },
                    ..TraceOptions::default()
                },
            )
        })
        .transpose()?;
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        record_with(EventKind::Panic, || {
            serde_json::json!({
                "message":info.to_string(), "backtrace":std::backtrace::Backtrace::force_capture().to_string(),
            })
        });
        previous_hook(info);
    }));
    record_with(EventKind::SessionStart, || {
        serde_json::json!({
            "version":env!("CARGO_PKG_VERSION"),
            "argv":arguments.iter().map(|value|value.to_string_lossy()).collect::<Vec<_>>(),
            "cwd":std::env::current_dir().ok().map(|p|p.to_string_lossy().into_owned()),
            "platform":std::env::consts::OS,"architecture":std::env::consts::ARCH,
            "term":std::env::var("TERM").ok(), "colorterm":std::env::var("COLORTERM").ok(),
            "full_content":strop_trace_io::capture_content(),
            "terminal_content":terminal_capture,
            "headless":headless,
        })
    });
    let result = execute();
    if let Err(error) = &result {
        record_with(
            EventKind::Error,
            || serde_json::json!({"source":"application","message":error.to_string()}),
        );
    }
    record_with(
        EventKind::SessionEnd,
        || serde_json::json!({"success":result.is_ok()}),
    );
    let trace_result = trace_session.map(|session| session.finish()).transpose();
    result?;
    trace_result?;
    Ok(())
}

/// The terminal reader observed a change to the physical grid.
pub fn resize(columns: u16, rows: u16) {
    record_with(
        EventKind::Resize,
        || serde_json::json!({"columns":columns,"rows":rows}),
    );
}

pub fn read_error(source: &str, error: &io::Error) {
    record_with(
        EventKind::Error,
        || serde_json::json!({"source":source,"message":error.to_string()}),
    );
}
