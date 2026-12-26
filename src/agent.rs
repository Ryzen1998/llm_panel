//! The coding agent behind the Code screen.
//!
//! The screen talks to an engine through two channels, the same worker-thread pattern as the chat
//! stream in `api.rs`: it sends [`Cmd`]s with [`Engine::send`] and drains [`Ev`]s with
//! [`Engine::poll`]. Commands go to a session by its id, and so do nearly all events.
//!
//! An engine is a [`Backend`] running on its own thread: [`crate::dsh::backend::Dsh`] runs DeepSeek
//! Harness (dsh); the window's tests have a scripted one.
use crate::repaint::Repaint;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

// ======================================================================= what goes between them

/// Answer to a [`Ev::PermissionRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionDecision {
    Allow,
    /// Allow, and don't ask again in this session: for any edit, or for this exact command
    /// ([`AlwaysRule`]). Other tools can only be allowed once.
    AllowAlways,
    Deny,
}

/// Why a turn stopped abnormally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    Interrupted,
    Failure,
    LimitReached,
    Unknown,
}

/// Why the engine can't be used. Sent in [`Ev::EngineDown`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DownReason {
    /// The engine isn't on this machine.
    NotInstalled,
    /// Installed, but it couldn't be started or reached.
    Unreachable,
    /// It was running and went away.
    Exited,
}

/// A session as listed by the engine.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct SessionInfo {
    pub session_id: String,
    pub title: Option<String>,
    pub working_dir: Option<String>,
    pub status: String,
    /// Last change, for newest-first ordering.
    pub updated_at_ms: Option<i64>,
}

/// A picture sent with a user message, as the engine takes and gives it: its MIME type and its bytes in
/// plain base64, without a `data:` prefix.
pub type Image = (String, String);

/// One row of a stored transcript.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryMessage {
    /// `user`, `assistant`, `tool`; other roles (system rows) are skipped by the screen.
    pub role: String,
    /// The text; on `tool` rows, the tool's output.
    pub content: String,
    /// On `tool` rows: the call this output answers.
    pub tool: Option<HistoryTool>,
    /// On `user` rows: the pictures sent with the message.
    pub images: Vec<Image>,
    /// On the agent's rows: the model that wrote it, by name, and who got what it read (`None`: this
    /// computer). From dsh's log its provider and id, until the backend puts the name there.
    pub model: Option<(String, Option<String>)>,
}

impl HistoryMessage {
    /// A row without pictures.
    pub fn new(role: &str, content: impl Into<String>, tool: Option<HistoryTool>) -> Self {
        HistoryMessage { role: role.into(), content: content.into(), tool, images: vec![], model: None }
    }

    /// A message the user sent.
    pub fn is_prompt(&self) -> bool {
        self.role == "user"
    }
}

/// The code of the [`Ev::Error`] that answers a [`Cmd::Rewind`] the engine refused.
pub const REWIND_REFUSED: &str = "rewind_refused";

/// The code of the [`Ev::Error`] for a message the engine didn't take: its words go back to the
/// composer.
pub const NOT_SENT: &str = "not_sent";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryTool {
    pub id: String,
    pub name: String,
    pub input: Value,
    /// A command that went on running after its step ended (a background job of DeepSeek
    /// Harness's), as it stands in the history.
    pub background: Option<Background>,
}

/// A step's command that went on running after the step ended (dsh moved it to the background):
/// its row in the Running list and, once it ended, how and after how long. Only from the dsh
/// engine.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct Background {
    /// The Running list's row (`dsh::procs::Row::id`). A command that ends within a second
    /// and listens on no port never gets a row.
    pub row_id: String,
    /// `running`; then, as the row's status, `exited`, `stopped` (Stop, or the agent's own
    /// kill) or `failed` (it never ran).
    pub status: String,
    /// For `exited`: the exit code, when dsh knows it.
    pub exit_code: Option<i32>,
    /// Once it ended: how long it ran.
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

/// The agent's plan.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct TodoSnapshot {
    pub todos: Vec<TodoItem>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct TodoItem {
    pub content: String,
    /// `pending`, `in_progress`, `completed` or `cancelled`.
    pub status: String,
    pub id: String,
}

/// Tools that change files. One "Always allow" covers all of them.
pub const EDIT_TOOLS: [&str; 5] = ["edit", "write", "apply_patch", "patch", "multiedit"];

