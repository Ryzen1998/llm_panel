# LLM Panel: notes for Claude

LLM Panel is a native Rust/egui desktop app (Linux x64) for a local, uncensored model on an NVIDIA RTX 50-series GPU.
It has:
- chat;
- model-server control;
- a Code screen, where a coding agent works in a project folder;
- a headless daemon with a terminal UI;
- a first-run installer.

`README.md` is the public GitHub readme (`Ryzen1998/llm_panel`). The `AGENTS.md` in the home folder belongs to another
project; ignore it here.

## Where things live
- Repo: `~/local-llm/panel-rs`, branch `main`, version 0.2.0.
- Installed binary: `~/local-llm/bin/llm-panel`.
- App data: `~/local-llm/` (`store::root()` is `$HOME/local-llm`):
  - `panel-state.json`: settings;
  - `chats/*.json`: chats;
  - `memory.md`: the memory note (see "Memory" below);
  - `basalt/`, `models/`: the engine and model;
  - `jcode/`: the coding agent;
  - `start-server.sh`: starts the model server.
- Model server: Basalt v0.8.0 serving `~/local-llm/models/Qwen4-35B-A3B-Unbound-NVFP4.basalt` as **`qwen4-unbound`** at
  `http://127.0.0.1:8080/v1`.
  - It speaks OpenAI chat/completions and responses, plus Anthropic messages; `/health` and `/props` too.
  - `start-server.sh` reads `CTX`; the panel passes 262144.
  - One instance fills the 16 GB GPU (~12 GiB VRAM + ~7 GiB RAM) and takes ~35 s to load.

## Source map (`src/`)
| File | What it does |
|---|---|
| `main.rs` | Entry. GUI by default; `tui`, `daemon`, `status`, `stop`, `install-service`, `setup` (`--ctx N`, `--no-opencode`, `--force`), `--help`, `--version`. The hidden `jcode-gate` / `jcode-reaper` are handled first. |
| `app.rs` | The GUI: sidebar, chat, Compare, settings, model card, the Chat ⇄ Code switch (Ctrl+1 / Ctrl+2), test hooks. |
| `api.rs` | OpenAI-compatible streaming (SSE), compaction summaries, titles. A reply cut off mid-stream is reported as an error. |
| `md.rs` | Markdown → egui, with code cards. |
| `store.rs` | Settings, chats, attachments (JSON, backward compatible). |
| `server.rs` | Finds the model server through `/proc` (`-m serve.server`), starts it detached, stops it with signals, polls its state. |
| `setup.rs` | First-run installer: uv, Basalt, CUDA 13 cuBLAS, the model, OpenCode, the desktop entry. |
| `core.rs`, `daemon.rs`, `proto.rs` | Headless core, the daemon on a Unix socket, its line-JSON protocol. |
| `tui.rs` | Terminal client of the daemon. |
| `memory.rs` | The memory note `~/local-llm/memory.md`: read, write, add, remove, the prompt block and its budget. |
| `memory_ui.rs` | Chat's memory UI: the Remember this dialog, the memory view, the on/off switch, the Remembered line under a message. |
| `search.rs` | Chat search: an in-memory inverted index over saved chats (BM25, word starts), snippets with marked words. |
| `theme.rs` | Palette, type, radii, custom-painted controls. |
| `code.rs` | The Code screen: state and drawing only. |
| `agent.rs` | Engine interface (`Backend`, `Cmd` / `Ev`) and a scripted mock engine. |
| `jcode.rs` | jcode client: install, config, approval gate, reaper, Always-allow rules. |
| `tests/jcode_gate.rs` | The gate's exit codes and the reaper, run as jcode runs them. |

