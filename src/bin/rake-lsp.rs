use rake::{
    SCENE_KEYWORDS, SourceToken, SourceTokenKind, SymbolOccurrence, analyze_symbols, array_method_descriptions,
    builtin_block_descriptions, builtin_event_descriptions, compile_source, conversion_descriptions, parse_scene,
    Runtime, SceneMonitorCandidate, compile_scene_source, scene_monitor_candidates, scene_monitor_property_descriptions,
    scene_property_descriptions, scene_source_tokens, source_tokens, text_function_descriptions,
};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

// LSP features share document and protocol types while remaining organized by responsibility.
include!("rake_lsp/protocol.rs");
include!("rake_lsp/diagnostics.rs");
include!("rake_lsp/document_positions.rs");
include!("rake_lsp/completion_context.rs");
include!("rake_lsp/completion_resolution.rs");
include!("rake_lsp/completion_items.rs");
include!("rake_lsp/completion.rs");
include!("rake_lsp/semantic_tokens.rs");
include!("rake_lsp/navigation.rs");
include!("rake_lsp/scene.rs");
include!("rake_lsp/modules.rs");
include!("rake_lsp/server.rs");
include!("rake_lsp/tests.rs");