/// A standing "Always allow" answer for one session. Never broader than what the user said yes
/// to: every edit, one exact command, or one tool of one MCP server. Kept by the
/// engine (`dsh::rules`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AlwaysRule {
    /// Every edit, write and patch.
    Edits,
    /// This command, character for character.
    Command { command: String },
    /// One tool of one MCP server, by the name the agent calls it (`mcp__<server>__<tool>`).
    McpTool { tool: String },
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
            None
        }
    }

    /// The rule lets this call run without asking.
    pub fn covers(&self, tool: &str, input: &Value) -> bool {
        match self {
            AlwaysRule::Edits => EDIT_TOOLS.contains(&tool),
            AlwaysRule::Command { command } => tool == "bash" && input["command"].as_str() == Some(command.as_str()),
            AlwaysRule::McpTool { tool: t } => tool == t,
        }
    }
}

/// How much the agent may do without asking. The screen keeps one per project and tells the
/// engine per session; the engine's gate applies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize)]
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

/// What the screen takes from the `context` runtime command (the session's messages as the model
/// sees them).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SessionContext {
    /// Context in use after the last model call (its prompt plus its reply), if there was one.
    pub used: Option<u64>,
    /// `used` is an estimate: the session was compacted since the last reply.
    pub estimated: bool,
    /// Tool calls that never got a result: the turn was stopped, or the engine closed, while they ran.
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
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

/// Commands from the screen to the engine.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "req", rename_all = "snake_case")]
pub enum Cmd {
    /// Reply: [`Ev::Sessions`].
    ListSessions {
        limit: Option<u32>,
    },
    /// Create a session in `working_dir` and attach to it. Reply: [`Ev::Attached`].
    CreateSession {
        working_dir: Option<String>,
    },
    /// Attach to an existing session and subscribe to its events. Reply: [`Ev::Attached`].
    AttachSession { session_id: String },
    /// Messages of [`Ev::Leftover`] go another way now (they're sent anew, or the user took them out of
    /// the composer), so the session mustn't keep them, nor tell of them again.
    DropUnread { session_id: String, ids: Vec<String> },
    DetachSession { session_id: String },
    /// Reply: [`Ev::History`].
    GetHistory { session_id: String },
    /// Start a turn with a user message.
    SendMessage {
        session_id: String,
        content: String,
        /// Pictures for the model, sent with the text.
        images: Vec<Image>,
    },
    /// Stop the turn in flight.
    Cancel { session_id: String },
    /// Steer a running turn: the agent reads `content` at its next safe point, without stopping.
    SoftInterrupt {
        session_id: String,
        content: String,
        images: Vec<Image>,
        urgent: bool,
    },
    PermissionResponse { session_id: String, request_id: String, decision: PermissionDecision },
    /// Summarize the transcript to free context. Reply: [`Ev::Compacted`].
    Compact { session_id: String },
    /// Cut the transcript back to its first `message_index` messages, counting only `user` and
    /// `assistant` rows of the history. One at least: a session's
    /// first message can't be taken back (the error's code is then [`REWIND_REFUSED`]).
    Rewind { session_id: String, message_index: usize },
    /// Restore what the last `Rewind` removed.
    RewindUndo { session_id: String },
    /// The Think level: `none`, `low`, `high` or `max` (`effort::Effort::api`). Mid-session it costs one KV-cache miss.
    SetReasoningEffort { session_id: String, effort: String },
    /// Reply: [`Ev::TodoState`].
    GetTodoState { session_id: String },
    /// Asks about the session: `context`, the only one there is. Reply: [`Ev::RuntimeCommandResult`].
    RuntimeCommand {
        session_id: String,
        command: String,
        args: Vec<String>,
    },
    /// Drop one of the session's "Always allow" rules. Reply: [`Ev::AlwaysRules`].
    RevokeRule { session_id: String, rule: AlwaysRule },
    /// How much runs without asking, from the session's next tool call on: the engine's
    /// gate applies it. No reply.
    SetApprovalMode { session_id: String, mode: ApprovalMode },
    /// The tools the session's model is offered. Reply: [`Ev::Tools`].
    ListTools { session_id: String },
    /// The user's answer to [`Ev::Question`]: in the words of [`crate::plan`]. No reply.
    AnswerQuestion { session_id: String, request_id: String, answer: String },
    /// Which model Plan and Build use, by profile id, from the next model call on. With more than
    /// one model, nothing is sent until the engine is told. `chosen`: the user
    /// picked it on the Code screen (else it follows from the settings). No reply.
    SetModels {
        plan: Option<String>,
        build: Option<String>,
        chosen: bool,
    },
    /// The MCP servers' list or the project changed: the engine gives its sessions the servers that are
    /// on for the project `working_dir`. No reply but [`Ev::McpReady`] once they have started.
    SetServers { working_dir: String },
    /// The answer to [`Ev::SnapshotNeeded`] with the same `n`: the files are noted (`ok`), so what
    /// waited may run; else it's refused. No reply.
    SnapshotTaken { session_id: String, n: u64, ok: bool },
}

