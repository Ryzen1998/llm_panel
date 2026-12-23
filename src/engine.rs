//! LocalLM's engine: everything that doesn't draw. Settings and chats, streaming from the model,
//! the model server, the coding agent (DeepSeek Harness, the approval gate, guard, Plan mode, Review), MCP,
//! memory and search, setup, the daemon's headless core, and the platform layer (all OS code).
//!
//! The window (`qt/`) and the command (`cli/`: the daemon and the terminal UI) use it. Its sources are
//! in `src/`; this file says which modules it has.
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
