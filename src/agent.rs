//! The coding agent behind the Code screen.
//!
//! The screen talks to an engine through two channels, the same worker-thread pattern as the chat
//! stream in `api.rs`: it sends [`Cmd`]s with [`Engine::send`] and drains [`Ev`]s with
//! [`Engine::poll`] once per frame. Both enums mirror jcode's harness API (protocol v1, crate
//! `jcode-harness-api`): same variant names, field names and serde tags (`req` / `ev`, snake_case).
//! A jcode client can therefore write a `Cmd` as the body of a client frame ([`client_frame`]) and
//! read a server frame straight into an `Ev` ([`server_frame`]). Fields jcode sends that the screen
//! doesn't use are ignored; event kinds it doesn't know become [`Ev::Unknown`].
//!
//! An engine is a [`Backend`] running on its own thread: [`crate::jcode::Client`] runs jcode, and
//! [`Mock`] is a scripted run for development and screenshots. [`backend`] picks one.
use crate::repaint::Repaint;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Protocol major version spoken by the jcode client (`v` in every frame).
pub const API_VERSION: u32 = 1;

// ======================================================================= protocol types

/// Answer to a [`Ev::PermissionRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow,
    /// Allow, and don't ask again in this session: for any edit, or for this exact command
    /// ([`AlwaysRule`]). Other tools can only be allowed once.
    AllowAlways,
    Deny,
}

/// Why a turn stopped abnormally (jcode's `TurnStopReason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Interrupted,
    Failure,
    Crash,
    ProviderGuardrail,
    LimitReached,
    #[serde(other)]
    Unknown,
}

/// Why the engine can't be used. Sent by a backend itself in [`Ev::EngineDown`]; never on jcode's wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownReason {
    /// The engine isn't on this machine.
    NotInstalled,
    /// Installed, but it couldn't be started or reached.
    Unreachable,
    /// It was running and went away.
    Exited,
}

/// A session as listed by the engine (a subset of jcode's `SessionInfo`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SessionInfo {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
    #[serde(default)]
    pub status: String,
    /// Last change, for newest-first ordering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at_ms: Option<i64>,
}

/// A picture sent with a user message, as jcode takes and gives it: its MIME type and its bytes in
/// plain base64, without a `data:` prefix.
pub type Image = (String, String);

/// One row of a stored transcript (jcode's `HistoryMessage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryMessage {
    /// `user`, `assistant`, `tool`; other roles (system rows) are skipped by the screen.
    pub role: String,
    /// The text; on `tool` rows, the tool's output.
    #[serde(default)]
    pub content: String,
    /// On `tool` rows: the call this output answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<HistoryTool>,
    /// On `user` rows: the pictures sent with the message. jcode lists them apart, after the rows;
    /// [`server_frame`] puts each on its row.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<Image>,
    /// On the agent's rows: the model that wrote it, by name, and who got what it read (`None`: this
    /// computer). From dsh's log its provider and id, until the backend puts the name there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<(String, Option<String>)>,
}

impl HistoryMessage {
    /// A row without pictures.
    pub fn new(role: &str, content: impl Into<String>, tool: Option<HistoryTool>) -> Self {
        HistoryMessage { role: role.into(), content: content.into(), tool, images: vec![], model: None }
    }

    /// A message the user sent: a `user` row, but not one that only labels a tool's picture. jcode
    /// stores those labels as `user` rows; LLM Panel's build of jcode keeps them out of `history`,
    /// but should a jcode list one, the pictures and rewind mustn't take it for the user's message.
    pub fn is_prompt(&self) -> bool {
        self.role == "user" && !self.content.trim_start().starts_with(TOOL_PICTURE_LABEL)
    }
}

/// How the `user` rows that label a tool's picture begin (jcode's `is_attached_image_label_text`).
const TOOL_PICTURE_LABEL: &str = "[Attached image associated with the preceding tool result:";

/// The code of the [`Ev::Error`] that answers a [`Cmd::Rewind`] the engine refused (jcode gives such
/// a refusal its catch-all code, `internal`). Not part of jcode's protocol.
pub const REWIND_REFUSED: &str = "rewind_refused";

/// The code of the [`Ev::Error`] for a message the engine didn't take: its words go back to the
/// composer. Not part of jcode's protocol.
pub const NOT_SENT: &str = "not_sent";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryTool {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub input: Value,
    /// A command that went on running after its step ended (a background job of DeepSeek
    /// Harness's), as it stands in the history. jcode has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
}

/// A step's command that went on running after the step ended (dsh moved it to the background):
/// its row in the Running list and, once it ended, how and after how long. Only from the dsh
/// engine.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Background {
    /// The Running list's row (`dsh::procs::Row::id`). A command that ends within a second
    /// and listens on no port never gets a row.
    pub row_id: String,
    /// `running`; then, as the row's status, `exited`, `stopped` (Stop, or the agent's own
    /// kill) or `failed` (it never ran).
    pub status: String,
    /// For `exited`: the exit code, when dsh knows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Once it ended: how long it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ran_ms: Option<u64>,
    /// The step's line: "in background", "exited with code 3 after 4s", "exited after 2m 05s",
    /// "stopped after 12s", "failed", [`ENDED_WITH_AGENT`].
    pub text: String,
}

/// The line of a step whose command was in the background when the coding agent stopped (its
/// commands end with it): status `stopped`.
pub const ENDED_WITH_AGENT: &str = "stopped with the agent";

impl Background {
    /// Still running, as the step last heard.
    pub fn running(&self) -> bool {
        self.status == "running"
    }

    /// The agent stopped: the command did too.
    pub fn end_with_agent(&mut self) {
        if self.running() {
            self.status = "stopped".into();
            self.text = ENDED_WITH_AGENT.into();
        }
    }
}

/// The agent's plan (the part of jcode's `TodoSnapshot` the screen shows).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TodoSnapshot {
    #[serde(default)]
    pub todos: Vec<TodoItem>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TodoItem {
    #[serde(default)]
    pub content: String,
    /// `pending`, `in_progress`, `completed` or `cancelled`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub id: String,
}

/// Tools that change files. One "Always allow" covers all of them.
pub const EDIT_TOOLS: [&str; 5] = ["edit", "write", "apply_patch", "patch", "multiedit"];

/// A standing "Always allow" answer for one session. Never broader than what the user said yes
/// to: every edit, one exact command, or one tool of one MCP server. Kept by the engine, not by
/// jcode.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlwaysRule {
    /// Every edit, write and patch.
    Edits,
    /// This command, character for character.
    Command { command: String },
    /// One tool of one MCP server, by its jcode name (`mcp__<server>__<tool>`).
    McpTool { tool: String },
}

/// The MCP tool a call of jcode's `mcp` tool (action `call`) or `mcp_call` runs, by its jcode
/// name; `None` for any other call.
pub fn mcp_call_target(tool: &str, input: &Value) -> Option<String> {
    let calls = (tool == "mcp" && input["action"].as_str() == Some("call")) || tool == "mcp_call";
    let (server, name) = (input["server"].as_str()?, input["tool"].as_str()?);
    calls.then(|| crate::mcp::dispatch_name(server, crate::mcp::call_tool(server, name)))
}

impl AlwaysRule {
    /// The rule "Always allow" adds for this call; `None` if the call can only be allowed once.
    pub fn for_call(tool: &str, input: &Value) -> Option<AlwaysRule> {
        if EDIT_TOOLS.contains(&tool) {
            Some(AlwaysRule::Edits)
        } else if tool == "bash" {
            input["command"].as_str().filter(|c| !c.trim().is_empty()).map(|c| AlwaysRule::Command { command: c.to_string() })
        } else if tool.starts_with("mcp__") {
            Some(AlwaysRule::McpTool { tool: tool.to_string() })
        } else {
            mcp_call_target(tool, input).map(|tool| AlwaysRule::McpTool { tool })
        }
    }

    /// The rule lets this call run without asking.
    pub fn covers(&self, tool: &str, input: &Value) -> bool {
        match self {
            AlwaysRule::Edits => EDIT_TOOLS.contains(&tool),
            AlwaysRule::Command { command } => tool == "bash" && input["command"].as_str() == Some(command.as_str()),
            AlwaysRule::McpTool { tool: t } => tool == t || mcp_call_target(tool, input).as_deref() == Some(t.as_str()),
        }
    }
}

/// How much the agent may do without asking. The screen keeps one per project and tells the
/// engine per session; the engine's gate applies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    /// Every edit and command waits for the user's yes, "Always allow" rules aside.
    #[default]
    Ask,
    /// Edits and commands run without asking; the user reviews the changed files afterwards.
    Review,
    /// Nothing asks, except the few calls [`crate::guard::still_asks`] lists.
    Turbo,
    /// Read-only: the agent explores, asks the user what it needs to know and presents a plan;
    /// nothing that changes files runs until the user approves it (and picks a mode to build in).
    Plan,
}

impl ApprovalMode {
    pub const ALL: [ApprovalMode; 4] = [ApprovalMode::Ask, ApprovalMode::Review, ApprovalMode::Turbo, ApprovalMode::Plan];
    /// The modes an approved plan can be built in.
    pub const BUILD: [ApprovalMode; 3] = [ApprovalMode::Ask, ApprovalMode::Review, ApprovalMode::Turbo];

    /// As kept in the settings.
    pub fn key(self) -> &'static str {
        match self {
            ApprovalMode::Ask => "ask",
            ApprovalMode::Review => "review",
            ApprovalMode::Turbo => "turbo",
            ApprovalMode::Plan => "plan",
        }
    }

    /// From the settings: anything unknown is Ask.
    pub fn from_key(s: &str) -> ApprovalMode {
        ApprovalMode::ALL.into_iter().find(|m| m.key() == s).unwrap_or_default()
    }
}

/// What the screen takes from jcode's `context` runtime command (the session's messages as the
/// model sees them).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionContext {
    /// Context in use after the last model call (its prompt plus its reply), if there was one.
    pub used: Option<u64>,
    /// `used` is an estimate: the session was compacted since the last reply.
    pub estimated: bool,
    /// Tool calls that never got a result: the turn was stopped, or jcode closed, while they ran.
    /// jcode's history leaves them out until the next message gives them a stand-in result.
    pub unfinished: Vec<HistoryTool>,
}