/// Events from the engine to the screen.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
pub enum Ev {
    // ---- connection
    /// The engine is up and takes commands. `server`: which it is, e.g. `dsh/0.2.1`.
    HelloOk { server: String },
    /// The engine can't be used.
    EngineDown { reason: DownReason, message: String },

    // ---- replies
    Ok,
    Error {
        code: String,
        message: String,
    },
    Sessions { sessions: Vec<SessionInfo> },
    Attached { session: SessionInfo },
    History {
        session_id: String,
        messages: Vec<HistoryMessage>,
    },
    /// Compaction was scheduled or refused; `message` says which.
    Compacted { session_id: String, message: String },
    SessionRenamed {
        session_id: String,
        title: Option<String>,
        display_title: String,
    },
    /// What a model did while the models changed, for the transcript (a summary made for the next
    /// one).
    ModelNote { session_id: String, text: String },
    ModelInfo {
        session_id: String,
        provider: Option<String>,
        model: Option<String>,
        /// e.g. `high`, or `none` with Think off.
        reasoning_effort: Option<String>,
    },
    /// The agent's plan, in reply to `get_todo_state` (sent after each `todo` call).
    TodoState {
        session_id: String,
        state: TodoSnapshot,
    },
    /// Reply to `runtime_command`; what `data` holds depends on the command.
    RuntimeCommandResult {
        session_id: String,
        command: String,
        data: Value,
        message: String,
    },
    /// The session's "Always allow" rules: when it's attached, and after each change.
    AlwaysRules { session_id: String, rules: Vec<AlwaysRule> },

    // ---- streaming
    TextDelta {
        session_id: String,
        text: String,
        message_id: Option<String>,
    },
    TextDone {
        session_id: String,
        message_id: Option<String>,
    },
    /// Replace the streamed text of a message (empty retracts it).
    TextReplace {
        session_id: String,
        text: String,
        message_id: Option<String>,
    },
    ReasoningDelta { session_id: String, text: String },
    ReasoningDone {
        session_id: String,
        duration_secs: Option<f64>,
    },
    /// A call whose complete input is known.
    ToolCall { session_id: String, call_id: String, name: String, input: Value },
    /// A tool call began; its input follows as `tool_input_delta`s.
    ToolStart { session_id: String, call_id: String, name: String },
    /// A piece of the call's JSON input. An empty `call_id` means the most recently started call.
    ToolInputDelta {
        session_id: String,
        call_id: String,
        delta: String,
    },
    /// The tool started running.
    ToolExec { session_id: String, call_id: String, name: String },
    ToolDone {
        session_id: String,
        call_id: String,
        name: String,
        output: String,
        error: Option<String>,
    },
    /// A step's command went on running after the step ended, or (sent again) that command
    /// ended. It may come in a later turn than the step.
    ToolBackground { session_id: String, call_id: String, background: Background },
    /// Review mode: something that may change files is about to run, and the screen hasn't said that
    /// the files are noted since the last turn's end (a turn the engine started by itself, a subagent
    /// that goes on after the turn). It waits for [`Cmd::SnapshotTaken`].
    SnapshotNeeded { session_id: String, n: u64 },
    /// The turn about to end leaves a subagent at work, and it may change files still: Review goes on
    /// with the turn's snapshot. Before the turn's [`Ev::TurnDone`].
    HelpersWork { session_id: String },
    /// The session was opened, and the agent before this one ended without having read these: the user
    /// gets them back. Before the [`Ev::History`]. The session keeps them until [`Cmd::DropUnread`], so
    /// they're there again after a crash.
    Leftover { session_id: String, messages: Vec<Unread> },
    /// The session's subagents at work, all of them; sent at each change.
    Helpers { session_id: String, helpers: Vec<crate::dsh::procs::Helper> },
    /// Stop ended those subagents, and now they're gone: nothing changes files any more.
    HelpersDone { session_id: String },
    /// The agent wants to run something that needs the user's yes.
    PermissionRequest {
        session_id: String,
        request_id: String,
        tool_name: String,
        description: String,
        /// The tool call this is about. Without it the screen picks the newest unfinished call to `tool_name`.
        call_id: Option<String>,
        /// The call's complete input, as it will run.
        input: Option<Value>,
        /// Why it asks although the session's mode lets calls run (Review and Turbo), read after
        /// "because". Such a call can't be allowed for good.
        reason: Option<String>,
        /// The subagent's session, when one asks: the call outlives the agent's turn.
        helper: Option<String>,
    },
    /// About how much of the context is used, until the next reply's [`Ev::TokenUsage`] says: a
    /// compaction made it smaller.
    ContextEstimate { session_id: String, tokens: u64 },
    /// Usage of the latest model call (not a running total).
    TokenUsage {
        session_id: String,
        input: u64,
        output: u64,
        /// Full prompt size, when the engine knows it.
        prompt_tokens: Option<u64>,
        /// The part of the prompt read from the server's cache.
        cache_read_input: Option<u64>,
        /// The context budget for this session, when the engine knows it.
        effective_budget: Option<usize>,
    },
    /// An abnormal stop; precedes `turn_done`.
    TurnStopped {
        session_id: String,
        reason: StopReason,
        message: String,
    },
    /// The turn is over and the agent is idle.
    TurnDone {
        session_id: String,
        success: Option<bool>,
        stop_reason: Option<StopReason>,
    },
    /// Steering messages reached the model.
    SoftInterruptInjected {
        session_id: String,
        content: Option<String>,
        point: String,
    },
    MessageAccepted { session_id: String },
    /// The answer to [`Cmd::Cancel`] of a task: what the agent hadn't read of the user's, and won't get
    /// now. The last `steers` messages sent during the task before that Stop, and with `first` the one
    /// that was to start it. `seen`: how many [`Cmd::SoftInterrupt`]s the engine had by then, so a
    /// message sent since isn't taken for one of them.
    Unread { session_id: String, steers: usize, first: bool, seen: usize },
    /// e.g. `idle`, `generating`, `tool_running`.
    SessionStatus { session_id: String, status: String },
    /// The session's MCP servers have started, or failed to.
    McpReady {
        session_id: String,
        tool_count: usize,
        failed_servers: Vec<String>,
    },
    /// The tools the session's model is offered (reply to [`Cmd::ListTools`]).
    Tools {
        session_id: String,
        tools: Vec<ToolInfo>,
    },
    /// The agent asks the user something (dsh's `ask_user_question`, or `exit_plan_mode` with a plan
    /// to approve), and waits. Answered with [`Cmd::AnswerQuestion`]; a stopped or finished turn
    /// takes it away.
    Question {
        session_id: String,
        request_id: String,
        /// The tool call it is (the step the card goes on), when known.
        call_id: Option<String>,
        kind: QuestionKind,
        /// The question, or the plan (Markdown).
        text: String,
        /// Answers to pick from (questions only; the user can always type their own).
        options: Vec<String>,
    },
}

