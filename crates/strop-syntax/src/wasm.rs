//! Static-musl pure-Rust sandboxed WebAssembly grammar host (`#1182`,
//! `docs/specs/wasm-grammars.md`, invariant `WASM-1`).
//!
//! Zero `dlopen`, zero C++, zero OpenSSL, zero WASI/host I/O imports, capped
//! at `16 MiB` linear memory and deterministic per-parse instruction fuel.
//! Degrades cleanly to plain text on any trap or fuel exhaustion.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use wasmi::{
    Caller, Config, Engine, Error as WasmiError, ExternType, Linker, Module, Store, StoreLimits,
    StoreLimitsBuilder, TrapCode, TypedFunc,
};

use crate::spans::Emphasis;
use crate::{Class, Span};

/// Maximum guest linear memory (16 MiB = 256 WebAssembly 64 KiB pages, `WASM-1`).
pub const WASM_MEMORY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
const WASM_PAGE_BYTES: usize = 64 * 1024;
const WASM_MAX_PAGES: u64 = (WASM_MEMORY_LIMIT_BYTES / WASM_PAGE_BYTES) as u64;

/// Default deterministic per-parse instruction fuel budget (`WASM-1`).
pub const WASM_PARSE_FUEL_LIMIT: u64 = 2_000_000;

/// Maximum highlight spans a single Wasm highlight pass may emit.
pub const MAX_WASM_SPANS: usize = 131_072;

/// Pure-Rust Wasm grammar host error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasmGrammarError {
    /// Bytes failed WebAssembly binary validation or compilation.
    InvalidModule(String),
    /// Module imported a forbidden host or WASI symbol (zero ambient authority).
    ForbiddenImport { module: String, name: String },
    /// Module declared or attempted to allocate linear memory beyond `16 MiB`.
    MemoryLimitExceeded { requested_bytes: usize },
    /// Module is missing required `memory` or `strop_highlight(i32) -> i32` export.
    MissingExport(&'static str),
    /// Guest execution exhausted its deterministic fuel budget (e.g. infinite loop).
    OutOfFuel,
    /// Guest trapped during execution (e.g. `unreachable`, out-of-bounds memory access).
    Trap(String),
    /// Guest highlight entrypoint returned a non-zero error code.
    GuestError(u32),
}

impl std::fmt::Display for WasmGrammarError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidModule(msg) => write!(f, "invalid wasm grammar module: {msg}"),
            Self::ForbiddenImport { module, name } => {
                write!(f, "forbidden wasm import {module}::{name} (zero WASI/host authority)")
            }
            Self::MemoryLimitExceeded { requested_bytes } => write!(
                f,
                "wasm grammar memory limit exceeded: requested {requested_bytes} bytes (max {WASM_MEMORY_LIMIT_BYTES})"
            ),
            Self::MissingExport(name) => write!(f, "wasm grammar missing required export `{name}`"),
            Self::OutOfFuel => write!(f, "wasm grammar exhausted per-parse fuel budget"),
            Self::Trap(msg) => write!(f, "wasm grammar trapped: {msg}"),
            Self::GuestError(code) => write!(f, "wasm grammar returned error code {code}"),
        }
    }
}

impl std::error::Error for WasmGrammarError {}

/// Expected XDG/config paths for a user-installed Wasm grammar (`#1182`).
/// Pure path construction — performs zero filesystem I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WasmGrammarPaths {
    pub grammar: PathBuf,
    pub highlights_query: PathBuf,
    pub textobjects_query: PathBuf,
    pub indents_query: PathBuf,
}

/// Raw bytes and optional `.scm` query texts for one user-supplied Wasm grammar.
#[derive(Debug, Clone)]
pub struct WasmGrammarSpec {
    pub language: String,
    pub wasm_bytes: Vec<u8>,
    pub highlights_query: Option<String>,
    pub textobjects_query: Option<String>,
    pub indents_query: Option<String>,
}

struct HostState {
    source: Arc<[u8]>,
    spans: Vec<Span>,
    limits: StoreLimits,
}

/// Compiled, sandboxed WebAssembly syntax grammar ready for bounded highlighting.
#[derive(Clone)]
pub struct WasmGrammarHost {
    engine: Engine,
    module: Module,
    fuel_limit: u64,
    highlights_query: Option<Arc<str>>,
    textobjects_query: Option<Arc<str>>,
    indents_query: Option<Arc<str>>,
}

impl std::fmt::Debug for WasmGrammarHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WasmGrammarHost")
            .field("fuel_limit", &self.fuel_limit)
            .field("has_highlights_query", &self.highlights_query.is_some())
            .finish()
    }
}

