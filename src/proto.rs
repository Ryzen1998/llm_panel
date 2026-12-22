//! Wire protocol between the headless daemon and its clients (the TUI, `llm-panel status/stop`):
//! one JSON object per line over a Unix socket.
use crate::server::Status;
use crate::store::{Attachment, Chat};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Client → daemon.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "t")]
pub enum Cmd {
    OpenChat { id: String },
    NewChat,
    /// A temporary chat: never written to disk, not listed or searched, until `SaveChat`. It goes
    /// (and its reply stops) when its client opens another chat, starts a new one, or leaves.
    NewTempChat,
    /// Keep a temporary chat: from now on it is saved and listed like any other.
    SaveChat { chat_id: String },
    /// `files` are absolute paths on the daemon's machine. `edit` branches at that message index instead of appending.
    Send { chat_id: String, text: String, files: Vec<String>, edit: Option<usize> },
    Stop,
    Retry { chat_id: String, idx: usize },
    /// Asks for a reply to the chat's last message, when it is the user's and has none.
    Reply { chat_id: String },
    SwitchBranch { chat_id: String, idx: usize, target: usize },
    Compact { chat_id: String },
    Rename { chat_id: String, title: String },
    Delete { chat_id: String },
    TogglePin { chat_id: String },
    MoveToFolder { chat_id: String, folder: Option<String> },
    NewFolder { name: String },
    DeleteFolder { name: String },
    /// The folder's chats go with it. Refused if `to` is another folder's name.
    RenameFolder { name: String, to: String },
    SetInstructions { chat_id: String, text: String },
    GenTitle { chat_id: String },
    /// Refused with `Ev::ExportExists` if `path` exists and `overwrite` is false.
    Export {
        chat_id: String,
        path: String,
        #[serde(default)]
        overwrite: bool,
    },
    StartModel,
    StopModel,
    SetCtx { ctx: u64 },
    /// Another profile comes into use. When both are this computer's and the one in use runs, it stops
    /// and the other starts (`Ev::AskSwitch` first, if someone is using it).
    SelectProfile { idx: usize },
    /// The answer to `Ev::AskSwitch`: do it, whoever is using the model that runs.
    SwitchModel { id: String },
    /// How Glimmer is started (`glimmer::Preset`'s key), for the profile `id`.
    SetPreset { id: String, preset: String },
    SetSetting { key: String, value: Value },
    GetLog,
    Shutdown { stop_model: bool },
    /// Save `fact` to memory: the user's "Remember this" on message `idx` of the chat.
    Remember { chat_id: String, idx: usize, fact: String },
    /// Undo a `Remember`: take `fact` out of memory and off message `idx`.
    Forget { chat_id: String, idx: usize, fact: String },
    /// Replace the memory note with the user's edited text.
    SetMemory { text: String },
    /// Search every saved chat; answered with `Ev::Found` to the client that asked.
    Search { query: String },
}

/// Daemon → client.
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "t")]
pub enum Ev {
    State(StateView),
    Chats { chats: Vec<ChatMeta>, folders: Vec<String> },
    /// Full copy of one chat (image data and inactive branches stripped).
    Chat { chat: Box<Chat> },
    /// Streamed text appended to the last (assistant) message of `chat_id`.
    Delta { chat_id: String, reasoning: String, content: String },
    Created { id: String },
    Toast { text: String, err: bool },
    Log { text: String },
    /// Sent only to the client whose `Send` was refused or dropped, so it can put the text back.
    /// `reason` is shown to the user.
    /// `attachments`: the ones an in-process client sent already loaded (`Core::send_with`).
    SendRejected {
        chat_id: String,
        text: String,
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<Attachment>,
        edit: Option<usize>,
        reason: String,
    },
    /// The model `from` is in use (`why`), and it has to stop for `to` to start: `Cmd::SwitchModel`
    /// with `id` does it.
    AskSwitch { id: String, from: String, to: String, why: String },
    /// Sent only to the client that asked for a chat that does not exist (any command naming it).
    NoChat { id: String },
    /// Sent only to the client whose `Export` named an existing file without `overwrite`.
    ExportExists { chat_id: String, path: String },
    /// The chats matching a `Search`, best first.
    Found { query: String, hits: Vec<FoundChat> },
    Bye,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct FoundChat {
    pub id: String,
    pub title: String,
    /// The message the snippet comes from (`None`: only the title matched).
    pub idx: Option<usize>,
    pub snippet: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct StateView {
    pub version: String,
    pub status: Status,
    pub n_ctx: u64,
    pub ctx_sel: u64,
    pub vram: Option<(u64, u64)>,
    /// This machine's RAM, MiB in use and installed.
    #[serde(default)]
    pub ram: Option<(u64, u64)>,
    pub mtp: bool,
    /// What the model waits for while it loads, or why it didn't start.
    #[serde(default)]
    pub note: String,
    /// The local model is Glimmer: its preset as picked (`glimmer::Preset`'s key), and the name of the
    /// one it runs with ("" while it doesn't).
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub preset_now: String,
    pub profile: String,
    pub profiles: Vec<String>,
    pub active_profile: usize,
    pub is_remote: bool,
    /// The local model's server: the profile in use, or while that is elsewhere, the one the Code
    /// screen works with. `None`: no local model is in play.
    #[serde(default)]
    pub local: Option<LocalView>,
    /// Chat currently receiving a reply.
    pub live_chat: Option<String>,
    /// Chat currently being compacted.
    pub compacting: Option<String>,
    /// A message is waiting for the model to finish loading.
    pub queued: bool,
    /// The settings file, minus model profiles (those can hold API keys).
    pub settings: Value,
    /// The model opened to the user's other devices.
    #[serde(default)]
    pub share: crate::share::ShareView,
    pub clients: usize,
}

/// The local model's server, whichever screen uses it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct LocalView {
    /// Its profile's id and name.
    pub id: String,
    pub name: String,
    pub status: Status,
    pub n_ctx: u64,
    #[serde(default)]
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ChatMeta {
    pub id: String,
    pub title: String,
    pub pinned: bool,
    pub folder: Option<String>,
    pub updated: f64,
    #[serde(default)]
    pub messages: usize,
}