/// Reads the `data` of a `context` runtime command result.
pub fn read_context(data: &Value) -> SessionContext {
    let msgs = data["messages"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let used = msgs.iter().rev().find_map(|m| {
        let u = &m["token_usage"];
        let prompt = u["prompt_tokens"].as_u64().or_else(|| u["input_tokens"].as_u64())?;
        Some(prompt + u["output_tokens"].as_u64().unwrap_or(0))
    });
    let blocks = |role: &'static str| msgs.iter().filter(move |m| m["role"] == role).flat_map(|m| m["content"].as_array().into_iter().flatten());
    let answered: HashSet<&str> = blocks("user").filter(|b| b["type"] == "tool_result").filter_map(|b| b["tool_use_id"].as_str()).collect();
    let unfinished = blocks("assistant")
        .filter(|b| b["type"] == "tool_use")
        .filter_map(|b| {
            let id = b["id"].as_str().filter(|id| !answered.contains(id))?;
            Some(HistoryTool { id: id.to_string(), name: b["name"].as_str().unwrap_or_default().to_string(), input: b["input"].clone(), background: None })
        })
        .collect();
    SessionContext { used, estimated: data["estimated"] == true, unfinished }
}

/// A tool the model is offered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolInfo {
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// Commands from the screen to the engine: jcode's `ApiRequest`, the part the screen uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum Cmd {
    /// Reply: [`Ev::Sessions`].
    ListSessions {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
    },
    /// Create a session in `working_dir` and attach to it. Reply: [`Ev::Attached`].
    CreateSession {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        working_dir: Option<String>,
    },
    /// Attach to an existing session and subscribe to its events. Reply: [`Ev::Attached`].
    AttachSession { session_id: String },
    DetachSession { session_id: String },
    /// Reply: [`Ev::History`].
    GetHistory { session_id: String },
    /// Start a turn with a user message.
    SendMessage {
        session_id: String,
        content: String,
        /// Pictures for the model, sent with the text.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<Image>,
    },
    /// Stop the turn in flight.
    Cancel { session_id: String },
    /// Steer a running turn: the agent reads `content` at its next safe point, without stopping.
    SoftInterrupt {
        session_id: String,
        content: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<Image>,
        #[serde(default)]
        urgent: bool,
    },
    PermissionResponse { session_id: String, request_id: String, decision: PermissionDecision },
    /// Summarize the transcript to free context. Reply: [`Ev::Compacted`].
    Compact { session_id: String },
    /// Cut the transcript back to its first `message_index` messages, counting only `user` and
    /// `assistant` rows of the history. One at least: jcode refuses 0, so it can't take back a
    /// session's first message (the error's code is then [`REWIND_REFUSED`]).
    Rewind { session_id: String, message_index: usize },
    /// Restore what the last `Rewind` removed.
    RewindUndo { session_id: String },
    /// The Think level: `none`, `low`, `high` or `max` (`effort::Effort::api`). Mid-session it costs one KV-cache miss.
    SetReasoningEffort { session_id: String, effort: String },
    /// Keep the session within this many tokens. Reply: `context_cap_changed`.
    SetContextCap { session_id: String, max_context_tokens: Option<usize> },
    /// Reply: [`Ev::TodoState`].
    GetTodoState { session_id: String },
    /// One of jcode's runtime commands. The screen asks only for `context`, and the jcode client
    /// sends no other. Reply: [`Ev::RuntimeCommandResult`].
    RuntimeCommand {
        session_id: String,
        command: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
    },
    /// Drop one of the session's "Always allow" rules. Not part of jcode's protocol: the engine
    /// keeps the rules itself. Reply: [`Ev::AlwaysRules`].
    RevokeRule { session_id: String, rule: AlwaysRule },
    /// How much runs without asking, from the session's next tool call on. Not part of jcode's
    /// protocol: the engine's gate applies it. No reply.
    SetApprovalMode { session_id: String, mode: ApprovalMode },
    /// The tools the session's model is offered. Reply: [`Ev::Tools`].
    ListTools { session_id: String },
    /// The user's answer to [`Ev::Question`]: the text the agent gets as the tool's result. Not
    /// part of jcode's protocol: the engine hands it to LLM Panel's own MCP server. No reply.
    AnswerQuestion { session_id: String, request_id: String, answer: String },
    /// Which model Plan and Build use, by profile id, from the next model call on. None only fits an
    /// engine with a single model: with more, nothing is sent until it's told. `chosen`: the user
    /// picked it on the Code screen (else it follows from the settings). Only the dsh engine takes
    /// it. No reply.
    SetModels {
        plan: Option<String>,
        build: Option<String>,
        #[serde(default)]
        chosen: bool,
    },
    /// The MCP servers' list or the project changed: the engine gives its sessions the servers that are
    /// on for the project `working_dir`. Only the dsh engine takes it (jcode's are fixed when a session
    /// starts). No reply but [`Ev::McpReady`] once they have started.
    SetServers { working_dir: String },
    /// The answer to [`Ev::SnapshotNeeded`] with the same `n`: the files are noted (`ok`), so what
    /// waited may run; else it's refused. Only for the dsh engine. No reply.
    SnapshotTaken { session_id: String, n: u64, ok: bool },
}

/// Events from the engine to the screen: jcode's `ApiEvent`, the part the screen uses, plus
/// [`Ev::EngineDown`], which only a backend itself sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Ev {
    // ---- connection
    /// The engine is up and takes commands (jcode: the reply to `hello`).
    HelloOk {
        #[serde(default)]
        version: u32,
        /// e.g. `jcode/0.55.1`, or `mock/1` for the scripted engine.
        server: String,
        #[serde(default)]
        capabilities: Vec<String>,
    },
    /// The engine can't be used. Not part of jcode's protocol.
    EngineDown { reason: DownReason, message: String },
    /// Which jcode runs: LLM Panel's build can leave a project's own MCP files alone. Not part of
    /// jcode's protocol: the jcode client sends it once jcode has started.
    JcodeBuild { project_switch: bool },

    // ---- replies
    Ok,
    Error {
        #[serde(default)]
        code: String,
        message: String,
    },
    Sessions { sessions: Vec<SessionInfo> },
    Attached { session: SessionInfo },
    History {
        session_id: String,
        #[serde(default)]
        messages: Vec<HistoryMessage>,
    },
    /// Compaction was scheduled or refused; `message` says which.
    Compacted { session_id: String, message: String },
    SessionRenamed {
        session_id: String,
        #[serde(default)]
        title: Option<String>,
        display_title: String,
    },
    /// What a model did while the models changed, for the transcript (a summary made for the next
    /// one). Only from the dsh engine.
    ModelNote { session_id: String, text: String },
    ModelInfo {
        session_id: String,
        #[serde(default)]
        provider: Option<String>,
        #[serde(default)]
        model: Option<String>,
        /// e.g. `high`, or `none` with Think off.
        #[serde(default)]
        reasoning_effort: Option<String>,
    },
    /// The agent's plan, in reply to `get_todo_state` (sent after each `todo` call).
    TodoState {
        session_id: String,
        #[serde(default)]
        state: TodoSnapshot,
    },
    /// The session's context cap changed.
    ContextCapChanged {
        session_id: String,
        #[serde(default)]
        max_context_tokens: Option<usize>,
        effective_budget: usize,
    },
    /// Reply to `runtime_command`; what `data` holds depends on the command.
    RuntimeCommandResult {
        session_id: String,
        command: String,
        #[serde(default)]
        data: Value,
        #[serde(default)]
        message: String,
    },
    /// The session's "Always allow" rules: when it's attached, and after each change. Not part of
    /// jcode's protocol.
    AlwaysRules { session_id: String, rules: Vec<AlwaysRule> },

    // ---- streaming
    TextDelta {
        session_id: String,
        text: String,
        #[serde(default)]
        message_id: Option<String>,
    },
    TextDone {
        session_id: String,
        #[serde(default)]
        message_id: Option<String>,
    },
    /// Replace the streamed text of a message (empty retracts it).
    TextReplace {
        session_id: String,
        text: String,
        #[serde(default)]
        message_id: Option<String>,
    },
    ReasoningDelta { session_id: String, text: String },
    ReasoningDone {
        session_id: String,
        #[serde(default)]
        duration_secs: Option<f64>,
    },
    /// A call whose complete input is known (jcode sends this for client-executed tools).
    ToolCall { session_id: String, call_id: String, name: String, input: Value },
    /// A tool call began; its input follows as `tool_input_delta`s.
    ToolStart { session_id: String, call_id: String, name: String },
    /// A piece of the call's JSON input. An empty `call_id` means the most recently started call.
    ToolInputDelta {
        session_id: String,
        #[serde(default)]
        call_id: String,
        delta: String,
    },
    /// The tool started running.
    ToolExec { session_id: String, call_id: String, name: String },
    /// A piece of the tool's output, in order. The full output is these deltas followed by
    /// `tool_done.output`.
    ToolOutputDelta { session_id: String, call_id: String, delta: String },
    ToolDone {
        session_id: String,
        call_id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        output: String,
        #[serde(default)]
        error: Option<String>,
    },
    /// A step's command went on running after the step ended, or (sent again) that command
    /// ended. Only from the dsh engine; may come in a later turn than the step.
    ToolBackground { session_id: String, call_id: String, background: Background },
    /// Review mode: something that may change files is about to run, and the screen hasn't said that
    /// the files are noted since the last turn's end (a turn the engine started by itself, a subagent
    /// that goes on after the turn). It waits for [`Cmd::SnapshotTaken`]. Only from the dsh engine.
    SnapshotNeeded { session_id: String, n: u64 },
    /// The turn about to end leaves a subagent at work, and it may change files still: Review goes on
    /// with the turn's snapshot. Before the turn's [`Ev::TurnDone`]. Only from the dsh engine.
    HelpersWork { session_id: String },
    /// The agent wants to run something that needs the user's yes.
    PermissionRequest {
        session_id: String,
        request_id: String,
        tool_name: String,
        description: String,
        /// The tool call this is about. Not in jcode's event; a client that knows it should set it.
        /// Without it the screen picks the newest unfinished call to `tool_name`.
        #[serde(default)]
        call_id: Option<String>,
        /// The call's complete input, as it will run (ours: what jcode's gate hook was given).
        #[serde(default)]
        input: Option<Value>,
        /// Why it asks although the session's mode lets calls run (Review and Turbo), read after
        /// "because". Such a call can't be allowed for good. Not in jcode's event.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// Usage of the latest model call (not a running total).
    /// About how much of the context is used, until the next reply's [`Ev::TokenUsage`] says: a
    /// compaction made it smaller (dsh only).
    ContextEstimate { session_id: String, tokens: u64 },
    TokenUsage {
        session_id: String,
        #[serde(alias = "input_tokens")]
        input: u64,
        #[serde(alias = "output_tokens")]
        output: u64,
        /// Full prompt size, when the engine knows it.
        #[serde(default)]
        prompt_tokens: Option<u64>,
        /// The part of the prompt read from the server's cache.
        #[serde(default)]
        cache_read_input: Option<u64>,
        /// The context budget for this session, when the engine knows it.
        #[serde(default)]
        effective_budget: Option<usize>,
    },
    /// An abnormal stop; precedes `turn_done`.
    TurnStopped {
        session_id: String,
        reason: StopReason,
        #[serde(default)]
        message: String,
    },
    /// The turn is over and the agent is idle.
    TurnDone {
        session_id: String,
        #[serde(default)]
        success: Option<bool>,
        #[serde(default)]
        stop_reason: Option<StopReason>,
    },
    /// Steering messages reached the model.
    SoftInterruptInjected {
        session_id: String,
        #[serde(default)]
        content: Option<String>,
        #[serde(default)]
        point: String,
    },
    MessageAccepted { session_id: String },
    /// e.g. `idle`, `generating`, `tool_running`.
    SessionStatus { session_id: String, status: String },
    /// Model request progress, e.g. `waiting for response`.
    ConnectionPhase { session_id: String, phase: String },
    /// The session's MCP servers have started, or failed to.
    McpReady {
        session_id: String,
        #[serde(default)]
        tool_count: usize,
        #[serde(default)]
        failed_servers: Vec<String>,
    },
    /// The tools the session's model is offered (reply to [`Cmd::ListTools`]).
    Tools {
        session_id: String,
        #[serde(default)]
        tools: Vec<ToolInfo>,
    },
    /// The agent asks the user something through LLM Panel's own tools (`ask_user`, or
    /// `present_plan` with a plan to approve), and waits. Answered with [`Cmd::AnswerQuestion`]; a
    /// stopped or finished turn takes it away. Not part of jcode's protocol: the engine's MCP
    /// server sends it.
    Question {
        session_id: String,
        request_id: String,
        /// The tool call it is (the step the card goes on), when known.
        #[serde(default)]
        call_id: Option<String>,
        kind: QuestionKind,
        /// The question, or the plan (Markdown).
        text: String,
        /// Answers to pick from (questions only; the user can always type their own).
        #[serde(default)]
        options: Vec<String>,
    },
    /// Anything else jcode sends.
    #[serde(other)]
    Unknown,
}

/// What [`Ev::Question`] asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// An answer to a question (`ask_user`).
    Ask,
    /// A yes to a plan, or what to change in it (`present_plan`).
    Plan,
}

impl Ev {
    /// The session a streaming event belongs to.
    pub fn session(&self) -> Option<&str> {
        use Ev::*;
        Some(match self {
            History { session_id, .. }
            | Compacted { session_id, .. }
            | SessionRenamed { session_id, .. }
            | ModelInfo { session_id, .. }
            | ModelNote { session_id, .. }
            | TodoState { session_id, .. }
            | ContextCapChanged { session_id, .. }
            | RuntimeCommandResult { session_id, .. }
            | AlwaysRules { session_id, .. }
            | TextDelta { session_id, .. }
            | TextDone { session_id, .. }
            | TextReplace { session_id, .. }
            | ReasoningDelta { session_id, .. }
            | ReasoningDone { session_id, .. }
            | ToolCall { session_id, .. }
            | ToolStart { session_id, .. }
            | ToolInputDelta { session_id, .. }
            | ToolExec { session_id, .. }
            | ToolOutputDelta { session_id, .. }
            | ToolDone { session_id, .. }
            | ToolBackground { session_id, .. }
            | SnapshotNeeded { session_id, .. }
            | HelpersWork { session_id }
            | PermissionRequest { session_id, .. }
            | TokenUsage { session_id, .. }
            | ContextEstimate { session_id, .. }
            | TurnStopped { session_id, .. }
            | TurnDone { session_id, .. }
            | SoftInterruptInjected { session_id, .. }
            | MessageAccepted { session_id }
            | SessionStatus { session_id, .. }
            | ConnectionPhase { session_id, .. }
            | McpReady { session_id, .. }
            | Tools { session_id, .. }
            | Question { session_id, .. } => session_id,
            Attached { session } => &session.session_id,
            _ => return None,
        })
    }