impl WasmGrammarHost {
    /// Expected `~/.config/strop/grammars/<lang>.wasm` and query paths under `config_dir`.
    pub fn expected_paths(config_dir: &Path, lang: &str) -> WasmGrammarPaths {
        let queries = config_dir.join("queries").join(lang);
        WasmGrammarPaths {
            grammar: config_dir.join("grammars").join(format!("{lang}.wasm")),
            highlights_query: queries.join("highlights.scm"),
            textobjects_query: queries.join("textobjects.scm"),
            indents_query: queries.join("indents.scm"),
        }
    }

    /// Compile and statically verify a Wasm grammar module with default fuel (`WASM_PARSE_FUEL_LIMIT`).
    pub fn compile(wasm_bytes: &[u8]) -> Result<Self, WasmGrammarError> {
        Self::compile_with_fuel(wasm_bytes, WASM_PARSE_FUEL_LIMIT)
    }

    /// Compile a [`WasmGrammarSpec`] (bytes + optional `.scm` queries).
    pub fn from_spec(spec: &WasmGrammarSpec) -> Result<Self, WasmGrammarError> {
        let mut host = Self::compile(&spec.wasm_bytes)?;
        host.highlights_query = spec.highlights_query.as_deref().map(Arc::from);
        host.textobjects_query = spec.textobjects_query.as_deref().map(Arc::from);
        host.indents_query = spec.indents_query.as_deref().map(Arc::from);
        Ok(host)
    }

    /// Compile and statically verify a Wasm grammar module with an explicit fuel bound.
    pub fn compile_with_fuel(wasm_bytes: &[u8], fuel_limit: u64) -> Result<Self, WasmGrammarError> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm_bytes)
            .map_err(|e| WasmGrammarError::InvalidModule(e.to_string()))?;

        // Zero ambient authority: refuse ANY import outside the pure `strop` buffer ABI.
        for import in module.imports() {
            let allowed = import.module() == "strop"
                && matches!(import.name(), "source_len" | "read_source" | "emit_span");
            if !allowed {
                return Err(WasmGrammarError::ForbiddenImport {
                    module: import.module().to_owned(),
                    name: import.name().to_owned(),
                });
            }
        }

        // Statically verify required exports and upfront initial memory cap (`<= 16 MiB`).
        let mut has_memory = false;
        let mut has_highlight = false;
        for export in module.exports() {
            match (export.name(), export.ty()) {
                ("memory", ExternType::Memory(mem_ty)) => {
                    has_memory = true;
                    let initial_pages = mem_ty.minimum();
                    if initial_pages > WASM_MAX_PAGES {
                        return Err(WasmGrammarError::MemoryLimitExceeded {
                            requested_bytes: (initial_pages as usize)
                                .saturating_mul(WASM_PAGE_BYTES),
                        });
                    }
                }
                ("strop_highlight", ExternType::Func(_)) => {
                    has_highlight = true;
                }
                _ => {}
            }
        }
        if !has_memory {
            return Err(WasmGrammarError::MissingExport("memory"));
        }
        if !has_highlight {
            return Err(WasmGrammarError::MissingExport("strop_highlight"));
        }

        Ok(Self {
            engine,
            module,
            fuel_limit,
            highlights_query: None,
            textobjects_query: None,
            indents_query: None,
        })
    }

    pub fn highlights_query(&self) -> Option<&str> {
        self.highlights_query.as_deref()
    }

    pub fn textobjects_query(&self) -> Option<&str> {
        self.textobjects_query.as_deref()
    }

    pub fn indents_query(&self) -> Option<&str> {
        self.indents_query.as_deref()
    }

    /// Execute one bounded highlight pass over `source`.
    /// Enforces `16 MiB` linear memory cap and deterministic fuel budget (`WASM-1`).
    pub fn highlight(&self, source: &str) -> Result<Vec<Span>, WasmGrammarError> {
        let limits = StoreLimitsBuilder::new()
            .memory_size(WASM_MEMORY_LIMIT_BYTES)
            .instances(1)
            .memories(1)
            .tables(1)
            .build();
        let state = HostState {
            source: Arc::from(source.as_bytes()),
            spans: Vec::new(),
            limits,
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limits);
        store
            .set_fuel(self.fuel_limit)
            .map_err(|e| WasmGrammarError::Trap(e.to_string()))?;

        let mut linker: Linker<HostState> = Linker::new(&self.engine);
        register_strop_imports(&mut linker)?;

        let instance = linker
            .instantiate_and_start(&mut store, &self.module)
            .map_err(classify_wasmi_error)?;

        let entry: TypedFunc<u32, u32> = instance
            .get_typed_func(&store, "strop_highlight")
            .map_err(|_| WasmGrammarError::MissingExport("strop_highlight"))?;

        let input_len = u32::try_from(source.len()).unwrap_or(u32::MAX);
        let status = entry
            .call(&mut store, input_len)
            .map_err(classify_wasmi_error)?;
        if status != 0 {
            return Err(WasmGrammarError::GuestError(status));
        }

        let mut spans: Vec<Span> = store
            .into_data()
            .spans
            .into_iter()
            .filter(|sp| source.is_char_boundary(sp.start) && source.is_char_boundary(sp.end))
            .collect();
        spans.sort_by_key(|sp| (sp.start, sp.end));
        Ok(spans)
    }

    /// Highlight `source`, degrading cleanly to plain text (`Vec::new()`) on
    /// any trap, out-of-fuel, or memory limit failure (`WASM-1`).
    pub fn highlight_or_plain(&self, source: &str) -> Vec<Span> {
        self.highlight(source).unwrap_or_default()
    }
}