/// A message of the user's that no agent has read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Unread {
    /// Its id in the session.
    pub id: String,
    pub text: String,
    pub images: Vec<Image>,
}

/// What [`Ev::Question`] asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// An answer to a question.
    Ask,
    /// A yes to a plan, or what to change in it.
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
            | ToolDone { session_id, .. }
            | ToolBackground { session_id, .. }
            | SnapshotNeeded { session_id, .. }
            | HelpersWork { session_id }
            | HelpersDone { session_id }
            | Helpers { session_id, .. }
            | Leftover { session_id, .. }
            | Unread { session_id, .. }
            | PermissionRequest { session_id, .. }
            | TokenUsage { session_id, .. }
            | ContextEstimate { session_id, .. }
            | TurnStopped { session_id, .. }
            | TurnDone { session_id, .. }
            | SoftInterruptInjected { session_id, .. }
            | MessageAccepted { session_id }
            | SessionStatus { session_id, .. }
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
            | ToolDone { session_id, .. }
            | ToolBackground { session_id, .. }
            | SnapshotNeeded { session_id, .. }
            | HelpersWork { session_id }
            | HelpersDone { session_id }
            | Helpers { session_id, .. }
            | Leftover { session_id, .. }
            | Unread { session_id, .. }
            | PermissionRequest { session_id, .. }
            | TokenUsage { session_id, .. }
            | ContextEstimate { session_id, .. }
            | TurnStopped { session_id, .. }
            | TurnDone { session_id, .. }
            | SoftInterruptInjected { session_id, .. }
            | MessageAccepted { session_id }
            | SessionStatus { session_id, .. }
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
            | DropUnread { session_id, .. }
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

// ======================================================================= engine plumbing

/// The screen's handle on a running engine. Dropping it tells the backend to stop, and waits (a
/// few seconds at most) until it has: dsh's processes must not outlive the app.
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

/// An engine implementation. [`Backend::run`] is called once, on a thread of its own, and should
/// return when [`Link`] reports that the screen is gone.
///
/// Contract:
/// - send [`Ev::HelloOk`] once ready, or [`Ev::EngineDown`] if it can't run;
/// - answer each [`Cmd`] with the reply noted on it;
/// - tag streaming events with the session they belong to;
/// - end every turn with [`Ev::TurnDone`] (after [`Ev::TurnStopped`] if it stopped abnormally).
pub trait Backend: Send + 'static {
    /// Short name for thread names and the UI, e.g. `dsh`.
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
    }
}