## Memory (Chat)
- **The note:** `~/local-llm/memory.md`, plain Markdown, one fact per line as `- fact` (on reading, the marker is
  optional; blank lines and `#` headings aren't facts). The Code screen reads the same file: keep the path and format.
- **Switch:** `Settings::memory` (`"memory"` in `panel-state.json`, default on). When on, `memory::for_prompt` puts the
  note into every chat's system prompt (after the global and chat instructions), capped at `memory::BUDGET_TOKENS`
  (2,048, counted as bytes/3); the oldest facts are left out first. Compaction requests don't get it.
- **Only the user saves facts:** Remember this on a message (the dialog starts from the message; "Make it one line" asks
  the model once, on click) or by editing the note in the memory view. Saved facts are kept on the message
  (`Message::remembered`) and shown under it with Undo. Nothing calls the model in the background.
- **Search:** the sidebar box uses `search.rs` (built on the first search, kept in step after); chats that hold the query
  only inside words come after the ranked ones. No model and no embeddings.
- **Daemon:** `Cmd::Remember`, `Forget`, `SetMemory`, `Search` (→ `Ev::Found`); the TUI has them in its palette.

## Code screen
- **Engine:** jcode **v1.11.5** (MIT, github.com/1jehuang/jcode), pinned by size and SHA-256. The screen's Install button
  puts it in `~/local-llm/jcode/`: `dist/` holds the binary, `home/` is `JCODE_HOME`, `run/` holds sockets and the gate.
  Protocol notes and gotchas are in `~/local-llm/jcode/README.txt`.
- **Each start:**
  1. rewrite jcode's `config.toml` (`context_window` = the server's real `n_ctx` from `/props`, reasoning high);
  2. link the gate (hard link, else reflink, else one copy per version);
  3. run the gate **self-test**;
  4. open the approval socket and start the reaper;
  5. start `jcode api-bridge` (own process group, cleared env, telemetry off).
- **Approvals:** jcode's `pre_tool` hook runs `llm-panel jcode-gate`, which asks the panel over its socket.
  - jcode runs the tool on exit 0 and blocks it on exit 2. **Any other outcome counts as allow**, so the gate exits 0
    only on an explicit allow and 2 on everything else.
  - The panel refuses to start jcode if the self-test fails. Never weaken this.
- **Policy:**
  - Read-only tools run without asking; bash, edit, write, apply_patch and unknown tools ask.
  - "Always allow" covers all edits, or one exact command. It's kept per jcode session in
    `~/local-llm/jcode/approvals.json`, which is ignored if others could write it.
  - The rules are listed under the shield in the top bar, each removable.
- **Clean-up:** `llm-panel jcode-reaper` kills the instance's processes when the panel quits or dies. jcode's daemon also
  exits ~2 s after the panel dies, because it runs in temporary-server mode with the panel as its owner.
- **Features:** project picker, sessions (resume, rewind, undo rewind, compact), steering (Enter), Stop (Esc), the Think
  chip, plan checklist, diffs with line numbers, context meter, "Not finished" calls on resume, and a clean stop when the
  model is stopped mid-task.
- **jcode quirks:**
  - Replies can arrive out of order. rewind, attach and set_reasoning_effort hold back the session's next commands.
  - `cancel` doesn't kill running commands, so Stop also kills the daemon's non-gate children.
  - Rewind's `message_index` is the number of messages to keep.
  - `compact` refuses at ≤10 messages or low context use, and a manual compact only acknowledges the request: the
    screen rereads the history.
  - Strip the U+2063 reasoning markers, and filter `list_sessions` by `working_dir`.
  - Don't rename sessions: that stops jcode's own naming.
  - Never `set_model` anything but `qwen4-unbound`.
  - Run with `JCODE_NO_TELEMETRY=1 DO_NOT_TRACK=1 JCODE_NO_AUTO_UPDATE=1` and `--no-update`.
- **Known limits:**
  - After Stop, jcode records the killed command as a success, so it shows "Ran" on resume.
  - A command running when the panel is killed keeps going until it ends.
  - Right after a manual Compact, a resumed session shows the old size until the next reply.

## Build, test, install
- Build: `cargo build --release`. Expect 0 warnings.
- Test **only under a fake HOME**:
  `env HOME=$TMP CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup XDG_RUNTIME_DIR=$TMP cargo test --release`
  (86 unit tests, plus 11 in `tests/jcode_gate.rs`).
- Never write the real `~/local-llm/panel-state.json` or `~/local-llm/chats/` from tests. Run test instances beside the
  user's with `LLM_PANEL_SOCK` / `LLM_PANEL_DAEMON_SOCK`.