fn register_strop_imports(linker: &mut Linker<HostState>) -> Result<(), WasmGrammarError> {
    linker
        .func_wrap(
            "strop",
            "source_len",
            |caller: Caller<'_, HostState>| -> u32 {
                u32::try_from(caller.data().source.len()).unwrap_or(u32::MAX)
            },
        )
        .map_err(|e| WasmGrammarError::InvalidModule(e.to_string()))?;
    linker
        .func_wrap(
            "strop",
            "read_source",
            |mut caller: Caller<'_, HostState>, src_offset: u32, dst_ptr: u32, len: u32| -> u32 {
                let Some(mem) = caller.get_export("memory").and_then(|e| e.into_memory()) else {
                    return 0;
                };
                let src_start = src_offset as usize;
                let req_len = len as usize;
                let total = caller.data().source.len();
                if src_start >= total || req_len == 0 {
                    return 0;
                }
                let copy_len = req_len.min(total - src_start);
                let chunk = caller.data().source[src_start..src_start + copy_len].to_vec();
                if mem.write(&mut caller, dst_ptr as usize, &chunk).is_err() {
                    return 0;
                }
                u32::try_from(copy_len).unwrap_or(u32::MAX)
            },
        )
        .map_err(|e| WasmGrammarError::InvalidModule(e.to_string()))?;
    linker
        .func_wrap(
            "strop",
            "emit_span",
            |mut caller: Caller<'_, HostState>, start: u32, end: u32, class_id: u32| {
                let data = caller.data_mut();
                if data.spans.len() >= MAX_WASM_SPANS {
                    return;
                }
                let (s, e) = (start as usize, end as usize);
                if s >= e || e > data.source.len() {
                    return;
                }
                if let Some(class) = class_from_id(class_id) {
                    data.spans.push(Span {
                        start: s,
                        end: e,
                        class,
                        emphasis: Emphasis::default(),
                    });
                }
            },
        )
        .map_err(|e| WasmGrammarError::InvalidModule(e.to_string()))?;
    Ok(())
}

/// Registry of compiled user-supplied Wasm grammars keyed by language name.
#[derive(Debug, Default, Clone)]
pub struct WasmGrammarRegistry {
    grammars: BTreeMap<String, WasmGrammarHost>,
}

impl WasmGrammarRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, spec: &WasmGrammarSpec) -> Result<(), WasmGrammarError> {
        let host = WasmGrammarHost::from_spec(spec)?;
        self.grammars.insert(spec.language.clone(), host);
        Ok(())
    }

    pub fn get(&self, language: &str) -> Option<&WasmGrammarHost> {
        self.grammars.get(language)
    }

    pub fn is_empty(&self) -> bool {
        self.grammars.is_empty()
    }

    pub fn len(&self) -> usize {
        self.grammars.len()
    }
}

fn classify_wasmi_error(error: WasmiError) -> WasmGrammarError {
    if let Some(code) = error.as_trap_code() {
        if code == TrapCode::OutOfFuel {
            return WasmGrammarError::OutOfFuel;
        }
        return WasmGrammarError::Trap(code.to_string());
    }
    let msg = error.to_string();
    if msg.contains("memory") && (msg.contains("limit") || msg.contains("maximum")) {
        return WasmGrammarError::MemoryLimitExceeded {
            requested_bytes: WASM_MEMORY_LIMIT_BYTES,
        };
    }
    WasmGrammarError::Trap(msg)
}

/// Stable ABI mapping from guest `u32` class IDs to [`Class`].
pub const fn class_from_id(id: u32) -> Option<Class> {
    match id {
        0 => Some(Class::Keyword),
        1 => Some(Class::Function),
        2 => Some(Class::FunctionDefinition),
        3 => Some(Class::Type),
        4 => Some(Class::TypeDefinition),
        5 => Some(Class::String),
        6 => Some(Class::Comment),
        7 => Some(Class::Number),
        8 => Some(Class::Operator),
        9 => Some(Class::Punctuation),
        10 => Some(Class::Constant),
        11 => Some(Class::Variable),
        12 => Some(Class::Attribute),
        13 => Some(Class::Heading),
        14 => Some(Class::Link),
        15 => Some(Class::Code),
        16 => Some(Class::Quote),
        17 => Some(Class::List),
        18 => Some(Class::Tag),
        _ => None,
    }
}