    /// The same, to change (a backend that shows the screen one session for another).
    pub fn session_mut(&mut self) -> Option<&mut String> {
        use Ev::*;
        Some(match self {
            History { session_id, .. }
            | Compacted { session_id, .. }
            | SessionRenamed { session_id, .. }
            | ModelInfo { session_id, .. }
            | TodoState { session_id, .. }
            | ContextCapChanged { session_id, .. }
            | RuntimeCommandResult { session_id, .. }
            | AlwaysRules { session_id, .. }
            | TextDelta { session_id, .. }
            | TextDone { session_id, .. }
            | TextReplace { session_id, .. }
            | ReasoningDelta { session_id, .. }
            | ReasoningDone { session_id, .. }
            | ToolCall { session_id, .. }
            | ToolStart { session_id, .. }
            | ToolInputDelta { session_id, .. }
            | ToolExec { session_id, .. }
            | ToolOutputDelta { session_id, .. }
            | ToolDone { session_id, .. }
            | ToolBackground { session_id, .. }
            | SnapshotNeeded { session_id, .. }
            | HelpersWork { session_id }
            | PermissionRequest { session_id, .. }
            | TokenUsage { session_id, .. }
            | ContextEstimate { session_id, .. }
            | TurnStopped { session_id, .. }
            | TurnDone { session_id, .. }
            | SoftInterruptInjected { session_id, .. }
            | MessageAccepted { session_id }
            | SessionStatus { session_id, .. }
            | ConnectionPhase { session_id, .. }
            | McpReady { session_id, .. }
            | Tools { session_id, .. }
            | Question { session_id, .. } => session_id,
            Attached { session } => &mut session.session_id,
            _ => return None,
        })
    }
}

impl Cmd {
    /// The session a command is for, to change (a backend that shows the screen one session for
    /// another).
    pub fn session_mut(&mut self) -> Option<&mut String> {
        use Cmd::*;
        Some(match self {
            AttachSession { session_id }
            | DetachSession { session_id }
            | GetHistory { session_id }
            | SendMessage { session_id, .. }
            | Cancel { session_id }
            | SoftInterrupt { session_id, .. }
            | PermissionResponse { session_id, .. }
            | Compact { session_id }
            | Rewind { session_id, .. }
            | RewindUndo { session_id }
            | SetReasoningEffort { session_id, .. }
            | SetContextCap { session_id, .. }
            | GetTodoState { session_id }
            | RuntimeCommand { session_id, .. }
            | RevokeRule { session_id, .. }
            | SetApprovalMode { session_id, .. }
            | SnapshotTaken { session_id, .. }
            | ListTools { session_id }
            | AnswerQuestion { session_id, .. } => session_id,
            ListSessions { .. } | CreateSession { .. } | SetModels { .. } | SetServers { .. } => return None,
        })
    }
}

// ======================================================================= wire helpers (jcode)

/// The first frame on a connection: version negotiation.
pub fn hello_frame() -> String {
    json!({
        "v": API_VERSION, "id": 0, "req": "hello",
        "min_version": API_VERSION, "max_version": API_VERSION,
        "client": format!("llm-panel/{}", env!("CARGO_PKG_VERSION")),
        "supports_tool_output_delta": true,
    })
    .to_string()
}

/// One client frame, `{"v":1,"id":<id>,"req":…}`, without the trailing newline.
pub fn client_frame(id: u64, cmd: &Cmd) -> String {
    let mut v = serde_json::to_value(cmd).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.insert("v".into(), json!(API_VERSION));
        m.insert("id".into(), json!(id));
    }
    v.to_string()
}

/// One server frame: the request it replies to (if any) and its event.
pub fn server_frame(line: &str) -> Result<(Option<u64>, Ev), String> {
    let mut v: Value = serde_json::from_str(line).map_err(|e| format!("bad frame: {e}"))?;
    let reply_to = v.get("reply_to").and_then(Value::as_u64);
    let images = if v["ev"] == "history" { v.get_mut("images").map(Value::take) } else { None };
    let mut ev = serde_json::from_value(v).map_err(|e| format!("bad event: {e}"))?;
    if let (Ev::History { messages, .. }, Some(images)) = (&mut ev, images) {
        place_images(messages, &images);
    }
    Ok((reply_to, ev))
}

/// Puts the pictures of a `history` reply on the user rows that carried them. jcode lists them after
/// the rows, each anchored to a user prompt by its number among the user rows (rows that only label
/// a tool's picture don't count). Pictures of tool results are left out: the screen shows only what
/// the user sent.
fn place_images(messages: &mut [HistoryMessage], images: &Value) {
    let prompts: Vec<usize> = messages.iter().enumerate().filter(|(_, m)| m.is_prompt()).map(|(i, _)| i).collect();
    for img in images.as_array().map(Vec::as_slice).unwrap_or(&[]) {
        if img["source"]["kind"] != "user_input" || img["anchor"]["kind"] != "user_prompt" {
            continue;
        }
        let (Some(n), Some(mime), Some(data)) = (img["anchor"]["ordinal"].as_u64(), img["media_type"].as_str(), img["data"].as_str()) else { continue };
        if let Some(&i) = prompts.get(n as usize).filter(|_| mime.starts_with("image/")) {
            messages[i].images.push((mime.to_string(), data.to_string()));
        }
    }
}

// ======================================================================= engine plumbing

/// The screen's handle on a running engine. Dropping it tells the backend to stop, and waits (a
/// few seconds at most) until it has: jcode's processes must not outlive the app.
pub struct Engine {
    tx: Option<Sender<Cmd>>,
    rx: Receiver<Ev>,
    pub name: &'static str,
    gone: bool,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    /// Runs `backend` on its own thread.
    pub fn start(backend: Box<dyn Backend>, repaint: Repaint) -> Engine {
        let (tx, cmds) = channel();
        let (out, rx) = channel();
        let name = backend.name();
        let link = Link { cmds, out: Emitter { tx: out, repaint } };
        let spawned = std::thread::Builder::new().name(format!("engine-{name}")).spawn(move || backend.run(link));
        let gone = spawned.is_err();
        Engine { tx: Some(tx), rx, name, gone, thread: spawned.ok() }
    }

    pub fn send(&self, cmd: Cmd) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(cmd);
        }
    }

    /// Everything the engine sent since the last call. If the backend thread is gone, ends with
    /// one `EngineDown { reason: Exited }`.
    pub fn poll(&mut self) -> Vec<Ev> {
        let mut out = vec![];
        loop {
            match self.rx.try_recv() {
                Ok(ev) => out.push(ev),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !self.gone {
                        self.gone = true;
                        out.push(Ev::EngineDown { reason: DownReason::Exited, message: "The coding agent stopped.".into() });
                    }
                    break;
                }
            }
        }
        out
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // closing the command channel is the backend's signal to stop
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let t0 = Instant::now();
            while !t.is_finished() && t0.elapsed() < Duration::from_secs(12) {
                std::thread::sleep(Duration::from_millis(10));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}

/// What a backend needs to know about the model server.
#[derive(Clone)]
pub struct EngineOpts {
    /// The server's context size (tokens), kept current by the screen.
    pub n_ctx: Arc<AtomicU64>,
    pub port: u16,
    /// Memory is on: new sessions get the memory note in their prompt. Kept current by the screen.
    pub memory: Arc<AtomicBool>,
}

/// An engine implementation. [`Backend::run`] is called once, on a thread of its own, and should
/// return when [`Link`] reports that the screen is gone.
///
/// Contract:
/// - send [`Ev::HelloOk`] once ready, or [`Ev::EngineDown`] if it can't run;
/// - answer each [`Cmd`] as jcode does (see the reply noted on each command);
/// - tag streaming events with the session they belong to;
/// - end every turn with [`Ev::TurnDone`] (after [`Ev::TurnStopped`] if it stopped abnormally).
pub trait Backend: Send + 'static {
    /// Short name for thread names and the UI, e.g. `jcode` or `mock`.
    fn name(&self) -> &'static str;
    fn run(self: Box<Self>, link: Link);
}

/// The screen dropped its [`Engine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone;

/// A backend's end of the channels.
pub struct Link {
    cmds: Receiver<Cmd>,
    out: Emitter,
}

impl Link {
    /// Waits for the next command.
    pub fn recv(&self) -> Result<Cmd, Gone> {
        self.cmds.recv().map_err(|_| Gone)
    }
    /// Waits at most `wait` for a command; `Ok(None)` if none came.
    pub fn recv_timeout(&self, wait: Duration) -> Result<Option<Cmd>, Gone> {
        match self.cmds.recv_timeout(wait) {
            Ok(c) => Ok(Some(c)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(Gone),
        }
    }
    /// A command if one is waiting.
    #[allow(dead_code)] // for the jcode client
    pub fn try_recv(&self) -> Result<Option<Cmd>, Gone> {
        match self.cmds.try_recv() {
            Ok(c) => Ok(Some(c)),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Gone),
        }
    }
    /// Sends an event to the screen and wakes the UI. `false` once the screen is gone.
    pub fn emit(&self, ev: Ev) -> bool {
        self.out.emit(ev)
    }
    /// A sender for other threads (e.g. a socket reader).
    pub fn emitter(&self) -> Emitter {
        self.out.clone()
    }
}

/// Sends events to the screen from any thread.
#[derive(Clone)]
pub struct Emitter {
    tx: Sender<Ev>,
    repaint: Repaint,
}

impl Emitter {
    pub fn emit(&self, ev: Ev) -> bool {
        let ok = self.tx.send(ev).is_ok();
        self.repaint.request_repaint();
        ok
    }

    /// One whose events go to `tx` (for tests).
    #[cfg(test)]
    pub fn to(tx: Sender<Ev>) -> Emitter {
        Emitter { tx, repaint: Repaint::default() }
    }
}

// ======================================================================= choosing an engine

/// The engine the Code screen runs: jcode, or the scripted engine when `LLM_PANEL_CODE_MOCK` is set.
pub fn backend(demo_dir: Option<PathBuf>, opts: EngineOpts) -> Box<dyn Backend> {
    if std::env::var("LLM_PANEL_CODE_MOCK").is_ok_and(|v| !v.is_empty()) {
        return Box::new(Mock::new(demo_dir));
    }
    let paths = crate::jcode::Paths::new();
    // (LLM Panel's own build of jcode is put in place when the engine starts)
    if !paths.installed() && crate::jcode::bundled().is_none() {
        return Box::new(Down {
            reason: DownReason::NotInstalled,
            message: "The Code screen runs coding tasks with jcode, an open-source coding agent. It isn't installed yet.".into(),
        });
    }
    Box::new(crate::jcode::Client::new(paths, opts))
}

/// A backend that can't run: reports why, then waits for the screen to let go.
struct Down {
    reason: DownReason,
    message: String,
}

impl Backend for Down {
    fn name(&self) -> &'static str {
        "none"
    }
    fn run(self: Box<Self>, link: Link) {
        link.emit(Ev::EngineDown { reason: self.reason, message: self.message });
        while link.recv().is_ok() {}
    }
}

// ======================================================================= mock engine

/// Holds the mock's clock (commands are still answered). Test hook only.
pub static MOCK_PAUSED: AtomicBool = AtomicBool::new(false);

/// A file in the demo project the mock "works on" is only ever written if its folder holds this.
const DEMO_MARKER: &str = ".llm-panel-demo";

const DEMO_FILES: [(&str, &str); 4] = [
    ("Cargo.toml", "[package]\nname = \"ratelimit\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n"),
    ("src/lib.rs", "//! A small token-bucket rate limiter.\nmod bucket;\n\npub use bucket::Bucket;\n"),
    ("src/bucket.rs", BUCKET_RS),
    ("tests/bucket.rs", TESTS_RS),
];

const BUCKET_RS: &str = r#"use std::time::Instant;

/// A token bucket: holds up to `capacity` tokens and refills at `rate` tokens per second.
pub struct Bucket {
    capacity: f64,
    tokens: f64,
    rate: f64,
    last: Instant,
}

impl Bucket {
    pub fn new(capacity: f64, rate: f64) -> Self {
        Self { capacity, tokens: capacity, rate, last: Instant::now() }
    }

    fn refill(&mut self) {
        let now = Instant::now();
        let elapsed = (now - self.last).as_secs_f64();
        self.tokens = (self.tokens + elapsed * self.rate).min(self.capacity);
        self.last = now;
    }

    /// Takes one token if one is available.
    pub fn try_take(&mut self) -> bool {
        self.refill();
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    pub fn available(&self) -> f64 {
        self.tokens
    }
}
"#;

const TESTS_RS: &str = r#"use ratelimit::Bucket;
use std::{thread, time::Duration};

#[test]
fn starts_full() {
    let b = Bucket::new(5.0, 1.0);
    assert_eq!(b.available(), 5.0);
}

#[test]
fn take_until_empty() {
    let mut b = Bucket::new(2.0, 0.0);
    assert!(b.try_take());
    assert!(b.try_take());
    assert!(!b.try_take());
}

#[test]
fn refills_over_time() {
    let mut b = Bucket::new(1.0, 20.0);
    assert!(b.try_take());
    thread::sleep(Duration::from_millis(80));
    assert!(b.try_take());
}
"#;

const EDIT_ADD_OLD: &str = "    pub fn available(&self) -> f64 {\n";
const EDIT_ADD_NEW: &str = "    /// Takes `n` tokens at once, or none if fewer than `n` are available.
    pub fn try_take_n(&mut self, n: u32) -> bool {
        let n = n as f64;
        if self.tokens < n {
            return false;
        }
        self.refill();
        self.tokens -= n;
        true
    }