- Test hooks (env vars):
  - `LLM_PANEL_SHOT`: screenshot, then quit. `LLM_PANEL_DELAY` and `LLM_PANEL_OPEN` go with it.
  - `LLM_PANEL_PROMPTS`: steps joined with `|||`.
  - `LLM_PANEL_CODE_MOCK`, `LLM_PANEL_CODE_DEMO`, `LLM_PANEL_CODE_SPEED`: the scripted engine.
  - `LLM_PANEL_JCODE_LOG`: frames and gate decisions.
  - `LLM_PANEL_APPROVAL_SOCK`.
  - `LLM_PANEL_TEST_BROKEN_GATE`: the self-test must refuse to start.
- Memory and search steps: `REMEMBER:<n>` (message index, negative from the end), `FACT:<text>`, `ONELINE`,
  `SAVEFACT`, `UNDO`, `MEMORY`, `MEMTEXT:<text>` (`\n` for new lines), `MEMSAVE`, `MEMON`, `MEMOFF`, `NEW`, `CLOSE`,
  `SEARCH:<query>`, `OPENHIT` (opens the first result).
- Code screen steps:
  - `CODE`, `CODE:PROJECT:<dir>`, `CODE:NEW`, `CODE:SESSION:<n>`;
  - `CODE:SEND:<text>`, `CODE:STEER:<text>`;
  - `CODE:UNTIL:approval|idle|running|ready|installed|cmd|plan|tools=N|rules|norules|model|nomodel`;
  - `CODE:ALLOW|ALWAYS|DENY`, `CODE:ANSWERALL[:always]`, `CODE:RULES`, `CODE:REVOKE`;
  - `CODE:THINK[:on|off]`, `CODE:INSTALL`, `CODE:WAIT:<ms>`;
  - `CODE:COMPACT|REWIND|UNDO|STOP`, `CODE:STOPMODEL|STARTMODEL`;
  - `CODE:OPEN:…`, `CODE:SCROLL:…`.
- Look at a screenshot of every screen you change. Keep screenshots in `design-shots/`, which git ignores. The design
  notes are in `design-shots/README.md` in the main checkout.
- The model server: check what's running before starting it. Only one instance fits. Stop only what you started. For
  compaction tests, `CTX=32768 ~/local-llm/start-server.sh` gives a small context.
- Install: build, copy to `~/local-llm/bin/llm-panel.new`, then `mv` it over `llm-panel` (atomic). Keep a dated backup
  (`llm-panel.bak-YYYYMMDD-HHMM`).
- Bundle: `~/local-llm/build-bundle.sh` packs the installed binary into `~/local-llm/llm-panel-cachyos.tar.gz` (Linux x64).

## Design
A fixed Archcraft "Lilac & Rose" accent, `#e58fbd`, with Inter + JetBrains Mono, Phosphor icons and Noto Emoji (all in
`assets/`). It doesn't read KDE colours. The user cares a lot about looks: new UI must match.

## Platform
Linux x64 only for now: Unix sockets, signals, process groups, `PR_SET_PDEATHSIG`, `/proc` and bash, with no `cfg`
gates. Basalt and jcode ship Windows builds; a Windows port needs a platform layer.

## Recent changes
- **2026-12-19, Code screen** (`8f854db`, `532bfe7`): a coding agent on jcode, with the approval gate, an Install button,
  sessions, diffs, steering, Think and a plan checklist.
- **2026-12-19, Code screen fixes** (`b8dfaf0`):
  - "Always allow" rules kept per session, and removable;
  - the context meter shows on resume, and so do unfinished calls;
  - a failed plan update is hidden once its retry works;
  - compaction works for real, manual and automatic;
  - the gate is linked or copied once per version;
  - jcode's daemon exits when the panel dies;
  - a clean stop when the model stops mid-task.
- **2026-12-19, chat:** a reply cut off mid-stream now shows an error, in Compare too (`6b0b32f`, `2b7605f`). The flaky
  `api::tests::in_stream_error_is_reported` test is fixed (`f31622a`).
- **2026-12-18:** RAM out-of-memory fix (`--ple-io direct`, an 8 GiB resident cap, a 10 GiB RAM reserve). Headless
  daemon and TUI.
- **2026-12-17:** v0.2.0: Basalt + Qwen4-35B-A3B Unbound + the OpenCode installer.

## Working rules
- Don't merge into `main`, install into `~/local-llm/bin` or push unless the user asks.
- Ask before downloading anything new.
- Never read, fetch or copy `pi_agent_rust`: its licence bars Anthropic.
- The user wants short, plain explanations with one clear recommendation.
