//! LLM Panel's engine: everything that doesn't draw. Settings and chats, streaming from the model,
//! the model server, the coding agent (jcode, the approval gate, guard, Plan mode, Review), MCP,
//! memory and search, setup, the daemon's headless core, and the platform layer (all OS code).
//!
//! Two apps use it: the egui app (`src/main.rs` and the modules it lists) and the Qt Quick app
//! (`qt/`). The sources live in `src/` beside the egui app's; this file says which are the engine's.
//! An engine module never draws and never names a UI toolkit: it tells a window that something
//! changed through a `repaint::Repaint`.

pub mod agent;
pub mod agent_use;
pub mod api;
pub mod apps;
pub mod old_artifacts;
pub mod artifact_apps;
pub mod app_net;
pub mod code_models;
pub mod code_state;
pub mod transcript;
pub mod core;
pub mod daemon;
pub mod dsh;
pub mod effort;
pub mod glimmer;
pub mod guard;
pub mod jcode;
pub mod keys;
pub mod links;
pub mod mcp;
pub mod md_parse;
pub mod memory;
pub mod pictures;
pub mod plan;
pub mod platform;
pub mod programs;
pub mod proto;
pub mod repaint;
pub mod review;
pub mod search;
pub mod server;
pub mod setup;
pub mod share;
pub mod shot;
pub mod store;
pub mod term_core;
pub mod vendor;
pub mod web_search;