    pub fn available(&self) -> f64 {
";

const EDIT_TESTS_OLD: &str = "    thread::sleep(Duration::from_millis(80));\n    assert!(b.try_take());\n}\n";
const EDIT_TESTS_NEW: &str = "    thread::sleep(Duration::from_millis(80));
    assert!(b.try_take());
}

#[test]
fn take_n_is_all_or_nothing() {
    let mut b = Bucket::new(3.0, 0.0);
    assert!(!b.try_take_n(4));
    assert_eq!(b.available(), 3.0);
    assert!(b.try_take_n(3));
    assert!(!b.try_take());
}

#[test]
fn take_n_sees_refilled_tokens() {
    let mut b = Bucket::new(3.0, 50.0);
    assert!(b.try_take_n(3));
    thread::sleep(Duration::from_millis(80));
    assert!(b.try_take_n(3));
}
";

const EDIT_FIX_OLD: &str = "        let n = n as f64;
        if self.tokens < n {
            return false;
        }
        self.refill();
        self.tokens -= n;
";
const EDIT_FIX_NEW: &str = "        self.refill();
        let n = n as f64;
        if self.tokens < n {
            return false;
        }
        self.tokens -= n;
";

/// Writes the demo crate the mock works on into `dir` (created if missing). Refuses a non-empty
/// folder that isn't already a demo project.
pub fn write_demo_project(dir: &Path) -> Result<(), String> {
    let is_demo = dir.join(DEMO_MARKER).is_file();
    if dir.exists() && !is_demo && std::fs::read_dir(dir).map(|mut d| d.next().is_some()).unwrap_or(true) {
        return Err(format!("{} isn't empty and isn't a demo project", dir.display()));
    }
    let write = |rel: &str, text: &str| -> Result<(), String> {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))
    };
    write(DEMO_MARKER, "Demo project written by LocalLM's scripted coding engine. Safe to delete.\n")?;
    for (rel, text) in DEMO_FILES {
        write(rel, text)?;
    }
    Ok(())
}

/// `cat -n`-style numbering, as a read tool returns file text.
fn numbered(text: &str) -> String {
    text.lines().enumerate().map(|(i, l)| format!("{:>6}  {l}\n", i + 1)).collect()
}

const TEST_RUN_FAIL: &str = "   Compiling ratelimit v0.1.0 ({DIR})
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.84s
     Running unittests src/lib.rs (target/debug/deps/ratelimit-3f2a9c1e5b7d4a60)

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/bucket.rs (target/debug/deps/bucket-8c41d0e2a9f3b175)

running 5 tests
test starts_full ... ok
test take_until_empty ... ok
test take_n_is_all_or_nothing ... ok
test refills_over_time ... ok
test take_n_sees_refilled_tokens ... FAILED

failures:

---- take_n_sees_refilled_tokens stdout ----

thread 'take_n_sees_refilled_tokens' panicked at tests/bucket.rs:38:5:
assertion failed: b.try_take_n(3)
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    take_n_sees_refilled_tokens

test result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s

error: test failed, to rerun pass `--test bucket`
";

const TEST_RUN_PASS: &str = "   Compiling ratelimit v0.1.0 ({DIR})
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.79s
     Running unittests src/lib.rs (target/debug/deps/ratelimit-3f2a9c1e5b7d4a60)

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

     Running tests/bucket.rs (target/debug/deps/bucket-8c41d0e2a9f3b175)

running 5 tests
test starts_full ... ok
test take_until_empty ... ok
test take_n_is_all_or_nothing ... ok
test refills_over_time ... ok
test take_n_sees_refilled_tokens ... ok

test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.08s

   Doc-tests ratelimit

running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
";

struct MockSession {
    info: SessionInfo,
    history: Vec<HistoryMessage>,
    /// What the last rewind removed.
    undo: Option<Vec<HistoryMessage>>,
    /// What the user allowed for the rest of the session.
    rules: Vec<AlwaysRule>,
    mode: ApprovalMode,
    turns: u32,
    /// Size of the conversation as the model sees it.
    prompt: u64,
    /// `high`, or `none` with Think off.
    effort: String,
    todos: Vec<TodoItem>,
}

/// How a step of the script ended early.
enum Stop {
    /// The screen let go of the engine.
    Gone,
    /// The user stopped the turn.
    Cancel,
}

type Flow<T = ()> = Result<T, Stop>;

/// A scripted engine with jcode's interface: it "adds a feature" to a small Rust crate, asks
/// before each edit and command, streams a failing test run, fixes the bug and passes. It
/// honours allow / always allow / deny, cancel and steering, and keeps sessions and history in
/// memory. It only ever writes files inside a demo project made by [`write_demo_project`].
pub struct Mock {
    speed: f64,
    demo_dir: Option<PathBuf>,
    sessions: Vec<MockSession>,
    /// The session of the turn in flight.
    cur: usize,
    /// Steering messages waiting for the next step, with their pictures.
    steers: Vec<(String, Vec<Image>)>,
    decision: Option<(String, PermissionDecision)>,
    /// The tool call in flight, closed with an error if the turn is cancelled.
    open_call: Option<(String, String)>,
    open_text: Option<String>,
    next_id: u64,
    /// The user's answer to the question in flight: (request id, answer).
    answer: Option<(String, String)>,
}

