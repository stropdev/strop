//! strop-lsp-io: the language-server edge. The process, the ordered wire
//! queue and the async-lsp transport; tokio on its own thread per client, the
//! editor sees a channel of typed events, never an async type (0001 §5.6).
//! The protocol model stays in `strop-lsp`.

mod client;
mod host;

pub use client::{
    structure_tokens, Client, EventSink, Events, SpawnError, DECODE_BYTES_PER_TOKEN,
    MAX_DECODE_BYTES, MAX_DECODE_TOKENS,
};
pub use host::{
    command_status, host_port, local_command, project_path, workspace_root, xdg_path, HostLsp,
};
pub use strop_lsp::port::LspHostPort;
