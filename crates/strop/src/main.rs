//! The `strop` binary.
#![deny(unreachable_pub)]

/// The binary's allocator: musl's own is 2–3× slower per keystroke
/// (RFC 2026-11-28 D1). Libraries keep the system allocator, and this
/// crate's test build counts allocations over it
/// (`render/frame_alloc_tests.rs`).
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[tauten::startup]
fn main() -> std::process::ExitCode {
    strop_editor::run(
        std::env::args_os().skip(1).collect(),
        &strop_editor::mint_host_caps(),
    )
}