impl Mock {
    pub fn new(demo_dir: Option<PathBuf>) -> Self {
        let speed = std::env::var("LLM_PANEL_CODE_SPEED").ok().and_then(|s| s.parse().ok()).filter(|s: &f64| *s > 0.0).unwrap_or(1.0);
        Mock { speed, demo_dir, sessions: vec![], cur: 0, steers: vec![], decision: None, open_call: None, open_text: None, next_id: 1, answer: None }
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}-{:04x}", self.next_id * 7919 % 65536)
    }

    fn sid(&self) -> String {
        self.sessions[self.cur].info.session_id.clone()
    }

    fn dir(&self) -> String {
        self.sessions[self.cur].info.working_dir.clone().unwrap_or_default()
    }

    /// Two earlier sessions in the demo project, so the session list isn't empty.
    fn seed(&mut self) {
        let Some(dir) = self.demo_dir.as_ref().map(|d| d.to_string_lossy().into_owned()) else { return };
        let now = chrono::Utc::now().timestamp_millis();
        let past = [
            ("Speed up the refill math", 2, "Can refill() avoid the float division?", "It already avoids one: `elapsed * self.rate` is a multiply. The cost is `Instant::now()`, which is cheap on Linux. Nothing to change."),
            ("Add serde support behind a feature", 6, "Make Bucket serializable behind a `serde` feature.", "Added an optional `serde` dependency and derived `Serialize` for a snapshot type, since `Instant` can't be serialized."),
        ];
        for (i, (title, days, q, a)) in past.into_iter().enumerate() {
            self.sessions.push(MockSession {
                info: SessionInfo {
                    session_id: format!("ses-seed{i}"),
                    title: Some(title.into()),
                    working_dir: Some(dir.clone()),
                    status: "idle".into(),
                    updated_at_ms: Some(now - days * 86_400_000 - i as i64 * 3_600_000),
                },
                history: vec![
                    HistoryMessage::new("user", q, None),
                    HistoryMessage {
                        role: "tool".into(),
                        content: numbered(BUCKET_RS),
                        tool: Some(HistoryTool { id: format!("call-seed{i}"), name: "read".into(), input: json!({"file_path": "src/bucket.rs"}), background: None }),
                        images: vec![],
                        model: None,
                    },
                    HistoryMessage::new("assistant", a, None),
                ],
                undo: None,
                rules: vec![],
                mode: ApprovalMode::Ask,
                turns: 1,
                prompt: 4_200,
                effort: "high".into(),
                todos: vec![],
            });
        }
    }

    fn list(&self) -> Ev {
        let mut sessions: Vec<SessionInfo> = self.sessions.iter().map(|s| s.info.clone()).collect();
        sessions.sort_by_key(|s| std::cmp::Reverse(s.updated_at_ms));
        Ev::Sessions { sessions }
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.sessions.iter().position(|s| s.info.session_id == id)
    }

    fn unknown(link: &Link, id: &str) -> bool {
        link.emit(Ev::Error { code: "unknown_session".into(), message: format!("no session {id}") })
    }

    /// A command while no turn runs. `false` once the screen is gone.
    fn idle_cmd(&mut self, link: &Link, cmd: Cmd) -> bool {
        match cmd {
            Cmd::ListSessions { .. } => link.emit(self.list()),
            Cmd::CreateSession { working_dir } => {
                let id = self.id("ses");
                let info = SessionInfo {
                    session_id: id.clone(),
                    title: None,
                    working_dir,
                    status: "idle".into(),
                    updated_at_ms: Some(chrono::Utc::now().timestamp_millis()),
                };
                self.sessions.push(MockSession { info: info.clone(), history: vec![], undo: None, rules: vec![], mode: ApprovalMode::Ask, turns: 0, prompt: 2_900, effort: "high".into(), todos: vec![] });
                link.emit(Ev::Attached { session: info })
                    && link.emit(Ev::AlwaysRules { session_id: id.clone(), rules: vec![] })
                    && link.emit(Ev::ModelInfo { session_id: id, provider: Some("local".into()), model: Some("qwen4-unbound".into()), reasoning_effort: Some("high".into()) })
            }
            Cmd::AttachSession { session_id } => match self.find(&session_id) {
                Some(i) => {
                    let s = &self.sessions[i];
                    link.emit(Ev::Attached { session: s.info.clone() })
                        && link.emit(Ev::AlwaysRules { session_id: session_id.clone(), rules: s.rules.clone() })
                        && link.emit(Ev::ModelInfo { session_id: session_id.clone(), provider: Some("local".into()), model: Some("qwen4-unbound".into()), reasoning_effort: Some(s.effort.clone()) })
                        && link.emit(usage_ev(session_id, s.prompt, 0))
                }
                None => Self::unknown(link, &session_id),
            },
            Cmd::DetachSession { .. } | Cmd::Cancel { .. } | Cmd::SetContextCap { .. } => link.emit(Ev::Ok),
            Cmd::SetReasoningEffort { session_id, effort } => match self.find(&session_id) {
                Some(i) => {
                    self.sessions[i].effort = effort.clone();
                    link.emit(Ev::Ok) && link.emit(Ev::ModelInfo { session_id, provider: Some("local".into()), model: Some("qwen4-unbound".into()), reasoning_effort: Some(effort) })
                }
                None => Self::unknown(link, &session_id),
            },
            Cmd::GetTodoState { session_id } => match self.find(&session_id) {
                Some(i) => link.emit(Ev::TodoState { session_id, state: TodoSnapshot { todos: self.sessions[i].todos.clone() } }),
                None => Self::unknown(link, &session_id),
            },
            Cmd::GetHistory { session_id } => match self.find(&session_id) {
                Some(i) => link.emit(Ev::History { session_id, messages: self.sessions[i].history.clone() }),
                None => Self::unknown(link, &session_id),
            },
            Cmd::PermissionResponse { .. } => {
                link.emit(Ev::Error { code: "invalid_request".into(), message: "nothing is waiting for permission".into() })
            }
            Cmd::Compact { session_id } => {
                let Some(i) = self.find(&session_id) else { return Self::unknown(link, &session_id) };
                let n = self.sessions[i].history.len();
                if n <= 10 {
                    return link.emit(Ev::Error { code: "invalid_request".into(), message: format!("Not enough messages to compact ({n}; needs more than 10).") });
                }
                // like jcode: the reply only says it started; the history shows when it's done
                let accepted = "📦 **Compacting context** (manual) — summarizing older messages in the background to stay within the context window.\nThe summary will be applied automatically when ready.";
                if !link.emit(Ev::Compacted { session_id: session_id.clone(), message: accepted.into() }) {
                    return false;
                }
                std::thread::sleep(Duration::from_secs_f64(1.2 / self.speed));
                let s = &mut self.sessions[i];
                s.prompt = 3_100;
                s.history.retain(|m| m.role != "system");
                let shown = s.history.len();
                let note = format!("Earlier conversation compacted - showing all {shown} compacted historical messages. Redraw may be slower while this view is open. Hidden user prompts: 0.");
                s.history.insert(0, HistoryMessage::new("system", note, None));
                true
            }
            Cmd::Rewind { session_id, message_index } => {
                let Some(i) = self.find(&session_id) else { return Self::unknown(link, &session_id) };
                let s = &mut self.sessions[i];
                // like jcode: a rewind keeps one message at least
                let count = s.history.iter().filter(|m| m.role == "user" || m.role == "assistant").count();
                if message_index == 0 || message_index > count {
                    let message = format!("Invalid message number: {message_index}. Valid range: 1-{count}");
                    return link.emit(Ev::Error { code: REWIND_REFUSED.into(), message });
                }
                // keep the first `message_index` user/assistant rows (and the tool rows among them)
                let mut seen = 0;
                let cut = s.history.iter().position(|m| {
                    let counted = m.role == "user" || m.role == "assistant";
                    seen += counted as usize;
                    counted && seen > message_index
                });
                s.undo = Some(s.history.clone());
                s.history.truncate(cut.unwrap_or(s.history.len()));
                s.prompt = 2_900 + s.history.iter().map(|m| m.content.len() as u64 / 3).sum::<u64>();
                let p = s.prompt;
                link.emit(Ev::Ok) && link.emit(usage_ev(session_id, p, 0))
            }
            Cmd::RewindUndo { session_id } => {
                let Some(i) = self.find(&session_id) else { return Self::unknown(link, &session_id) };
                let s = &mut self.sessions[i];
                if let Some(h) = s.undo.take() {
                    s.history = h;
                    s.prompt = 2_900 + s.history.iter().map(|m| m.content.len() as u64 / 3).sum::<u64>();
                }
                let p = s.prompt;
                link.emit(Ev::Ok) && link.emit(usage_ev(session_id, p, 0))
            }
            Cmd::RuntimeCommand { session_id, command, .. } => match self.find(&session_id) {
                Some(i) if command == "context" => {
                    let used = json!({ "role": "assistant", "content": [], "token_usage": { "prompt_tokens": self.sessions[i].prompt, "output_tokens": 0 } });
                    link.emit(Ev::RuntimeCommandResult { session_id, command, data: json!({ "messages": [used] }), message: String::new() })
                }
                Some(_) => link.emit(Ev::Error { code: "invalid_request".into(), message: "Invalid runtime command request".into() }),
                None => Self::unknown(link, &session_id),
            },
            Cmd::RevokeRule { session_id, rule } => match self.find(&session_id) {
                Some(i) => {
                    self.sessions[i].rules.retain(|r| *r != rule);
                    link.emit(Ev::AlwaysRules { session_id, rules: self.sessions[i].rules.clone() })
                }
                None => Self::unknown(link, &session_id),
            },
            Cmd::SetApprovalMode { session_id, mode } => match self.find(&session_id) {
                Some(i) => {
                    self.sessions[i].mode = mode;
                    true
                }
                None => Self::unknown(link, &session_id),
            },
            // the scripted engine has no MCP servers
            Cmd::ListTools { session_id } => link.emit(Ev::Tools { session_id, tools: vec![] }),
            // nothing is asking, or waits for a snapshot
            Cmd::AnswerQuestion { .. } | Cmd::SetModels { .. } | Cmd::SetServers { .. } | Cmd::SnapshotTaken { .. } => true,
            Cmd::SendMessage { .. } | Cmd::SoftInterrupt { .. } => unreachable!("handled by run"),
        }
    }

    /// A command while a turn runs.
    fn busy_cmd(&mut self, link: &Link, cmd: Cmd) -> Flow {
        match cmd {
            Cmd::Cancel { .. } => Err(Stop::Cancel),
            Cmd::SoftInterrupt { content, images, .. } => {
                self.steers.push((content, images));
                ok(link.emit(Ev::Ok))
            }
            Cmd::PermissionResponse { request_id, decision, .. } => {
                self.decision = Some((request_id, decision));
                ok(link.emit(Ev::Ok))
            }
            Cmd::AnswerQuestion { request_id, answer, .. } => {
                self.answer = Some((request_id, answer));
                Ok(())
            }
            c @ (Cmd::ListSessions { .. } | Cmd::GetHistory { .. } | Cmd::RuntimeCommand { .. } | Cmd::RevokeRule { .. } | Cmd::SetApprovalMode { .. } | Cmd::SnapshotTaken { .. } | Cmd::ListTools { .. }) => ok(self.idle_cmd(link, c)),
            _ => ok(link.emit(Ev::Error { code: "invalid_request".into(), message: "The agent is busy. Try again when this turn ends.".into() })),
        }
    }

    /// Lets `ms` of script time pass (scaled by the speed), answering commands meanwhile.
    fn wait(&mut self, link: &Link, ms: u64) -> Flow {
        let mut left = Duration::from_secs_f64(ms as f64 / 1000.0 / self.speed);
        loop {
            let t = Instant::now();
            match link.recv_timeout(left.min(Duration::from_millis(40))) {
                Err(Gone) => return Err(Stop::Gone),
                Ok(Some(cmd)) => self.busy_cmd(link, cmd)?,
                Ok(None) => {}
            }
            if !MOCK_PAUSED.load(Ordering::Relaxed) {
                left = left.saturating_sub(t.elapsed());
            }
            if left.is_zero() {
                return Ok(());
            }
        }
    }

    fn emit(&self, link: &Link, ev: Ev) -> Flow {
        ok(link.emit(ev))
    }

    fn status(&self, link: &Link, status: &str) -> Flow {
        self.emit(link, Ev::SessionStatus { session_id: self.sid(), status: status.into() })
    }

    fn usage(&mut self, link: &Link, grow: u64, output: u64) -> Flow {
        let s = &mut self.sessions[self.cur];
        s.prompt += grow;
        let p = s.prompt;
        self.emit(link, usage_ev(self.sid(), p, output))
    }

    /// A `todo` call and the plan it leaves, as the jcode client reports it.
    fn plan(&mut self, link: &Link, items: &[(&str, &str)]) -> Flow {
        let todos: Vec<TodoItem> = items.iter().enumerate().map(|(i, (c, st))| TodoItem { content: (*c).into(), status: (*st).into(), id: (i + 1).to_string() }).collect();
        let input = json!({ "todos": todos.iter().map(|t| json!({ "id": t.id, "content": t.content, "status": t.status, "priority": "medium" })).collect::<Vec<_>>() });
        self.tool(link, "todo", input, false, &[(40, format!("Plan updated ({} items)\n", todos.len()))], None)?;
        self.sessions[self.cur].todos = todos.clone();
        self.emit(link, Ev::TodoState { session_id: self.sid(), state: TodoSnapshot { todos } })
    }

    fn think(&mut self, link: &Link, text: &str) -> Flow {
        if self.sessions[self.cur].effort == "none" {
            return Ok(());
        }
        let t0 = Instant::now();
        self.emit(link, Ev::ConnectionPhase { session_id: self.sid(), phase: "waiting for response".into() })?;
        self.wait(link, 350)?;
        self.emit(link, Ev::ConnectionPhase { session_id: self.sid(), phase: "streaming".into() })?;
        for piece in pieces(text) {
            self.emit(link, Ev::ReasoningDelta { session_id: self.sid(), text: piece })?;
            self.wait(link, 22)?;
        }
        self.emit(link, Ev::ReasoningDone { session_id: self.sid(), duration_secs: Some(t0.elapsed().as_secs_f64()) })
    }

    fn say(&mut self, link: &Link, text: &str) -> Flow {
        let mid = self.id("msg");
        self.open_text = Some(mid.clone());
        for piece in pieces(text) {
            self.emit(link, Ev::TextDelta { session_id: self.sid(), text: piece, message_id: Some(mid.clone()) })?;
            self.wait(link, 26)?;
        }
        self.open_text = None;
        self.sessions[self.cur].history.push(HistoryMessage::new("assistant", text, None));
        self.emit(link, Ev::TextDone { session_id: self.sid(), message_id: Some(mid) })
    }

    /// Runs one tool call. `gated` asks first. `output` is (delay ms, chunk) pieces. Returns
    /// false if the user denied it.
    fn tool(&mut self, link: &Link, name: &str, input: Value, gated: bool, output: &[(u64, String)], error: Option<&str>) -> Flow<bool> {
        let sid = self.sid();
        let call_id = self.id("call");
        self.emit(link, Ev::ToolStart { session_id: sid.clone(), call_id: call_id.clone(), name: name.into() })?;
        self.open_call = Some((call_id.clone(), name.into()));
        let raw = input.to_string();
        let mut from = 0;
        for at in [raw.floor_char_boundary(raw.len() / 3), raw.floor_char_boundary(raw.len() * 2 / 3), raw.len()] {
            if at > from {
                self.emit(link, Ev::ToolInputDelta { session_id: sid.clone(), call_id: call_id.clone(), delta: raw[from..at].into() })?;
                from = at;
                self.wait(link, 45)?;
            }
        }
        self.wait(link, 40)?;
        // as the jcode client's gate decides; Plan mode refuses what may change anything
        let s = &self.sessions[self.cur];
        if gated && s.mode == ApprovalMode::Plan && !(name == "bash" && crate::guard::read_only_command(&input, Some(Path::new(&self.dir())), None)) {
            self.open_call = None;
            let msg = "Blocked: LocalLM is in Plan mode, which is read-only. Don't retry this; call present_plan when your plan is ready.";
            self.sessions[self.cur].history.push(HistoryMessage::new("tool", msg, Some(HistoryTool { id: call_id.clone(), name: name.into(), input, background: None })));
            self.emit(link, Ev::ToolDone { session_id: sid, call_id, name: name.into(), output: String::new(), error: Some(msg.into()) })?;
            return Ok(false);
        }
        let (asks, reason) = match s.mode {
            ApprovalMode::Ask | ApprovalMode::Plan => (!s.rules.iter().any(|r| r.covers(name, &input)), None),
            _ => {
                let why = crate::guard::still_asks(name, &input, Some(Path::new(&self.dir())), None);
                (why.is_some(), why)
            }
        };
        if gated && asks {
            let request_id = self.id("perm");
            let description = describe(name, &input, &self.dir());
            self.emit(link, Ev::PermissionRequest {
                session_id: sid.clone(),
                request_id: request_id.clone(),
                tool_name: name.into(),
                description,
                call_id: Some(call_id.clone()),
                input: Some(input.clone()),
                reason: reason.clone(),
            })?;
            self.status(link, "waiting_for_permission")?;
            let decision = loop {
                self.wait(link, 40)?;
                if let Some((r, d)) = self.decision.take() {
                    if r == request_id {
                        break d;
                    }
                }
            };
            self.status(link, "generating")?;
            match decision {
                PermissionDecision::Deny => {
                    self.open_call = None;
                    let msg = "The user denied this action.";
                    self.sessions[self.cur].history.push(HistoryMessage {
                        role: "tool".into(),
                        content: msg.into(),
                        tool: Some(HistoryTool { id: call_id.clone(), name: name.into(), input, background: None }),
                        images: vec![],
                        model: None,
                    });
                    self.emit(link, Ev::ToolDone { session_id: sid, call_id, name: name.into(), output: String::new(), error: Some(msg.into()) })?;
                    return Ok(false);
                }
                // (a call that asks despite the mode is allowed once only)
                PermissionDecision::AllowAlways if reason.is_none() => {
                    let s = &mut self.sessions[self.cur];
                    if let Some(rule) = AlwaysRule::for_call(name, &input).filter(|r| !s.rules.contains(r)) {
                        s.rules.push(rule);
                        let rules = s.rules.clone();
                        self.emit(link, Ev::AlwaysRules { session_id: sid.clone(), rules })?;
                    }
                }
                PermissionDecision::AllowAlways | PermissionDecision::Allow => {}
            }
        }
        self.emit(link, Ev::ToolExec { session_id: sid.clone(), call_id: call_id.clone(), name: name.into() })?;
        self.status(link, "tool_running")?;
        if name == "edit" {
            self.apply_edit(&input);
        }
        let mut full = String::new();
        for (delay, chunk) in output {
            self.wait(link, *delay)?;
            full.push_str(chunk);
            self.emit(link, Ev::ToolOutputDelta { session_id: sid.clone(), call_id: call_id.clone(), delta: chunk.clone() })?;
        }
        self.open_call = None;
        self.sessions[self.cur].history.push(HistoryMessage {
            role: "tool".into(),
            content: full,
            tool: Some(HistoryTool { id: call_id.clone(), name: name.into(), input, background: None }),
            images: vec![],
            model: None,
        });
        self.emit(link, Ev::ToolDone { session_id: sid, call_id, name: name.into(), output: String::new(), error: error.map(String::from) })?;
        self.status(link, "generating")?;
        self.steer_point(link)?;
        Ok(true)
    }

    /// Writes an edit to the demo project, and only there.
    fn apply_edit(&self, input: &Value) {
        let dir = PathBuf::from(self.dir());
        if !dir.join(DEMO_MARKER).is_file() {
            return;
        }
        let Some(rel) = input["file_path"].as_str() else { return };
        let path = dir.join(rel);
        let Ok(mut text) = std::fs::read_to_string(&path) else { return };
        for e in input["edits"].as_array().into_iter().flatten() {
            if let (Some(old), Some(new)) = (e["old_string"].as_str(), e["new_string"].as_str()) {
                text = text.replacen(old, new, 1);
            }
        }
        let _ = std::fs::write(&path, text);
    }

    /// Hands queued steering messages to the "model" between steps.
    fn steer_point(&mut self, link: &Link) -> Flow {
        if self.steers.is_empty() {
            return Ok(());
        }
        let (texts, images): (Vec<String>, Vec<Vec<Image>>) = std::mem::take(&mut self.steers).into_iter().unzip();
        let content = texts.join("\n\n");
        let images = images.concat();
        self.sessions[self.cur].history.push(HistoryMessage { images, ..HistoryMessage::new("user", content.clone(), None) });
        self.emit(link, Ev::SoftInterruptInjected { session_id: self.sid(), content: Some(content.clone()), point: "D".into() })?;
        self.think(link, "The user added an instruction while I was working. I'll follow it for the rest of this task.")?;
        let quoted: String = content.chars().take(120).collect();
        self.say(link, &format!("Noted: “{}”. I'll keep that in mind for the remaining steps.", quoted.trim()))
    }

    fn read(&mut self, link: &Link, rel: &str, fallback: &str) -> Flow {
        let text = std::fs::read_to_string(Path::new(&self.dir()).join(rel)).unwrap_or_else(|_| fallback.to_string());
        let out = numbered(&text);
        self.tool(link, "read", json!({"file_path": rel}), false, &[(120, out)], None).map(|_| ())
    }

    fn test_run(&mut self, link: &Link, log: &str, error: Option<&str>) -> Flow<bool> {
        let log = log.replace("{DIR}", &self.dir());
        let mut pieces = vec![];
        for (i, line) in log.lines().enumerate() {
            let delay = match i {
                0 => 500,
                1 => 900,
                _ if line.starts_with("test ") => 160,
                _ => 30,
            };
            pieces.push((delay, format!("{line}\n")));
        }
        self.tool(link, "bash", json!({"command": "cargo test", "intent": "Run the test suite"}), true, &pieces, error)
    }

    /// The first turn of a session: add `try_take_n`, fail a test, fix it, pass.
    fn demo_turn(&mut self, link: &Link) -> Flow {
        self.think(link, "The user wants an all-or-nothing `try_take_n` on the token bucket, and passing tests. First I should see how `Bucket` refills and what the tests already cover.")?;
        self.usage(link, 3_400, 96)?;
        self.say(link, "I'll look at the bucket and its tests first.")?;
        self.plan(link, &[("Read the bucket and its tests", "in_progress"), ("Add try_take_n", "pending"), ("Test it", "pending"), ("Run the tests and fix failures", "pending")])?;
        self.read(link, "src/bucket.rs", BUCKET_RS)?;
        self.read(link, "tests/bucket.rs", TESTS_RS)?;
        let grep = "src/bucket.rs:25:    pub fn try_take(&mut self) -> bool {\ntests/bucket.rs:13:    assert!(b.try_take());\ntests/bucket.rs:14:    assert!(b.try_take());\ntests/bucket.rs:15:    assert!(!b.try_take());\ntests/bucket.rs:21:    assert!(b.try_take());\ntests/bucket.rs:23:    assert!(b.try_take());\n";
        self.tool(link, "agentgrep", json!({"query": "try_take", "path": "."}), false, &[(140, grep.into())], None)?;
        self.usage(link, 2_380, 210)?;
        self.say(link, "`try_take` refills lazily, then checks the count. I'll add `try_take_n` next to it, so a caller can take several tokens at once: all of them, or none.")?;
        self.build(link)
    }

    /// The second half of the first turn: the edits, a failing test run, the fix.
    fn build(&mut self, link: &Link) -> Flow {
        let edit = json!({"intent": "Add try_take_n: take n tokens at once, or none", "file_path": "src/bucket.rs", "edits": [{"old_string": EDIT_ADD_OLD, "new_string": EDIT_ADD_NEW}]});
        if !self.tool(link, "edit", edit, true, &[(160, "Applied 1 edit to src/bucket.rs\n".into())], None)? {
            self.say(link, "Understood, I left `src/bucket.rs` unchanged. Tell me how you'd like `try_take_n` to behave and I'll try again.")?;
            return Ok(());
        }
        self.say(link, "Now two tests: one for the all-or-nothing rule, one for tokens that refill between calls.")?;
        let edit = json!({"intent": "Test the all-or-nothing rule and tokens that refill between calls", "file_path": "tests/bucket.rs", "edits": [{"old_string": EDIT_TESTS_OLD, "new_string": EDIT_TESTS_NEW}]});
        if !self.tool(link, "edit", edit, true, &[(160, "Applied 1 edit to tests/bucket.rs\n".into())], None)? {
            self.say(link, "OK, no new tests. `try_take_n` is in place in `src/bucket.rs`.")?;
            return Ok(());
        }
        self.usage(link, 1_930, 380)?;
        if !self.test_run(link, TEST_RUN_FAIL, Some("exit status: 101"))? {
            self.say(link, "I won't run the tests then. The change is in place; run `cargo test` when you're ready.")?;
            return Ok(());
        }
        self.usage(link, 1_240, 150)?;
        self.think(link, "`take_n_sees_refilled_tokens` fails. `try_take_n` compares `self.tokens` with `n` before it calls `refill`, so tokens that arrived during the sleep aren't counted yet. Refill first, like `try_take` does.")?;
        self.say(link, "One test fails. `try_take_n` checks the count before refilling, so tokens that arrived since the last call aren't counted. I'll refill first, the same way `try_take` does.")?;
        let edit = json!({"intent": "Refill before checking the count, like try_take", "file_path": "src/bucket.rs", "edits": [{"old_string": EDIT_FIX_OLD, "new_string": EDIT_FIX_NEW}]});
        if !self.tool(link, "edit", edit, true, &[(160, "Applied 1 edit to src/bucket.rs\n".into())], None)? {
            self.say(link, "OK. The fix is to call `self.refill()` before the count check in `try_take_n`; I haven't changed the file.")?;
            return Ok(());
        }
        self.test_run(link, TEST_RUN_PASS, None)?;
        self.plan(link, &[("Read the bucket and its tests", "completed"), ("Add try_take_n", "completed"), ("Test it", "completed"), ("Run the tests and fix failures", "completed")])?;
        self.usage(link, 1_610, 420)?;
        self.say(
            link,
            "Done. `Bucket::try_take_n` takes `n` tokens at once, or none if fewer are available.\n\n\
             - **src/bucket.rs**: new `try_take_n`, which refills before it checks, like `try_take`.\n\
             - **tests/bucket.rs**: two tests, for the all-or-nothing rule and for refilled tokens.\n\n\
             `cargo test` passes: 5 tests, 0 failures.",
        )
    }

    /// A turn in Plan mode: look around (read-only), ask a question on a card, present a plan.
    /// Approved, it builds in the mode the user picked; with feedback, it presents the plan again.
    fn plan_turn(&mut self, link: &Link, first: bool) -> Flow {
        if first {
            self.think(link, "Plan mode: I can only read. The user wants an all-or-nothing `try_take_n`. I'll look at how `Bucket` refills, then settle the open question before I propose anything.")?;
            self.usage(link, 3_400, 96)?;
            self.say(link, "I'll read the bucket and its tests before planning.")?;
            self.read(link, "src/bucket.rs", BUCKET_RS)?;
            self.read(link, "tests/bucket.rs", TESTS_RS)?;
            self.usage(link, 2_380, 120)?;
            let q = json!({
                "question": "When fewer than n tokens are available, should try_take_n take none of them, or take what's there and report how many?",
                "options": ["Take none (all or nothing)", "Take what's there and return the count"],
            });
            let a = self.ask(link, QuestionKind::Ask, q)?;
            self.usage(link, 640, 60)?;
            let all_or_nothing = !crate::plan::answer_in(&a).is_some_and(|t| t.contains("count"));
            self.think(link, if all_or_nothing { "All or nothing, then: a bool like try_take." } else { "Partial takes: it returns how many it took." })?;
        } else {
            self.think(link, "The user wants changes to the plan. I'll revise it.")?;
        }
        let plan = "**Goal:** add `Bucket::try_take_n(n)`, which takes `n` tokens at once or none.\n\n\
                    1. **src/bucket.rs**: add `try_take_n` next to `try_take`. Refill first, then check the count, so tokens that arrived since the last call are counted.\n\
                    2. **tests/bucket.rs**: one test for the all-or-nothing rule, one for tokens that refill between calls.\n\
                    3. Run `cargo test` and fix what fails.";
        self.say(link, "Here's my plan.")?;
        loop {
            let a = self.ask(link, QuestionKind::Plan, json!({ "plan": plan }))?;
            if let Some(mode) = crate::plan::approved_in(&a) {
                self.think(link, &format!("Approved, in {} mode. Building it now.", mode.key()))?;
                self.plan(link, &[("Add try_take_n", "in_progress"), ("Test it", "pending"), ("Run the tests and fix failures", "pending")])?;
                return self.build(link);
            }
            if a.contains("next message") {
                return self.say(link, "OK. Tell me what to change and I'll revise the plan.");
            }
            self.think(link, "Feedback on the plan. I'll fold it in and present it again.")?;
            self.say(link, "Revised: the same steps, with your change folded in.")?;
        }
    }

    /// A call to one of LLM Panel's own tools, as its MCP server makes it: the question goes to the
    /// screen, and the call waits for the answer, which is its result.
    fn ask(&mut self, link: &Link, kind: QuestionKind, input: Value) -> Flow<String> {
        let sid = self.sid();
        let call_id = self.id("call");
        let tool = if kind == QuestionKind::Plan { crate::plan::PLAN_TOOL } else { crate::plan::ASK_TOOL };
        let name = format!("mcp__{}__{tool}", crate::plan::SERVER);
        self.emit(link, Ev::ToolStart { session_id: sid.clone(), call_id: call_id.clone(), name: name.clone() })?;
        self.open_call = Some((call_id.clone(), name.clone()));
        self.emit(link, Ev::ToolInputDelta { session_id: sid.clone(), call_id: call_id.clone(), delta: input.to_string() })?;
        self.wait(link, 60)?;
        self.emit(link, Ev::ToolExec { session_id: sid.clone(), call_id: call_id.clone(), name: name.clone() })?;
        let (text, options) = crate::plan::read_input(tool, &input).unwrap_or_default();
        let request_id = self.id("q");
        self.emit(link, Ev::Question { session_id: sid.clone(), request_id: request_id.clone(), call_id: Some(call_id.clone()), kind, text, options })?;
        self.status(link, "tool_running")?;
        let answer = loop {
            self.wait(link, 40)?;
            if let Some((r, a)) = self.answer.take() {
                if r == request_id {
                    break a;
                }
            }
        };
        self.open_call = None;
        self.emit(link, Ev::ToolOutputDelta { session_id: sid.clone(), call_id: call_id.clone(), delta: answer.clone() })?;
        self.sessions[self.cur].history.push(HistoryMessage::new("tool", answer.clone(), Some(HistoryTool { id: call_id.clone(), name: name.clone(), input, background: None })));
        self.emit(link, Ev::ToolDone { session_id: sid, call_id, name, output: String::new(), error: None })?;
        self.status(link, "generating")?;
        Ok(answer)
    }

    /// Any later turn: a short look and an answer.
    fn follow_up(&mut self, link: &Link) -> Flow {
        self.think(link, "A follow-up. Let me check how the crate exposes the bucket before answering.")?;
        self.usage(link, 900, 60)?;
        self.read(link, "src/lib.rs", DEMO_FILES[1].1)?;
        self.usage(link, 420, 180)?;
        self.say(link, "`src/lib.rs` re-exports `Bucket`, so everything on it, `try_take_n` included, is already public as `ratelimit::Bucket`. Nothing else needs to change.")
    }

    /// One turn, from the user's message to `turn_done`.
    fn turn(&mut self, link: &Link, session_id: &str, content: String, images: Vec<Image>) -> Flow {
        let Some(i) = self.find(session_id) else {
            return ok(Self::unknown(link, session_id));
        };
        self.cur = i;
        self.decision = None;
        let s = &mut self.sessions[i];
        s.history.push(HistoryMessage { images, ..HistoryMessage::new("user", content.clone(), None) });
        s.info.updated_at_ms = Some(chrono::Utc::now().timestamp_millis());
        let first = s.turns == 0;
        s.turns += 1;
        self.emit(link, Ev::MessageAccepted { session_id: session_id.into() })?;
        if first {
            let title = title_of(&content);
            self.sessions[i].info.title = Some(title.clone());
            self.emit(link, Ev::SessionRenamed { session_id: session_id.into(), title: None, display_title: title })?;
        }
        self.status(link, "generating")?;
        let r = if self.sessions[i].mode == ApprovalMode::Plan {
            self.plan_turn(link, first)
        } else if first {
            self.demo_turn(link)
        } else {
            self.follow_up(link)
        };
        let sid = session_id.to_string();
        match r {
            Ok(()) => {
                self.emit(link, Ev::TurnDone { session_id: sid.clone(), success: Some(true), stop_reason: None })?;
                self.status(link, "idle")
            }
            Err(Stop::Cancel) => {
                if let Some(mid) = self.open_text.take() {
                    self.emit(link, Ev::TextDone { session_id: sid.clone(), message_id: Some(mid) })?;
                }
                if let Some((call_id, name)) = self.open_call.take() {
                    self.emit(link, Ev::ToolDone { session_id: sid.clone(), call_id, name, output: String::new(), error: Some("Interrupted".into()) })?;
                }
                self.steers.clear();
                self.emit(link, Ev::TurnStopped { session_id: sid.clone(), reason: StopReason::Interrupted, message: "Stopped by the user".into() })?;
                self.emit(link, Ev::TurnDone { session_id: sid.clone(), success: Some(false), stop_reason: Some(StopReason::Interrupted) })?;
                self.status(link, "idle")
            }
            Err(Stop::Gone) => Err(Stop::Gone),
        }
    }
}

impl Backend for Mock {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn run(mut self: Box<Self>, link: Link) {
        self.seed();
        if !link.emit(Ev::HelloOk { version: API_VERSION, server: "mock/1".into(), capabilities: vec![] }) {
            return;
        }
        while let Ok(cmd) = link.recv() {
            let alive = match cmd {
                Cmd::SendMessage { session_id, content, images } => !matches!(self.turn(&link, &session_id, content, images), Err(Stop::Gone)),
                // steering an idle session starts a turn with it, as in jcode
                Cmd::SoftInterrupt { session_id, content, images, .. } => {
                    link.emit(Ev::SoftInterruptInjected { session_id: session_id.clone(), content: Some(content.clone()), point: "turn_start".into() })
                        && !matches!(self.turn(&link, &session_id, content, images), Err(Stop::Gone))
                }
                other => self.idle_cmd(&link, other),
            };
            if !alive {
                return;
            }
        }
    }
}

fn usage_ev(session_id: String, prompt: u64, output: u64) -> Ev {
    Ev::TokenUsage { session_id, input: prompt, output, prompt_tokens: Some(prompt), cache_read_input: None, effective_budget: None }
}

fn ok(alive: bool) -> Flow {
    if alive { Ok(()) } else { Err(Stop::Gone) }
}

/// Text split into the small pieces a model streams.
fn pieces(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    for (i, w) in text.split_inclusive(' ').enumerate() {
        cur.push_str(w);
        if cur.len() > 10 || (i % 3 == 2 && !cur.is_empty()) {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// A session title from its first message.
pub fn title_of(msg: &str) -> String {
    let line = msg.lines().next().unwrap_or("").trim();
    if line.chars().count() > 48 {
        format!("{}…", line.chars().take(47).collect::<String>().trim_end())
    } else if line.is_empty() {
        "Untitled session".into()
    } else {
        line.to_string()
    }
}

/// What a permission request says, as jcode would phrase it.
/// What a permission request says: the model's stated intent when it gave one.
fn describe(tool: &str, input: &Value, dir: &str) -> String {
    if let Some(intent) = input["intent"].as_str().filter(|s| !s.trim().is_empty()) {
        return intent.to_string();
    }
    match tool {
        "edit" => {
            let n = input["edits"].as_array().map_or(1, Vec::len);
            format!("Edit {} ({n} change{})", input["file_path"].as_str().unwrap_or("a file"), if n == 1 { "" } else { "s" })
        }
        "write" => format!("Write {}", input["file_path"].as_str().unwrap_or("a file")),
        "bash" => format!("Run `{}` in {dir}", input["command"].as_str().unwrap_or("")),
        other => format!("Use the {other} tool"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_mcp_call_names_the_same_tool_with_or_without_its_prefix() {
        let short = json!({"action": "call", "server": "my-docs", "tool": "search"});
        let long = json!({"action": "call", "server": "my-docs", "tool": "mcp__my_docs__search"});
        assert_eq!(mcp_call_target("mcp", &short).as_deref(), Some("mcp__my_docs__search"));
        assert_eq!(mcp_call_target("mcp", &long).as_deref(), Some("mcp__my_docs__search"));
        let rule = AlwaysRule::for_call("mcp", &long).unwrap();
        assert!(rule.covers("mcp", &short) && rule.covers("mcp__my_docs__search", &json!({})));
        assert_eq!(crate::mcp::call_tool("my-docs", "mcp__my_docs__"), "mcp__my_docs__");
        assert_eq!(crate::mcp::call_tool("docs", "mcp__other__search"), "mcp__other__search");
    }

    #[test]
    fn commands_serialize_as_jcode_frames() {
        let f = client_frame(7, &Cmd::SendMessage { session_id: "s1".into(), content: "hi".into(), images: vec![] });
        let v: Value = serde_json::from_str(&f).unwrap();
        assert_eq!(v, json!({"v": 1, "id": 7, "req": "send_message", "session_id": "s1", "content": "hi"}));
        let f = client_frame(8, &Cmd::PermissionResponse { session_id: "s".into(), request_id: "r".into(), decision: PermissionDecision::AllowAlways });
        let v: Value = serde_json::from_str(&f).unwrap();
        assert_eq!(v["req"], "permission_response");
        assert_eq!(v["decision"], "allow_always");
        let v: Value = serde_json::from_str(&client_frame(9, &Cmd::CreateSession { working_dir: None })).unwrap();
        assert_eq!(v, json!({"v": 1, "id": 9, "req": "create_session"}));
        let v: Value = serde_json::from_str(&client_frame(10, &Cmd::SoftInterrupt { session_id: "s".into(), content: "x".into(), images: vec![], urgent: false })).unwrap();
        assert_eq!(v["req"], "soft_interrupt");
        let v: Value = serde_json::from_str(&hello_frame()).unwrap();
        assert_eq!((v["req"].as_str(), v["max_version"].as_u64()), (Some("hello"), Some(1)));
    }

    /// Pictures go as jcode's harness API takes them: (MIME type, plain base64) pairs, in a message or
    /// a steer (the shape of jcode's own test of the bridge, `translate_tests.rs`).
    #[test]
    fn pictures_go_as_mime_and_base64_pairs() {
        let pics = vec![("image/jpeg".to_string(), "/9j/4AAQ".to_string()), ("image/png".to_string(), "iVBORw0K".to_string())];
        let f = client_frame(7, &Cmd::SendMessage { session_id: "s".into(), content: "see this".into(), images: pics.clone() });
        let v: Value = serde_json::from_str(&f).unwrap();
        assert_eq!(v["images"], json!([["image/jpeg", "/9j/4AAQ"], ["image/png", "iVBORw0K"]]));
        assert_eq!(v["content"], "see this");
        let f = client_frame(8, &Cmd::SoftInterrupt { session_id: "s".into(), content: "and this".into(), images: pics, urgent: false });
        let v: Value = serde_json::from_str(&f).unwrap();
        assert_eq!(v["images"][1], json!(["image/png", "iVBORw0K"]));
        // a message without pictures has no `images` at all
        let f = client_frame(9, &Cmd::SendMessage { session_id: "s".into(), content: "x".into(), images: vec![] });
        assert!(serde_json::from_str::<Value>(&f).unwrap().get("images").is_none());
    }

    /// jcode lists a transcript's pictures after its rows, each tied to a user prompt by number: they
    /// end up on their rows. Tool results' pictures and rows labelling them are left out.
    #[test]
    fn history_pictures_land_on_the_rows_that_carried_them() {
        let frame = json!({"v": 1, "reply_to": 4, "ev": "history", "session_id": "s",
            "messages": [
                {"role": "user", "content": "first"},
                {"role": "assistant", "content": "ok"},
                {"role": "tool", "content": "read image", "tool": {"id": "r1", "name": "read"}},
                {"role": "user", "content": "[Attached image associated with the preceding tool result: a.png]"},
                {"role": "user", "content": "second"},
                {"role": "system", "content": "note"},
                {"role": "user", "content": "third"}
            ],
            "images": [
                {"media_type": "image/jpeg", "data": "AAA", "label": null, "source": {"kind": "user_input"}, "anchor": {"kind": "user_prompt", "ordinal": 1}},
                {"media_type": "image/png", "data": "BBB", "label": null, "source": {"kind": "user_input"}, "anchor": {"kind": "user_prompt", "ordinal": 1}},
                {"media_type": "image/png", "data": "TOOL", "label": "a.png", "source": {"kind": "tool_result", "tool_name": "read"}, "anchor": {"kind": "tool_call", "id": "r1"}, "history_message_index": 3},
                {"media_type": "image/jpeg", "data": "CCC", "label": null, "source": {"kind": "user_input"}, "anchor": {"kind": "user_prompt", "ordinal": 2}},
                {"media_type": "image/jpeg", "data": "LOST", "label": null, "source": {"kind": "user_input"}},
                {"media_type": "image/jpeg", "data": "PAST", "label": null, "source": {"kind": "user_input"}, "anchor": {"kind": "user_prompt", "ordinal": 9}},
                {"media_type": "video/webm", "data": "VID", "label": null, "source": {"kind": "user_input"}, "anchor": {"kind": "user_prompt", "ordinal": 0}}
            ]
        });
        let (r, ev) = server_frame(&frame.to_string()).unwrap();
        assert_eq!(r, Some(4));
        let Ev::History { messages, .. } = ev else { panic!("{ev:?}") };
        let pics: Vec<(&str, Vec<&str>)> = messages.iter().map(|m| (m.content.as_str(), m.images.iter().map(|(_, d)| d.as_str()).collect())).collect();
        assert_eq!(pics[0], ("first", vec![]));
        assert_eq!(pics[4], ("second", vec!["AAA", "BBB"]));
        assert_eq!(pics[6], ("third", vec!["CCC"]));
        assert!(messages.iter().all(|m| !m.images.iter().any(|(_, d)| ["TOOL", "LOST", "PAST", "VID"].contains(&d.as_str()))));
        assert_eq!(messages[4].images[1].0, "image/png");
        // without pictures, rows have none
        let (_, ev) = server_frame(r#"{"v":1,"ev":"history","session_id":"s","messages":[{"role":"user","content":"a"}]}"#).unwrap();
        assert!(matches!(ev, Ev::History { messages, .. } if messages[0].images.is_empty()));
    }

    #[test]
    fn server_frames_parse_into_events() {
        let (r, ev) = server_frame(r#"{"v":1,"ev":"tool_done","session_id":"s","call_id":"c","name":"bash","output":"ok","extra":1}"#).unwrap();
        assert_eq!(r, None);
        assert_eq!(ev, Ev::ToolDone { session_id: "s".into(), call_id: "c".into(), name: "bash".into(), output: "ok".into(), error: None });
        let (_, ev) = server_frame(r#"{"v":1,"ev":"token_usage","session_id":"s","input_tokens":10,"output_tokens":2,"prompt_tokens":12}"#).unwrap();
        assert_eq!(ev, Ev::TokenUsage { session_id: "s".into(), input: 10, output: 2, prompt_tokens: Some(12), cache_read_input: None, effective_budget: None });
        let (r, ev) = server_frame(r#"{"v":1,"reply_to":3,"ev":"attached","session":{"session_id":"s","status":"idle","working_dir":"/p","saved":true}}"#).unwrap();
        assert_eq!(r, Some(3));
        assert!(matches!(ev, Ev::Attached { session } if session.working_dir.as_deref() == Some("/p")));
        let (_, ev) = server_frame(r#"{"v":1,"ev":"side_panel_state","session_id":"s","snapshot":{}}"#).unwrap();
        assert_eq!(ev, Ev::Unknown);
        let (_, ev) = server_frame(r#"{"v":1,"ev":"turn_done","session_id":"s","success":false,"stop_reason":"some_new_reason"}"#).unwrap();
        assert_eq!(ev, Ev::TurnDone { session_id: "s".into(), success: Some(false), stop_reason: Some(StopReason::Unknown) });
        let (_, ev) = server_frame(r#"{"v":1,"ev":"permission_request","session_id":"s","request_id":"r","tool_name":"bash","description":"Run ls"}"#).unwrap();
        assert!(matches!(ev, Ev::PermissionRequest { call_id: None, .. }));
    }

    #[test]
    fn demo_project_is_only_written_where_allowed() {
        let base = std::env::temp_dir().join(format!("llm-panel-demo-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let busy = base.join("busy");
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join("keep.txt"), "mine").unwrap();
        assert!(write_demo_project(&busy).is_err());
        let demo = base.join("demo");
        write_demo_project(&demo).unwrap();
        assert!(demo.join("src/bucket.rs").is_file());
        write_demo_project(&demo).unwrap(); // rewriting a demo project is fine
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mock_runs_a_turn_and_honours_deny() {
        let engine = Engine::start(Box::new(Mock { speed: 50.0, ..Mock::new(None) }), Repaint::default());
        let mut engine = engine;
        // events polled but not yet looked at: one poll can bring several
        let mut queue = std::collections::VecDeque::new();
        let mut next = |e: &mut Engine, want: &dyn Fn(&Ev) -> bool| -> Ev {
            let t = Instant::now();
            loop {
                while let Some(ev) = queue.pop_front() {
                    if want(&ev) {
                        return ev;
                    }
                }
                queue.extend(e.poll());
                assert!(t.elapsed() < Duration::from_secs(10), "timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        next(&mut engine, &|e| matches!(e, Ev::HelloOk { .. }));
        engine.send(Cmd::CreateSession { working_dir: Some("/nonexistent".into()) });
        let Ev::Attached { session } = next(&mut engine, &|e| matches!(e, Ev::Attached { .. })) else { unreachable!() };
        let sid = session.session_id;
        engine.send(Cmd::SendMessage { session_id: sid.clone(), content: "add try_take_n".into(), images: vec![] });
        let Ev::PermissionRequest { request_id, tool_name, .. } = next(&mut engine, &|e| matches!(e, Ev::PermissionRequest { .. })) else { unreachable!() };
        assert_eq!(tool_name, "edit");
        engine.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id, decision: PermissionDecision::Deny });
        let done = next(&mut engine, &|e| matches!(e, Ev::ToolDone { .. }));
        assert!(matches!(done, Ev::ToolDone { error: Some(_), .. }));
        let end = next(&mut engine, &|e| matches!(e, Ev::TurnDone { .. }));
        assert_eq!(end, Ev::TurnDone { session_id: sid.clone(), success: Some(true), stop_reason: None });
        // a cancel mid-turn ends it with turn_stopped + turn_done
        engine.send(Cmd::SendMessage { session_id: sid.clone(), content: "and?".into(), images: vec![] });
        next(&mut engine, &|e| matches!(e, Ev::ToolStart { .. }));
        engine.send(Cmd::Cancel { session_id: sid.clone() });
        next(&mut engine, &|e| matches!(e, Ev::TurnStopped { reason: StopReason::Interrupted, .. }));
        next(&mut engine, &|e| matches!(e, Ev::TurnDone { success: Some(false), .. }));
        engine.send(Cmd::GetHistory { session_id: sid });
        let Ev::History { messages, .. } = next(&mut engine, &|e| matches!(e, Ev::History { .. })) else { unreachable!() };
        assert_eq!(messages.first().map(|m| m.role.as_str()), Some("user"));
    }

    /// The mock follows jcode's rules where the screen depends on them.
    #[test]
    fn mock_follows_jcodes_rules() {
        let mut engine = Engine::start(Box::new(Mock { speed: 50.0, ..Mock::new(None) }), Repaint::default());
        let mut queue = std::collections::VecDeque::new();
        let mut next = |e: &mut Engine, want: &dyn Fn(&Ev) -> bool| -> Ev {
            let t = Instant::now();
            loop {
                while let Some(ev) = queue.pop_front() {
                    if want(&ev) {
                        return ev;
                    }
                }
                queue.extend(e.poll());
                assert!(t.elapsed() < Duration::from_secs(10), "timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        next(&mut engine, &|e| matches!(e, Ev::HelloOk { .. }));
        engine.send(Cmd::CreateSession { working_dir: Some("/nonexistent".into()) });
        let Ev::Attached { session } = next(&mut engine, &|e| matches!(e, Ev::Attached { .. })) else { unreachable!() };
        let sid = session.session_id;
        // too short to compact
        engine.send(Cmd::Compact { session_id: sid.clone() });
        let Ev::Error { message, .. } = next(&mut engine, &|e| matches!(e, Ev::Error { .. } | Ev::Compacted { .. })) else { panic!("compacted an empty session") };
        assert!(message.contains("more than 10"));
        // Think off: no reasoning in the turn
        engine.send(Cmd::SetReasoningEffort { session_id: sid.clone(), effort: "none".into() });
        let Ev::ModelInfo { reasoning_effort, .. } = next(&mut engine, &|e| matches!(e, Ev::ModelInfo { .. })) else { unreachable!() };
        assert_eq!(reasoning_effort.as_deref(), Some("none"));
        engine.send(Cmd::SendMessage { session_id: sid.clone(), content: "hi".into(), images: vec![] });
        let mut reasoned = false;
        let mut rules = vec![];
        loop {
            let ev = next(&mut engine, &|_| true);
            reasoned |= matches!(ev, Ev::ReasoningDelta { .. });
            if let Ev::AlwaysRules { rules: r, .. } = &ev {
                rules = r.clone();
            }
            if let Ev::PermissionRequest { request_id, input, .. } = &ev {
                assert!(input.as_ref().is_some_and(|v| v["file_path"].is_string() || v["command"].is_string()), "the request carries the call's input");
                engine.send(Cmd::PermissionResponse { session_id: sid.clone(), request_id: request_id.clone(), decision: PermissionDecision::AllowAlways });
            }
            if matches!(ev, Ev::TurnDone { .. }) {
                break;
            }
        }
        assert!(!reasoned);
        // "Always" left a rule per edit kind or exact command; taking one back drops only it
        assert!(!rules.is_empty() && rules.iter().all(|r| matches!(r, AlwaysRule::Edits | AlwaysRule::Command { .. })), "{rules:?}");
        engine.send(Cmd::RevokeRule { session_id: sid.clone(), rule: rules[0].clone() });
        let Ev::AlwaysRules { rules: after, .. } = next(&mut engine, &|e| matches!(e, Ev::AlwaysRules { .. })) else { unreachable!() };
        assert_eq!(after, rules[1..]);
        engine.send(Cmd::RuntimeCommand { session_id: sid.clone(), command: "context".into(), args: vec![] });
        let Ev::RuntimeCommandResult { data, .. } = next(&mut engine, &|e| matches!(e, Ev::RuntimeCommandResult { .. })) else { unreachable!() };
        assert!(read_context(&data).used.is_some());
        engine.send(Cmd::GetTodoState { session_id: sid.clone() });
        let Ev::TodoState { state, .. } = next(&mut engine, &|e| matches!(e, Ev::TodoState { .. })) else { unreachable!() };
        assert!(!state.todos.is_empty() && state.todos.iter().all(|t| t.status == "completed"));
        // rewind keeps the first N user/assistant rows
        engine.send(Cmd::Rewind { session_id: sid.clone(), message_index: 2 });
        engine.send(Cmd::GetHistory { session_id: sid.clone() });
        let Ev::History { messages, .. } = next(&mut engine, &|e| matches!(e, Ev::History { .. })) else { unreachable!() };
        let counted = messages.iter().filter(|m| m.role == "user" || m.role == "assistant").count();
        assert_eq!(counted, 2);
        assert_eq!(messages.first().map(|m| m.role.as_str()), Some("user"));
        // and one at least, as jcode does: 0 is refused and the session stays as it was
        engine.send(Cmd::Rewind { session_id: sid.clone(), message_index: 0 });
        let Ev::Error { code, message } = next(&mut engine, &|e| matches!(e, Ev::Error { .. } | Ev::Ok)) else { panic!("rewound to nothing") };
        assert_eq!((code.as_str(), message.as_str()), (REWIND_REFUSED, "Invalid message number: 0. Valid range: 1-2"));
        engine.send(Cmd::GetHistory { session_id: sid });
        let Ev::History { messages: kept, .. } = next(&mut engine, &|e| matches!(e, Ev::History { .. })) else { unreachable!() };
        assert_eq!(kept, messages);
    }

    /// In Turbo mode the demo's edits and commands run without a card.
    #[test]
    fn mock_turbo_runs_without_asking() {
        let mut engine = Engine::start(Box::new(Mock { speed: 50.0, ..Mock::new(None) }), Repaint::default());
        let t = Instant::now();
        let mut evs = std::collections::VecDeque::new();
        let mut next = |e: &mut Engine| -> Ev {
            loop {
                if let Some(ev) = evs.pop_front() {
                    return ev;
                }
                evs.extend(e.poll());
                assert!(t.elapsed() < Duration::from_secs(10), "timed out");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        while !matches!(next(&mut engine), Ev::HelloOk { .. }) {}
        engine.send(Cmd::CreateSession { working_dir: Some("/nonexistent".into()) });
        let sid = loop {
            if let Ev::Attached { session } = next(&mut engine) {
                break session.session_id;
            }
        };
        engine.send(Cmd::SetApprovalMode { session_id: sid.clone(), mode: ApprovalMode::Turbo });
        engine.send(Cmd::SendMessage { session_id: sid, content: "add try_take_n".into(), images: vec![] });
        let mut tools = 0;
        loop {
            match next(&mut engine) {
                Ev::PermissionRequest { tool_name, .. } => panic!("asked about {tool_name} in Turbo mode"),
                Ev::ToolExec { .. } => tools += 1,
                Ev::TurnDone { .. } => break,
                _ => {}
            }
        }
        assert!(tools > 2);
    }

    #[test]
    fn always_rules_are_never_broader_than_granted() {
        for t in ["edit", "write", "apply_patch", "patch", "multiedit"] {
            assert_eq!(AlwaysRule::for_call(t, &json!({"file_path": "a"})), Some(AlwaysRule::Edits), "{t}");
        }
        let cmd = AlwaysRule::for_call("bash", &json!({"command": "cargo test"})).unwrap();
        assert_eq!(cmd, AlwaysRule::Command { command: "cargo test".into() });
        for (tool, input) in [("bash", json!({"command": "  "})), ("bash", json!({})), ("webfetch", json!({"url": "x"})), ("read", json!({})), ("something_new", json!({}))] {
            assert_eq!(AlwaysRule::for_call(tool, &input), None, "{tool} {input}");
        }
        assert!(AlwaysRule::Edits.covers("apply_patch", &json!({})));
        assert!(!AlwaysRule::Edits.covers("bash", &json!({"command": "ls"})));
        assert!(cmd.covers("bash", &json!({"command": "cargo test"})));
        for other in ["cargo test ", "cargo test; rm -rf .", "cargo  test"] {
            assert!(!cmd.covers("bash", &json!({"command": other})), "{other}");
        }
        assert!(!cmd.covers("write", &json!({"command": "cargo test"})));
        assert_eq!(serde_json::to_value(&cmd).unwrap(), json!({"kind": "command", "command": "cargo test"}));
        assert_eq!(serde_json::from_value::<AlwaysRule>(json!({"kind": "edits"})).unwrap(), AlwaysRule::Edits);
        assert!(serde_json::from_value::<AlwaysRule>(json!({"kind": "tool", "name": "webfetch"})).is_err(), "no other kind of rule");
    }

    #[test]
    fn context_gives_the_size_and_unfinished_calls() {
        let data = json!({ "context_window": 32768, "messages": [
            { "role": "user", "content": [{ "type": "text", "text": "go" }] },
            { "role": "assistant", "content": [{ "type": "tool_use", "id": "a", "name": "read", "input": {} }], "token_usage": { "input_tokens": 100, "output_tokens": 10 } },
            { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "a", "content": "x" }] },
            { "role": "assistant", "content": [{ "type": "text", "text": "running" }, { "type": "tool_use", "id": "b", "name": "bash", "input": { "command": "sleep 30" } }],
              "token_usage": { "input_tokens": 50, "prompt_tokens": 4000, "output_tokens": 40 } }
        ]});
        let c = read_context(&data);
        assert_eq!(c.used, Some(4040), "the last reply's prompt and output");
        assert_eq!(c.unfinished, vec![HistoryTool { id: "b".into(), name: "bash".into(), input: json!({"command": "sleep 30"}), background: None }]);
        assert_eq!(read_context(&json!({})), SessionContext::default());
        let (_, ev) = server_frame(r#"{"v":1,"reply_to":4,"ev":"runtime_command_result","session_id":"s","command":"context","data":{"messages":[]},"message":"{}"}"#).unwrap();
        assert!(matches!(ev, Ev::RuntimeCommandResult { command, .. } if command == "context"));
        let v: Value = serde_json::from_str(&client_frame(4, &Cmd::RuntimeCommand { session_id: "s".into(), command: "context".into(), args: vec![] })).unwrap();
        assert_eq!(v, json!({"v": 1, "id": 4, "req": "runtime_command", "session_id": "s", "command": "context"}));
    }
}
