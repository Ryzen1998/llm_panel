# LocalLM: notes for Claude

LocalLM (called LLM Panel until 2026-12-22) is a native desktop app for a local, uncensored model on an NVIDIA RTX
50-series GPU: a Rust engine with a Qt Quick window. Linux x64 is what ships.
- **Two programs:** `locallm` (package `locallm`, `cli/`; no Qt) is the command: `tui`, `daemon`, `status`, `stop`,
  `setup`, `install-service` and the Code screen's MCP server. With no subcommand, or `--app <id>`, it runs
  `locallm-app` (package `llm-panel-qt`, `qt/`; the window) from its own folder and waits for it.
- **The egui app is going away.** `llm-panel` (`src/main.rs`, `app.rs`, `code.rs` and the other drawing modules, with
  jcode as its agent) no longer ships on Linux. It stays only as the Windows app, still called LLM Panel, until the Qt
  window is ready there. Keep it building with its tests; add nothing to it.
- **Names:** people and the model read "LocalLM". Kept as they were: the data folder and its files, the lock
  (`llm-panel.lock`), the socket, `LLM_PANEL_*` variables, crate and module names, installed artifacts' ids
  (`llm-panel-app-<id>`), the MCP server's name `llm_panel`, the GitHub repo. Below, "LLM Panel" and "the panel" mean
  the app, whichever window.

It has:
- chat;
- model-server control;
- a Code screen, where a coding agent works in a project folder, with a terminal and MCP servers;
- a headless daemon with a terminal UI;
- a first-run installer.

`README.md` is the public GitHub readme (`Ryzen1998/llm_panel`); its pictures are in `assets/readme/`, made by `qt/kit/readme/` (see
"README pictures" under "Qt app"). It claims only what is true and checked, no speeds without a source, and names no download while no release has one.
LocalLM's own code is MIT (`LICENSE`); what it includes keeps its own licence (README, "Licence"). The `AGENTS.md` in the home folder belongs to another
project; ignore it here.

## Where things live
- Repo: `~/local-llm/panel-rs`, branch `main`, version 0.3.0.
- Installed programs: `~/local-llm/bin/locallm` and `locallm-app`; `~/.local/bin/locallm` links to the first. On a computer that had
  LLM Panel, `bin/llm-panel` stays for `install-local.sh --undo`.
- App data: `~/local-llm/` (`store::root()` is `$HOME/local-llm`):
  - `panel-state.json`: settings;
  - `chats/*.json`: chats;
  - `memory.md`: the memory note (see "Memory" below);
  - `web-search.json`: the user's SearXNG server, address and user name (its password is with the API keys);
  - `mcp.json`: the MCP servers set up in LLM Panel; `mcp-projects.json`: the answers about projects' own servers;
  - `basalt/`, `models/`: the engine and model;
  - `jcode/`: the coding agent (`build/` holds LLM Panel's build of it, see "Code screen");
  - `code-review/`: Review mode's snapshots, one folder per project;
  - `artifact-data/`: what artifacts saved in the Qt app's pane, one file each (see "Saved data");
  - `start-server.sh`: starts the model server.
- Model server: Basalt v0.8.0 serving `~/local-llm/models/Qwen4-35B-A3B-Unbound-NVFP4.basalt` as **`qwen4-unbound`** at
  `http://127.0.0.1:8080/v1`.
  - It speaks OpenAI chat/completions and responses, plus Anthropic messages; `/health` and `/props` too.
  - `start-server.sh` reads `CTX`; the panel passes 262144.
  - One instance fills the 16 GB GPU (~12 GiB VRAM + ~7 GiB RAM) and takes ~35 s to load.

## Source map (`src/`)
| File | What it does |
|---|---|
| `engine.rs` | The engine, `llm_panel_engine` (package `engine/`, sources here): the modules that don't draw, used by this egui app and by the Qt app (`qt/`). `main.rs` lists the drawing ones and brings the engine's back in at the crate root, so `crate::store` and the like work in both. |
| `repaint.rs` | `Repaint`: how the engine says something changed (the egui app asks for a repaint, the Qt app queues a call on its UI thread, the daemon and tests pass a no-op). |
| `programs.rs` | LocalLM's two programs: their names, where they are (`beside_me`, `installed`), and what to say when a Qt library is missing (which packages). |
| `../cli/src/main.rs` | `locallm`: the subcommands, the hidden `jcode-mcp`, and running the window. It starts `locallm-app` as a child (which ends with it) and doesn't exec it, so when a Qt library is missing (exit 127) it can name it in the terminal and on the desktop. It compiles `tui.rs` by path. |
| `md_parse.rs` | The Markdown parser (no drawing), for the TUI and egui's `md.rs`. |
| `main.rs` | The egui app's entry. GUI by default; `tui`, `daemon`, `status`, `stop`, `install-service`, `setup` (`--ctx N`, `--no-opencode`, `--force`), `--help`, `--version`. The hidden `jcode-gate` / `jcode-reaper` / `jcode-mcp` are handled first. |
| `app.rs` | The GUI: sidebar, chat, Compare, settings, model card, the Chat ⇄ Code switch (Ctrl+1 / Ctrl+2), test hooks. |
| `api.rs` | OpenAI-compatible streaming (SSE), compaction summaries, titles. A reply cut off mid-stream is reported as an error. |
| `effort.rs` | Thinking effort: the levels and what a request sends for each. `effort_ui.rs`: the composers' Think pill and its menu. |
| `md.rs` | Markdown → egui, with code cards; `reply` shows a reply, old artifact blocks as code. |
| `links.rs` | Links from replies (and the Qt app's artifacts) open with the system's default program: http, https and mailto only (`openable`, `link_command` / `run_opener`). |
| `apps.rs` | The other programs LLM Panel launches and watches (OpenCode, Aider, DeepSeek Harness, Hermes), found by what they run. |
| `artifact_apps.rs` | Artifacts installed as apps: the app's folder (copy, icon, saved data, lock, the Internet switch), launchers (Linux `.desktop` + hicolor icons; Windows Start menu/desktop shortcuts with an `.ico` and AppUserModelID), update/undo, remove, sweep, repair. |
| `app_net.rs` | An installed app's internet: the proxy that opens https and wss tunnels to public addresses only (names looked up once and checked, rebinding refused), the address rules, the app page's rules with the internet on. `platform::net`: this computer's addresses and networks. |
| `old_artifacts.rs` | Artifact blocks: the parser (also while a block streams) and `to_markdown`. This app shows the blocks of chats from before artifacts were removed as titled code blocks (Chat, Copy, Export); the Qt app shows them as artifacts. |
| `store.rs` | Settings, chats, attachments (JSON, backward compatible). |
| `server.rs` | Finds the model server through `/proc` (`-m serve.server`), starts it detached, stops it with signals, polls its state: every 1.5 s, 5 s while the window hasn't the keyboard, 10 s while it's hidden, without `nvidia-smi` then (`Seen`, `set_seen`: the Qt window only; a server that loads or stops is always watched at 1.5 s, and coming back looks at once). A profile's own server (Start's "already running", Stop's target, the status) is the one whose command line names the profile's port, `--port N` or `--port=N` (`profile_server_pid`); the whole model file name decides only for a server that names no port. `find_pid` (port or model file) is setup's "any server running". |
| `pictures.rs` | Pictures made small enough for Glimmer (see "Pictures" under "Glimmer"). |
| `glimmer.rs` | Glimmer, the second local model: its folder, presets, key, what a failed load says, who uses it (see "Glimmer"). `setup/glimmer.rs`: its setup. |
| `setup.rs` | First-run installer: uv, Basalt, CUDA 13 cuBLAS, the model, OpenCode, the desktop entry. `setup_ui.rs`: the wizard's drawing. |
| `keys.rs` | API keys: `~/local-llm/.keys/keys.json`, apart from the settings (see "Models from companies"), and the check that no call names them. |
| `vendor.rs`, `vendor/api.rs`, `vendor/models.txt` | DeepSeek, OpenAI and Anthropic: their models' facts (one table), and Chat's requests in each one's own protocol, the list, Check, errors in plain words. |
| `share.rs`, `share/` | "Use from my other devices": the forwarder that opens the local model to the user's Tailscale network (see there). `http.rs` (reading and writing requests), `serve.rs` (one connection), `key.rs`, `tailscale.rs`. |
| `web_search.rs`, `web_search/searxng.rs` | The Code agent's web search (Qt app): Tavily, the user's own SearXNG server, DuckDuckGo (see "Web search"). |
| `code_models.rs` | The Code screen's model for Plan and for Build: the picks, what a mode needs before it can work, a plan that waits for its builder. `dsh/models.rs`: the same for dsh (routes, the provider patch, which request may go out). |
| `core.rs`, `daemon.rs`, `proto.rs` | Headless core, the daemon on a Unix socket, its line-JSON protocol. |
| `tui.rs` | Terminal client of the daemon. |
| `memory.rs` | The memory note `~/local-llm/memory.md`: read, write, add, remove, the prompt block and its budget. |
| `memory_ui.rs` | Chat's memory UI: the Remember this dialog, the memory view, the on/off switch, the Remembered line under a message. |
| `search.rs` | Chat search: an in-memory inverted index over saved chats (BM25, word starts), snippets with marked words. |
| `theme.rs` | Palette, type, radii, custom-painted controls. |
| `code_state.rs` | The Code screen's state, shared by both apps (engine): sessions, steps, cards, modes, Review, the run commands, `guess_run_command`. |
| `transcript.rs` | `Items`: the transcript's items with a revision each (`Mark`), so a view makes again only the rows that changed. |
| `code.rs` | The Code screen: drawing (the state is `code_state.rs`), the review panel, the project MCP card, the loop guard, pictures in the composer and transcript. |
| `terminal.rs` | The egui Code screen's terminal: drawing, egui's keys and mouse, on the engine's `term_core`. |
| `term_core.rs` | The Code screen's terminal, all but the drawing (engine, both apps): the shell on its PTY (`alacritty_terminal`), the session (project, Run command, pending input, activity, restart, clean end), the palette, key, paste, mouse and wheel bytes, Ctrl+click links, the environment the shell doesn't get. OS code in `platform::term`. |
| `mcp.rs` | MCP servers: the user's list, projects' own servers and the answers, what jcode gets, the scan of other apps, the registry. |
| `mcp_page.rs` | The MCP page: Installed / On this machine / Catalog, the editor, Paste JSON, Check, Install. |
| `agent.rs` | Engine interface (`Backend`, `Cmd` / `Ev`, messages' pictures) and a scripted mock engine. |
| `jcode.rs` | jcode client: install (LLM Panel's build first), config, system prompt, memory overlay, approval gate, modes and MCP policy, reaper, Always-allow rules. |
| `guard.rs` | What still asks in Review and Turbo mode (see "Approval modes"). A safety net, not a sandbox. `guard/shell.rs`: the shell reader behind it (see "How a line is read"). `guard/read_only.rs`: the commands Plan mode lets run. |
| `plan.rs` | Plan mode apart from the gate: LLM Panel's own MCP server (`ask_user`, `present_plan`, `screenshot`), the texts the agent gets back, the note on messages sent in Plan mode. |
| `shot.rs` | The Code agent's `screenshot` tool: the delay, taking it (`platform::screen`), saving the full size and a small copy, the texts the agent gets back. |
| `review.rs` | Review mode's snapshot store: the snapshot before a task, the changed files, Accept / Reject, recovery. |
| `dsh.rs` | DeepSeek Harness as the launcher button starts it: the patch rewritten at each launch (the profile's model, then `dsh/privacy.patch.yml`) and its environment (`PRIVACY_ENV`). |
| `dsh/` | The Qt Code screen's engine: `run.rs` (starts dsh), `home.rs` (its settings folder: what may be there), `gate.rs` / `gate.mjs`, `policy.rs` (what a call may do), `address.rs` (whether `web_fetch`'s address is of the public internet), `page.rs` (what the agent gets of a web page), `typed.rs` (what a terminal's line holds), `backend.rs`, `watch.rs` / `procs.rs` (the Running list), `opened.rs` (apps the agent opened on the desktop), `mcp.rs`, `settings.rs`. |
| `agent_use.rs` | Whether the Code screen's agent is using the model: it isn't unloaded for idleness then. |
| `platform/` | All OS code: `mod.rs` picks `linux/*.rs` or `windows/*.rs` for each area (ipc, proc, fs, signals, user, sys, desktop, term, screen, wall). `linux/wall.rs`: the namespace that hides the API keys from dsh. `direct.rs`: this computer is never asked through a proxy. `linux/screen/`: Wayland screen copy, X11, the desktop portal and the small D-Bus client it uses. |
| `qt/` | LocalLM's window, `locallm-app` (see "Qt app"). |
| `tests/jcode_gate.rs` | The gate's exit codes and the reaper, run as jcode runs them (Linux and Windows). |
| `tests/plan_mcp.rs` | `llm-panel jcode-mcp` run as jcode runs it: a question reaches the panel and its answer comes back; no panel fails at once. |
| `cli/tests/command.rs` | `locallm` run as a user runs it: help, the MCP server, the window started through a link, ended with the command, or missing. |
| `tests/platform.rs`, `tests/platform_boundary.rs` | The platform layer on its own; no OS code outside `src/platform/`. |

## Glimmer (the second local model; Linux)
- **What:** Muse Glimmer 1.5 30B Uncensored on its own engine, `~/local-llm/glimmer-exl3-cpp` (another agent's work, described in
  `~/local-llm/GLIMMER_INTEGRATION.md`; **never write in that folder**). Started by its `start-glimmer.sh`, port 8099, one process that leads its
  group. Only `/health`, `/v1/models`, chat/completions and completions: no metrics, no props.
- **Profile:** an ordinary local one whose `model` is `glimmer-exl3-cpp/models/honkware-uncensored-sc` (`is_glimmer`). `Settings::load` adds it when the
  folder is whole (`glimmer::missing`), never as the one in use; taken out, it stays out (`glimmer_removed`).
- **Presets** (`ModelProfile::preset`) stand where the context menu does: Automatic, Fast (256K), Low memory (256K, no drafter, a third of the speed),
  Safe (32K). Automatic asks `nvidia-smi` first and tries Low memory once if Fast runs out while loading; never 32K by itself.
- **Key:** read from `.work/tabby/api_tokens.yml` at each use (`request_key`). Never in settings, logs, words, a command line, nor to Hermes (which asks the
  address in its own settings). It doesn't put the agent behind the wall.
- **Ready** is `/v1/models` with the key. It answers nobody while it reads a long prompt, so a Glimmer that was ready stays "ready" until its process ends
  (`Server::was_up`); taken for "loading", it ended the agent's task.
- **One local model at a time** (`core.rs`, "one local model at a time"): picking or starting one stops the other, waits for the card and the port, then starts.
  One in use asks first (`Ev::AskSwitch`, `Cmd::SwitchModel`). Plan on one local model and Build on the other isn't offered (`code_models::why_not`).
  One picked in the list is Chat's from then on, also when Chat was with a company's model and Code's local one ran (`Swap::pick`).
- **In use** (idle stop, the question): its open connections and the last request in its log (`glimmer::usage`).
- **Think:** Off and Low are `low` (Chat's Off also caps the thought at 0 tokens; dsh can't), High `high`, Max `xhigh`. With Off, Chat keeps the scrap it
  thinks all the same to itself (`Live::hushed` in `core.rs`): never shown, stored or timed, unless it's all that came (`ONLY_THOUGHT`). Code's chip says Low there. LocalLM sends no sampling of its own.
- **Pictures:** its engine reads one in a single go on the card, up to 3.2 megapixels, which Fast has no room for: a bare 500, its reason only in `server.log`,
  a moment later. So none above `Preset::picture_blocks` (blocks of 28 x 28 pixels; **the one table, careful guesses, not measured yet**) reaches it.
  - By the preset picked, never by what's free: a picture must give the same bytes in every request, or the engine reads the conversation again. Automatic has Fast's.
  - Chat (`api::fit_pictures`) and the share switch (`serve::smaller`) go through `pictures::fit`: whole blocks as the engine cuts them (`muse_smart_resize`), PNG stays
    PNG and JPEG JPEG, one at a time, results kept (128 MB). One within the limit or that can't be read goes on as it came; one above 64 megapixels is refused.
    The request's text is never written anew (`pictures::exchange` changes only the addresses): the keys' order is part of the prompt. dsh does it itself (`requestImagePixelBudget`).
  - One that doesn't fit all the same (`glimmer::picture_didnt_fit` reads the log): plain words, once. Another device gets a 400, since programs try a 500 again;
    the Code screen's comes through `gate.mjs` (`failed`). Any other failure stays as it is.
  - Not covered: programs on this computer that ask port 8099 themselves (Hermes, OpenCode, Aider), and films.
  - **To measure** (15 minutes, the real card, LocalLM's model stopped): `tests/glimmer_pictures.rs`, its header has the command. It says which numbers to put into the table.
- **Setup** (`setup/glimmer.rs`, the wizard's second page, `locallm setup glimmer`): what's needed with the command for it (never `sudo`), then the engine at a pinned
  commit, PyTorch for the toolkit there is (cu130 for 13, cu128 for 12.8), the build, model and drafter at pinned revisions with SHA-256 (`glimmer-files.txt`). Cancel and
  carry on. `.locallm-setup.json` marks a folder setup made; any other is only looked at. Run with stand-ins only, never whole for real.
- **Tests:** `tests/glimmer.rs` (core, `tests/glimmer/stand_in.py`), `tests/glimmer_setup.rs` (`sources.py` for GitHub, the package index and Hugging Face; wants uv and Python 3.12),
  `tests/glimmer_real.rs` and `tests/glimmer_pictures.rs`' `measure` (ignored: the real engine and card, by hand). Kit: `glimmer.txt`, `glimmer-pictures.txt`, `glimmer-setup.txt`, `glimmer-real.txt` (the window on one that runs; headers say how).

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

## Thinking effort (Chat and Code)
- **Levels:** Off, Low, High (default) and Max, picked from the Think pill in each composer ("Think · High", a menu
  with a level meter per row). Chat and the Code screen keep their own level.
- **They're the model's own levels, no budgets:** Qwen4's template knows off, low, high and xhigh (Basalt's
  `serve/models/qwen4_encoding.py`). Basalt takes `reasoning_effort` `none`, `low`, `high` and `max` (→ xhigh). The
  level goes into a system line at the top of the prompt ("Reasoning effort is set to low."), so a change rereads the
  whole conversation once.
- **Why there's no Medium:** Qwen4's template doesn't know it, and Basalt maps `medium` to `high`. A Medium made from a
  thinking budget wouldn't work on the Code screen either: jcode can't send a budget per level (its `extra_body` is
  fixed when it starts).
- **Settings:** `thinking` + `think_effort` (Chat), `code_think` + `code_effort` (Code). Off turns the switch off and
  keeps the level for next time; files from before the levels load at High. `Effort` reads any unknown value as High.
- **Chat:** requests send `chat_template_kwargs.enable_thinking` and `reasoning_effort` (`api::thinking_fields`), only
  to the local server. Compare's per-side Think uses Chat's level. The daemon and the TUI use the saved level.
- **Code:** `Cmd::SetReasoningEffort` with the same values, before the first message of a session and later only when
  the level changes. A session's level is never assumed: the first message after opening one, new or resumed, carries
  it, even when it's jcode's default, and jcode's reports of the level count only after that (see "jcode quirks"). jcode
  (`supports_reasoning_effort = true`, its DeepSeek-style path) accepts none/low/medium/high/max and puts the value in
  the request unchanged. No jcode patch.
- **Checked (2026-12-20):** a stand-in server that logged each request saw Chat send none/low/high/max (with
  `enable_thinking` false for Off) and LLM Panel's jcode build pass them on unchanged. With the model, one short question
  per level in a fresh chat or session: thinking grew with the level, Chat 0 / 102 / 186 / 346 characters (5 / 57 / 91 /
  130 tokens out), Code 0 / 101 / 173 / 296 (4 / 66 / 122 / 158). Only Off got the answer wrong. `server.log` prints
  the same room-based "thinking budget" line for every thinking request and none for Off, so the level shows in `tg=`.
  `/v1/models` lists `supported_efforts` max, high, low and none (default high).

## Models from companies (Qt app; Chat and Code)
- **Profiles:** `ModelProfile::vendor` is DeepSeek, OpenAI, Anthropic or Other (any OpenAI-style address, as before). For
  a company the address, protocol, context size, Think levels and pictures come from `vendor/models.txt`.
- **Keys** (`keys.rs`): `~/local-llm/.keys/keys.json` (folder 0700; `.keys.json`, its first place, is moved in at the
  first load), 0600 from the moment it's made, renamed into place, under a lock. One
  key per company, one per Other profile. An old `api_key` moves out of `panel-state.json` at the first load, after the
  new file was read back. `Settings::save` writes keys first and nothing at all if that fails; `keep_file` still wins. The window never
  gets a key (`vendors::for_window`; the editor sends `keys::Edit`s, and its `seen` is compared in that form).
- **The wall** (`platform::wall`, Linux): while a key is saved, dsh starts in a user and mount namespace of its own,
  where `.keys/` is an empty read-only tmpfs, so nothing it runs can open the file, whatever a script does. Made in
  `pre_exec` (`Instance::start`), so dsh's pid stays our child's. Pids, network, sockets and other files are as before.
  - Costs, so only while a key is saved: `sudo`, `pkexec`, `fusermount` and rootless podman can't work for the agent
    (a card for `sudo` says so: `policy::behind_wall`), and root's files show as `nobody`'s (OpenSSH's system includes
    are covered with copies for it). No core dumps inside. The user's own terminal is outside it.
  - The first key saved while dsh runs: dsh starts again once idle (`View::exposed`); until then only words protect.
  - dsh holds a key during a request. Its children can't read its memory while `kernel.yama.ptrace_scope` isn't 0
    (`wall::memory_guarded`); `gate.mjs` takes SIGUSR1, which would open node's debugger.
  - No namespaces, or Windows: words only. `keys::protection()`, shown under the key in the profile editor, says
    which of these holds here.
  - The words (`keys::named_by`, every mode): a call that names the file or its folder is refused, or one that reads
    the folder it lies in (`grep -r`, a glob, `find -exec`, a `cd` that may fail).
  - Outside the wall: what the agent asks other programs to start (`systemd-run --user`, D-Bus, `gio open`).
  - Copies of the settings count as the keys' file for the words: `panel-state.json.corrupt-…` (it may be from when the
    settings held the keys) and `backup/**/panel-state.json` (an undo's copy may be LLM Panel's own, with keys typed there).
  - An "Other" profile's key stays with its server (`keys::same_server`: scheme, host, port; the path may change): saved
    with another address, it's gone, and the editor says so and asks for it.
  - LLM Panel drops a profile's `id`, `vendor` and `listed` when it saves. `keys::undo_copies` gives them back at the
    next load from the copy `install-local.sh --undo` kept (`backup/switch-*/panel-state.json`), only where name,
    address and model are the same; any other profile gets an id no saved key is under.
- **Chat** (`vendor/api.rs`): Anthropic messages with prompt caching, OpenAI responses, DeepSeek chat completions; no
  temperature or top_p where the model refuses them; only the levels a model has are offered.
- **Editor:** nothing is sent until Get the list or Check is pressed. Check sends one tiny message.
- **Code, dsh's side** (`dsh/models.rs`): the patch names every usable profile, never a key (`LOCALLM_NO_KEY`). `gate.mjs`
  asks the panel before each model request, and gets the key for that one request if `models::may_send` allows it:
  only the model of the session's mode, or, for the summary at a switch, the one that already read it all. Subagents,
  titles and compaction go the same way, so nothing reaches a company while Build is on the local model.
- **Plan and Build** (`code_plan_model`, `code_build_model`: profile ids; none is the profile in use): approving a plan
  switches the model inside the same turn (`session/selectModel`; dsh reads the model at each step). dsh compacts first
  when the new window is too small, with the model that planned. dsh's own prompt and tools take ~50,000 tokens, so a local context
  of 32K can't take over. Never a fallback to another model: a pick that can't work asks for another.
  - **One answer to "which model":** `CodeModels::answer` (nothing picked: Chat's profile) is what the screen shows, and
    the engine is told the same (`Cmd::SetModels`), so the words go where the screen says. While a task is on, Chat's
    profile changing doesn't move it. A turn the agent starts itself goes only where the user last sent something.
  - **A step caught by a change:** dsh fixes a step's model when it prepares it. The panel refuses the old one and names
    the new (`now`); `gate.mjs` waits until dsh has it (`MOVED_WAIT`, 5 s; Stop ends the wait) and takes the same step
    again, subagents' too. The model before never gets the conversation's own step, not even a local one.
  - A plan whose model dsh refuses comes back as a card, in Plan, with the reason.
  - A local builder starts loading when planning starts, if `auto_start` is on. Approved too early, the card waits
    (`models.building`) and the gate stays in Plan until the model is ready.
  - Idle unload: `AgentUse` gets the task only when the local model has a part in it (`CodeState::concerns_local`: it
    works, or will build). A card left open past the idle time lets it go; Build then starts it and waits.
  - Chat on a company and Code on the local model: the core keeps a side server (`Core::local_server`), shown as a second
    line on the model card.
  - `selectModel` also saves dsh's default model into `profiles/web/cordis.patch.yml` when it's the one our patch names,
    so `home::only_limits` allows that one row (provider, model, reasoningEffort).
- **Claude 5.6** (last column `c` in `models.txt`): dsh's catalog lacks them, so the patch says they take system and
  tool changes in mid-conversation and strict tools; the start of the request, and so the cache, stays. Message threads
  are off for all of Anthropic's (`supportsMessageThreads: false`): no test can see them.
- **Tests never reach a company:** `tests/dsh/fake_vendors.py` speaks the three protocols and refuses what the
  documentation says the real ones refuse; no real key was ever tried.

## Web search (Qt app; the Code agent)
- **Shape:** `gate.mjs` registers one dsh search provider, `locallm`, always there, and the gate's patch pins it
  (`searchProvider`), so the tools offered never change in a session (the prompt cache). It passes the queries over the
  gate's socket (`type: "search"`) and `web_search::run` makes the requests: no key ever enters dsh. A key, a server or a
  change of either counts from the next search. DeepSeek's own provider stays off (`privacy.patch.yml`).
- **Order:** Tavily (a key is saved; basic search, 1 credit), then the user's SearXNG server (if set up), then DuckDuckGo.
  - Tavily is passed over only when it refuses the key or the credits are used up (then not asked for a while); a timeout or
    a 5xx is a failure. SearXNG is passed over when it can't be reached, refuses, or all its engines failed, and isn't
    asked again for 5 min. No results is an answer. A real one gives results without a host (`http:///go/v1/…`, its Brave
    engine): dropped, before the count, for every service; only such results is a failure. Suspended engines beside
    results are normal. It takes 1 to 2 s; the limit is 10.
  - SearXNG gets the desktop's language (`language=de-AT`, `en` for `C` or nothing) and the same as `Accept-Language`:
    without one it answers for the country it stands in, dates in that country's digits too.
  - DuckDuckGo has no API: its plain HTML page, one request at a time, 5 s apart. Its puzzle (HTTP 202) is a failure,
    never something to get around, and it isn't asked for 15 min after. It blocked the third of three test searches
    (2026-12-22), so Settings calls a Tavily key the dependable way. **Tests never ask it, Tavily or a public SearXNG.**
  - A failure is one message: why, don't search again for now, go on or open a known page. Searches made together that fail
    count once for the loop guard.
    While search is failing, `web_fetch` of a search engine's own pages is refused in every mode (`web_search::page_refused`):
    the model went there instead, to puzzles and menus.
- **Pages** (`dsh/page.rs`): `gate.mjs` registers dsh's fetch provider `locallm` around dsh's own `http` one and gives the HTML to
  the panel (`type: "page"`), which leaves out menus, footers, scripts and repeated links. A page over 10,000 characters
  comes in parts of about 24,000 (~6,000 tokens), cut at headings; the first says what's still to come and how to
  get it: `web_fetch` of the same address with `#part-2`, a section's own `#id`, or `#whole-page`. The last three long pages
  are kept 5 min for that. If the panel can't answer, dsh's own cut result stands. Real pages: argparse 32,505 → 24,117 characters,
  a Wikipedia article 23,183 → 25,230 (dsh's cut showed 7 % of it), GitHub's pages with their text at last. Check:
  `LP_PAGES=<folder> … write_saved_pages_as_shown` (ignored) on saved pages.
- **Secrets:** `keys.rs`, `TAVILY_API_KEY` and `SEARXNG_PASSWORD`; both count for the wall. The password is kept with its
  server and goes to no other; only over https, or over http to this computer, the local network or Tailscale (looked up,
  and the request goes to the addresses checked). No redirects. What SearXNG needs: `search: formats: [html, json]`,
  and `server: limiter: false` or LocalLM's address let through.
- **Plan mode** (`policy.rs`): `web_search` runs; `web_fetch` runs for a public address and asks for one of this computer or
  the local network, by address or by name (looked up before the answer), and for one that can be read two ways. Review and
  Turbo run both, Ask asks for both. Left: dsh looks the name up again itself, so a name that changes in between
  (DNS rebinding) gets past Plan's card.
- **Settings › Code agent › Web search** (`SettingsCode.qml`, `SettingsSearxng.qml`; `agent_prefs.rs`' `search`): the
  service used now and why, the key, the server with Test. Rows: `code_rows.rs`' `step_text`, `WebResults.qml`.
- **Tests:** `tests/dsh/fake_search.py` stands in for all three and for a page. `tests/web-search/` holds DuckDuckGo's
  real pages. In the jail a name that begins with "public." has a public address (`web_tests.rs`). A test app never asks the real
  services: `use_stand_in` is always on (`LLM_PANEL_QT_SEARCH`, else a dead port).

## Use from my other devices (Qt app and daemon)
- **Shape** (`share.rs`, run by `Core`): `Settings::share` (off by default) opens a forwarder on this computer's own
  Tailscale addresses (IPv4 and IPv6), at the profile's port, to the model on 127.0.0.1. The model server isn't touched. It works
  only while LocalLM (or its daemon) runs, and only for a local profile in use. Windows: "not available yet".
- **Where it listens:** an address in 100.64.0.0/10 counts only on Tailscale's interface (its name, or its
  fd7a:115c:a1e0::/48 address beside it); never 0.0.0.0. Only peers with a tailnet address are let in. The addresses are looked at
  every 4 s: Tailscale off, another address, a taken port are said in Settings and come right by themselves. `tailscale status --json`
  is asked for names only; nothing of Tailscale is changed.
- **The key** (`share/key.rs`): `.keys/share-key`, 0600, not an entry of `keys.json`, so it does **not** put the agent behind the
  wall (its `sudo` keeps working): it opens only the local model, which every program here reaches without a key. The word guard covers
  the file (it lies in `.keys/`), and so does the wall when another key put it up. Never in `StateView`, a log or a command line; the window
  asks for it to copy it (`Backend.shareKey`). A new key ends what is on its way.
- **What passes:** POST chat/completions, completions, responses, messages, messages/count_tokens, tokenize, detokenize; GET models. The rest is
  404. The key is looked at first (401 before the path or the body). The request is written anew with a list of headers, and
  `X-Forwarded-For`, by which Basalt takes it for a remote one (`security.remote_reason`); pictures and files must be `data:`
  (`http::fetches`, for every engine: llama.cpp would fetch them). Limits: head 32 KB in 10 s, body 64 MB, 64 connections, one request each.
- **A stopped model:** `auto_start` on: a request with the key starts it and waits; off: 503. For 30 s after the user's Stop none starts it
  (clients try again by themselves).
- **The list of models** (`serve::models`; `/v1/models` and `/v1/models/ID`) is LocalLM's own answer in every state: one row, the model in use,
  with its context as `context_length`, `max_model_len` and `meta.n_ctx`. Asking for it never starts the model nor counts as use.
  - Ready: the engine's own row (`engines_list`, 1.2 s at most: Glimmer answers nobody while it reads) with what it leaves out filled in; more
    rows than ours are dropped; an answer that can't be read, or none, gives our own row.
  - The name is `api_model_id`, always. Any other name in a request's "model" is served by the loaded model too (Basalt's `handler.py` with one model;
    Glimmer's `load_inline_model`, `inline_model_loading` off); Basalt refuses only a request that names none.
  - The context (`Core::tell_share`): while it runs, `Info::run_ctx` (what the engine said, else what it was started with, for one started by hand from
    its command line); stopped, `ModelProfile::sure_ctx`: the size picked, or the preset's. **Automatic is sure:** Fast and Low memory, all it
    chooses from, both have 262,144. If a preset it can choose ever has another context, `sure_ctx` must say `None` for it. llama.cpp may give less than it's
    asked for, so nothing is said until it's up. `Info::n_ctx` isn't it: stopped, it can still be another model's.
  - Settings shows the same two (`ShareView::model`, `context`, 0: not known), each with Copy. The daemon and the TUI show no address, so not these either.
- **Idle:** a request on its way or a recent one keeps the model (`Share::unload` holds its lock around `AgentUse::unload`: no request slips
  in between). **Other programs here** count too: `core.rs`' `Others` asks the server who uses it (`server::usage`: Basalt's
  `/metrics`, llama.cpp's `/slots`) once an idle minute and right before an unload.
- **Quitting** asks while a device's reply is on its way (`running()`'s `devices`): it ends with LocalLM even if the model is left running.
- **Tests never open the real address:** in a HOME that isn't the account's, the real Tailscale is never looked at (`tailscale::own_home`; the daemon too).
  `own_server_only` puts a stand-in in its place, loopback only. `Core::with` opens nothing: the first tick does, after the stand-in is set
  (before, a test app with the switch saved on could open the real address for about 2 s). `share::real_looks()` counts the tries; `share.txt` wants 0. `LLM_PANEL_QT_SHARE_ADDR=127.0.0.5`,
  `LLM_PANEL_QT_SHARE_STATUS=<file>` (what `tailscale status --json` says), `LLM_PANEL_QT_IDLE_MS` (the idle minute). Kit: `share.txt` and `share-glimmer.txt` (the rows as the model changes) with
  `share_client.py` (curl, and the official OpenAI and Anthropic clients from dsh's folder); drive.py's `run`, `runbg`, `ran`.

## Compaction (Chat)
- The summary's request starts exactly as the last reply's did (`api::summary_ask`, `api::Asked`): the same system
  message (memory note and artifact rule in it), thinking level and messages, then the reply's answer and
  `COMPACT_PROMPT`. So Basalt's prompt cache, which matches from the first token on, covers the whole chat. Keep it so:
  anything put into a reply's request goes into the summary's too (`Core::reply_extra`; the egui app's
  `request_reply_for` and `start_compact`).
- What the last reply was asked with is kept in memory per chat (`asked`). A local model's summary uses that system
  message and level even if the note, the instructions or Think changed since. A company's uses the level too
  (`vendor::api::summary`: another effort or thinking makes Claude's prompt cache start over, and the whole chat is paid
  for again), with the system message of now. Another profile, a chat compacted since or one not asked since the start
  gets the settings of now.
- The memory note stays out of the summary by a line in `COMPACT_PROMPT` ("Leave out the rest of the system message…"),
  no longer by leaving it out of the request. The same line has an earlier summary carried over.
- The thinking is capped at 256 tokens (`SUMMARY_THINKING`, Basalt's `reasoning_budget_tokens`, which doesn't change the
  prompt) on top of the summary's own 4,096; it's dropped from the summary and its token count. A refused (HTTP 400) or
  empty summary is asked for once more with the bare system message and thinking off. One cut at its length limit
  (`api::End`, every protocol) is never used: it's asked for once more, shorter (a company or an "Other" endpoint also
  gives it more room), and then compaction fails and the chat stays as it was. One a filter stopped fails at once.
- A reply cut at its limit keeps its text and ends as an error that says so (`End::reply`), on every protocol. The
  counts in the context meter leave the thinking out (Anthropic doesn't say how much it was: a guess by the answer).
- Check: `api::tests::a_summary_starts_with_the_last_replys_whole_prompt` renders both prompts as Qwen4's template does
  (15 cases); with `LP_PROMPT_BODIES=<dir>` it also writes the bodies, for Basalt's own encoder.

- **Code's** compaction is dsh's own request, which names no Think level, so our provider entry's (`high`) stood in and, at any other level, nothing came from
  the model's cache. `gate.mjs` gives it the session's (`sameLevel`).

## Who wrote a reply
- Chat: `Message::model` is the name of the profile that wrote it (a version its own; left out of the file when empty). `Message::by` is what a head and an
  export say: the short name, or "Assistant" for a reply from before. Never the model in use.
- Code: dsh's log says which model wrote each message (`HistoryMessage::model`, named through `models::named`); `Item::User::by` heads the turn that answers
  it, an `Item::Model` row a change within a turn, "Agent" where nobody can say.

## Old artifacts (Chat)
- Artifacts (pages, small apps and charts in a viewer window of their own) were removed on 2026-12-21 (`4313c0a`): the
  user found them a headache (the viewer's mouse wheel kept failing on the first turn). No viewer program, cards,
  switch or prompt rule are left.
- Chats made while they existed (from 2026-12-20) can hold `<artifact id="…" type="…" title="…">…</artifact>` blocks
  in `Message::content`; they load and go to the model as they are. `old_artifacts::to_markdown` shows each block as
  a bold title (" (unfinished)" for a cut-off one) and a fenced code block in its language. Chat (`md::reply`, cached
  by the reply's text), Copy, Ctrl+Shift+C and Export Markdown use it. A fence around a block is dropped; a block
  further inside a code block (an example) stays as it is.
- An `"artifacts"` key in `panel-state.json` stays in `Settings::extra`, unused. A viewer left in `~/local-llm/bin`
  (`llm-panel-viewer`, `.exe` on Windows) and its data folder `~/local-llm/viewer/` can be deleted; nothing uses them.
- The Qt app (`qt/`, not shipping yet) keeps artifacts, in its own window (the owner's choice; see "Qt app"). It reads
  the blocks with the same `old_artifacts::split`, and its pages come from the viewer's page code and libraries, moved
  to `qt/src/pages.rs`, `qt/src/assets.rs` and `qt/vendor/`.

## Paste (Chat and Code)
- Ctrl+V in Chat's composer attaches a copied image (as `pasted image.jpg`) or copied files (as a drop does); text
  pastes as before. `App::raw_input_hook` takes the paste events before the composer sees them (`PasteIn`,
  `take_pastes` and the rest of the "paste" part of `app.rs`). Not in Compare. The Code screen's composer takes them
  too, as pictures (`To::Code`, `code_paste`; see "Pictures" under Code screen).
- egui-winit reads the clipboard on Ctrl+V itself and never passes the key on: text becomes `Event::Paste`, no text
  `Event::PasteImage` (attached). Text that only names what was copied (links, paths, `file://` URIs: Firefox's Copy
  image, GNOME Files' Copy) makes LLM Panel read the clipboard through arboard and attach the files or image instead; a
  Ctrl+V that brought nothing (Explorer's files, an image from a GTK 4 app on X11, which answers the request for text
  with empty text) is read as V goes up. Ctrl+Shift+V reads it too. Reading and converting run on a worker thread;
  `store::image_attachment` puts transparency on white, scales to 1280 px at most and stores a JPEG.
- On GNOME arboard reads the clipboard through Xwayland (mutter has no data-control protocol), so without Xwayland only
  text pastes. On X11, arboard gives up after 4 s on a PNG over ~16 MB from a GTK 4 app (sent in parts); the same
  image through mutter reads in under 0.2 s.

## Code screen
- **Engine:** jcode **v1.11.5** (MIT, github.com/1jehuang/jcode). In `~/local-llm/jcode/`, `dist/` holds the binary,
  `home/` is `JCODE_HOME`, `run/` holds sockets and the gate. Protocol notes and gotchas are in
  `~/local-llm/jcode/README.txt`.
  - **LLM Panel's build:** v1.11.5 with two patches (`packaging/jcode/`; `build.sh` builds it into
    `~/local-llm/jcode/build/out/`): `JCODE_DISABLE_PROJECT_MCP` (start no servers from a project's own files) and
    `JCODE_OPTIONAL_FUTURE_WORK` (`todo` can finish a plan without `future_work`; the loop guard stays). The `.bin` needs
    glibc 2.44. `BUILD-INFO` ends with the `sha256sum` lines of both files.
  - At each start, `jcode::refresh_from_bundle` looks for the build beside the panel's binary (`jcode/`), then in
    `build/out/`. If `dist/`'s `BUILD-INFO` differs, it copies the build in (sums checked, `--version` must run here) and
    swaps `dist/` whole, by rename. A build that fails stays out and the installed jcode is kept.
  - The Install button installs that build too, and downloads the official release (pinned by size and SHA-256) only
    when there's none.
  - **Windows:** `packaging/jcode/build-windows.sh` cross-builds the same patched source into
    `~/local-llm/jcode/build-windows/out/`: `jcode.exe` and `jcode-harness-api-bridge.exe` (static CRT), `LICENSE`,
    `BUILD-INFO`. jcode's `api-bridge` command is Unix-only, so on Windows the panel starts `jcode.exe serve`, then the
    bridge. Their sums are compiled into `llm-panel.exe` (`LLM_PANEL_JCODE_SHA256`); Windows never downloads jcode.
  - The official release can't skip a project's MCP files. `project_switch_works` checks at each start
    (`mcp list --json` in a throwaway home, ~100 ms); with such a jcode, a session in a project whose files name MCP
    servers starts only once all of them are allowed.
- **Each start:**
  1. put LLM Panel's build in place (above); rewrite jcode's `config.toml` (`context_window` = the server's real `n_ctx`
     from `/props`, reasoning high) and `prompt-overlay.md` (the memory note);
  2. link the gate (hard link, else reflink, else one copy per version);
  3. run the gate **self-test**;
  4. open the approval socket and start the reaper;
  5. start `jcode api-bridge` (own process group, cleared env, telemetry off). `jcode::KEEP_ENV` is all it keeps; on
     Linux that includes the desktop session (`DISPLAY`, `WAYLAND_DISPLAY`, `XAUTHORITY`, `DBUS_SESSION_BUS_ADDRESS`,
     `XDG_SESSION_TYPE`, `XDG_CURRENT_DESKTOP`), so the agent's commands can reach the user's desktop. Nothing that
     can turn the gate off comes in (a test pins the list).
  Before each session the panel writes `$JCODE_HOME/mcp.json` (see "MCP" below).
- **Approvals:** jcode's `pre_tool` hook runs `llm-panel jcode-gate`, which asks the panel over its socket.
  - jcode runs the tool on exit 0 and blocks it on exit 2. **Any other outcome counts as allow**, so the gate exits 0
    only on an explicit allow and 2 on everything else.
  - The panel refuses to start jcode if the self-test fails. Never weaken this.
  - The gate waits up to 24 h for an answer (`ANSWER_WAIT`), then says no itself: "Nobody answered the approval card
    for a day, so this tool call was not run." jcode's own limit for the hook (`JCODE_HOOK_PRE_TOOL_TIMEOUT_MS`,
    `HOOK_TIMEOUT_MS`) is a year, because jcode runs a call whose hook times out: keep the gate's limit far below
    jcode's.
  - **Backstop:** when jcode starts, the panel notes the gate file (identity, size, mtime, mode; not ctime, which a
    rebuild's hard link moves) and looks at it every 250 ms (`GateMark`, `Live::check_gate`). If it's removed or
    changed, the panel stops jcode ("The coding agent stopped", with the reason) and every waiting call gets a no. Try
    again puts the gate back.
- **Approval modes:** a chip next to Think picks one per project folder (`Settings::code_modes`; Ask when unset). A
  change applies from the next tool call. Read-only tools never ask, in any mode.
  - **Ask** (default): bash, edit, write, apply_patch, MCP tools and unknown tools ask.
    - "Always allow" covers edits in the project, one exact command (in dsh: in the project's own folder only,
      `policy::at_home`), or one MCP tool. It's kept per jcode session in
      `~/local-llm/jcode/approvals.json`, which is ignored if others could write it.
    - An edit outside the project or in LLM Panel's own folder asks with its reason (`guard::still_asks`) and no Always
      allow, and Always allow on another card doesn't let it, or any waiting call that asked with a reason, through.
    - The rules are listed under the shield in the top bar, each removable. They apply only in Ask.
  - **Review:** nothing asks; the user reviews the changes when the task ends.
    - `review.rs` snapshots the project before each task, in `~/local-llm/code-review/<name>-<hash>/`.
    - When the task ends or stops, a panel lists the changed files with diffs, changes made by commands included.
      Accept / Reject work per file or for all.
    - Reject puts the file back byte for byte, or takes it out of the project if the agent created it. Git is never
      touched. A folder goes only if it's empty. What was there goes to the store's `rejected/<date-time>/` first
      (kept 30 days; the toast names the folder); if it can't be kept, the file stays as it is.
    - Reject writes only over the version that was listed (`Change::mark`: size, times, inode, looked at just before
      the write). A file changed, removed or made since stays, and the user is asked about the version there is now
      (`review::Refused::Changed`; for several files, a toast). `Job::Reject` carries each file with its mark.
    - It never writes through a link: under a folder that became a link or a file, Reject refuses. The project's own
      links are watched as links and come back as links.
    - A store whose `state.json` can't be read is renamed `<store>.unreadable-<time>`, never written over.
    - A file there before the task but not watched (ignored by git, or in a `SKIP_DIRS` folder) is never taken for one
      the agent created, even when the task makes git see it (`review::State::unwatched`, `skipped`). It isn't listed,
      so a change the agent makes to it isn't either.
    - Picking Review during a task takes the snapshot first, also while a new session's first message waits for its
      session; the gate hears Review once it's taken. A task that already has its snapshot keeps it when Review is
      picked again. A snapshot sends only its own message (`Then::Send(id)`).
    - The next message tells the agent which files were rejected: the session whose task changed them
      (`State::by`), also after the screen was left, another session or a restart (`unheard.json`).
    - **Whose change is it?** (`review::Trace`, kept by `CodeState` while a task is reviewed, a copy in the store's
      `trace.json`): each file the agent's edits wrote, as they left it, and when its commands, MCP tools, subagents
      and terminals ran (`code_state::reach`: a new tool that can change files must count there). A change this
      doesn't explain gets a `review::Doubt` and the tag "yours?" ("terminal" for the terminal's, below): Reject all
      leaves it, rejecting it asks first. A doubt stays, over restarts too, until the file is accepted or rejected.
      The words (`Doubt::why`, `banner`) are the engine's, for both apps.
    - At quit `CodeState::end_review` lists the task's changes once dsh has ended (4 s at most). After a crash, or if
      that wasn't enough, the next Load does (`Store::finish_unseen`), and what the trace can't vouch for is "yours?".
    - Files over 8 MiB (`COPY_CAP`) can't be rejected. Projects with more than 50,000 files can't use Review.
    - **The terminal during a task:** if the user used the Code screen's terminal while a reviewed task ran (Enter, a
      paste or Run, or a command still running at the start or end), changed files that none of the agent's edit, write
      or apply_patch calls named are tagged "terminal": they may hold the user's own work. Reject all leaves them, and
      rejecting one asks first ("Reject anyway"). The tags are kept over a restart. Files the agent changed through bash in such a task are tagged too
      (the safe side). Without terminal use, nothing changes.
  - **Turbo:** nothing asks.
  - **Plan:** read-only. The agent looks around, asks questions and proposes a plan; nothing changes until the user
    approves it. Shift+Tab turns it on and off (back to the mode before it), anywhere but in the terminal.
    - The gate (`jcode::plan_verdict`) runs read, agentgrep, todo, jcode's `mcp` list/search and LLM Panel's own tools.
      `bash` runs only when `guard::read_only_command` passes every command in the line: a strict allowlist (`ls`,
      `cat`, `head`, `wc`, `grep`, `rg`, `find` without actions, `git status/log/diff/show/…`, `tree`, `jq`…; on Windows
      `dir`, `type`, `findstr`, `where`, read-only `git` and PowerShell `Get-ChildItem`/`Get-Content`/`Select-String`…).
      No redirection but to `/dev/null` or `NUL`, no substitution, expansion, background `&` or shadowing `.bat`, and
      no `printf` options (`printf -v` sets variables: PATH, GIT_CONFIG_*, bash's `BASH_CMDS`). On Windows also no
      `""` (git and PowerShell read it as a quote where cmd.exe saw two), no paths on other computers (`\\host\share`,
      `//host`), and a `cd` must name one folder; a `.bat` is looked for in every folder the line may run in (a `cd`
      that fails leaves cmd.exe where it was). Every other call gets exit 2 and a message saying Plan mode is
      read-only, not to retry, and to call `present_plan`. Always-allow rules don't apply; Plan never shows an
      approval card.
    - Limits: git trusts the project's own `.git`: its config can name programs (fsmonitor, textconv, a diff
      driver), and on Windows a `.git` file can point to another computer. That holds in every mode and in jcode's own
      `git status` too. A partial clone fetches missing objects when read.
    - Each message sent in Plan mode ends with `plan::NOTE` (the agent is planning); the transcript leaves it out.
    - **Questions and plans:** LLM Panel's own MCP server, `llm-panel jcode-mcp` (run from the gate's copy), is in every
      session as `llm_panel` (`shared: false`; `timeout_secs: 86400`, since jcode's default is 30 s). Its tools,
      `ask_user {question, options?}` and `present_plan {plan}`, run in every mode without asking. Each call goes to the
      panel's plan socket (`<socks>/plan.sock`, `LLM_PANEL_PLAN_SOCK`); the panel matches it to the call the gate let
      through and shows a card, and the user's answer is the tool's result. `present_plan` outside Plan mode answers
      "carry on". The name `llm_panel` is kept free: a user's or project's server of that name is renamed.
    - Question card: a button per option (keys 1–9), or an answer typed in the composer (Enter).
    - Plan card: the plan; Build in Ask / Review / Turbo (keys 1–3; default: the mode before Plan, Ask after a
      restart); **Build it** (Y) sets the project's mode, tells the gate, then answers, so the agent builds in the same
      session (Review takes its snapshot first); **Keep planning** (N) sends back what's typed, or with nothing typed
      the agent waits for the next message.
    - Stop, the turn's end and quitting answer an open question with an error, so the call never hangs.
  - **Screenshots:** the same server's third tool, `screenshot {delay_seconds?}` (0–30; a bad value is refused before
    the panel hears of it). The panel process takes the whole screen, every monitor (`shot.rs`, `platform::screen`), and
    saves `~/local-llm/screenshots/screenshot-<date>-<time>.png` plus a `-small.png` copy, long side 1,568 px (folder
    0700, files 0600, never overwritten, the newest 20 pairs kept). The answer gives both paths. jcode turns an MCP
    image into the text `[Image: …]`, so the agent sees the picture by calling `read` on the small copy: jcode attaches
    a PNG it reads, and `read` never asks.
    - Ask mode asks first: "Allow a screenshot of your screen?" with no JSON, and Always allow covers the session.
      Review, Turbo and Plan take it without asking. The row has a camera, then "your desktop may ask you to allow
      it" while it may (`shot::phase`), "in N s" counting down the delay, and the small copy as a thumbnail. Stop, the turn's end and quitting answer the call at once.
    - How, by session (`screen::methods`, from `XDG_SESSION_TYPE`, `WAYLAND_DISPLAY`, `DISPLAY`). Wayland: the
      compositor's screen copy (`ext-image-copy-capture-v1`, else `wlr-screencopy`; Sway, Hyprland, river, labwc, niri,
      COSMIC; asks nobody), then the XDG desktop portal (GNOME, KDE); never X11 there. X11: the root window (x11rb,
      `GetImage` in strips), then the portal. Windows: GDI `BitBlt` of the virtual screen, per-monitor DPI aware.
      The portal is reached with our own small D-Bus client (`screen/dbus.rs`), no D-Bus crate.
    - The portal asks once and keeps the answer (permission store, table `screenshot`) under the app id it gives
      LLM Panel: `llm-panel` when started from the launcher (systemd scope `app-gnome-llm\x2dpanel-….scope` and
      `llm-panel.desktop`; `portal::own_app_id` works it out the same way), else the empty id every unnamed app
      shares. GNOME 51 asks "Allow LLM Panel to Take Screenshots?" (Deny has the focus) **only while LLM Panel's
      window is in front**; from behind another window it says no without asking or keeping anything, and the agent
      is told to have the user click LLM Panel and call again. So a screenshot with a delay asks first, at once,
      while the user is still in LLM Panel (`screen::would_ask`), then waits and takes the picture. A kept "Deny" gets
      the agent the `busctl … DeletePermission` command that makes the desktop ask again, to run only if the user
      asks.
    - Stopped while GNOME's question is up, the question stays up: xdg-desktop-portal 1.22 doesn't pass
      `Request.Close` on to it, so the request is left open, and the picture a late "Allow" still leaves is removed by
      a thread that waits for it (an hour at most). GNOME's files (`~/Pictures/Screenshot.png`, `-1`, …) are removed
      once read.
    - Checked on private displays only: GNOME 51's portal (allow, deny, kept deny and its reset, not in front, Stop),
      X11 on Xwayland, GDI under Wine, the whole call on the Code screen with a stand-in model. The compositor path
      (Sway and the like) only against a fake compositor that speaks the Wayland wire protocol over a socket pair
      (`wayland.rs`'s tests: wlr-screencopy v1–3 and ext-image-copy-capture, a HiDPI monitor beside another, copies
      flipped or turned, padded rows, a size change mid-copy, refusal and the fallback, no answer, Stop), never a
      real one: no such compositor is installed. KDE's portal only through the portal tests' stand-in; macOS is out
      of scope.
  - **What asks in every mode:** in Review and Turbo, `guard::still_asks` still asks, with its reason on the card and no
    Always allow:
    - `sudo`, `doas`, `pkexec`, `su` and `run0`;
    - `git push`;
    - recursive deletes outside the project, of the project itself, or of an unknown target;
    - edits outside the project (`link/..` counts where Linux puts it: after following the link; Windows keeps the
      text-only `..`, as Win32 does);
    - any command or edit that names a path in LLM Panel's own folder `~/local-llm` (the gate, jcode's settings,
      `mcp.json`, `approvals.json`, Review's copies, the scripts and programs the panel runs), or runs there; a
      redirection's file and the part after a word's `=` count (`guard::panel_risk`). A project kept in that folder
      (`~/local-llm/panel-rs`) is the user's, but not one under `~/local-llm/jcode`. Words only: code inside
      `python -c`, `node -e` or a script the agent wrote isn't read (the backstop covers the gate, not jcode's
      `config.toml`);
    - what runs a command outside the agent (`systemd-run`, `flatpak-spawn`);
    - a command the guard can't read (a program or script only the shell will know);
    - any tool that isn't jcode's own file or command tool and isn't an MCP tool (MCP has its own policy, below).
  - **How a line is read** (`guard/shell.rs`, not cmd.exe's): keywords, blocks, functions, `case`, `$( )`, here-documents
    fed to a shell, `sh -c`, `eval`, `find -exec`, `xargs` and the like, down to each program. It keeps every folder the
    line may be in (a `cd` may fail) and every value a variable may have. `See` is what looks at the programs: `Risk`
    (what asks) and `Reach` (the keys). A new shape goes into `no_shape_of_a_line_hides_what_asks`; an everyday line
    that asked wrongly into `everyday_lines_dont_ask`.
  - Not on the list: `git clean` and `rsync --delete` outside the project, script files, other languages' code.
- **Clean-up:** `llm-panel jcode-reaper` kills the instance's processes when the panel quits or dies. jcode's daemon also
  exits ~2 s after the panel dies, because it runs in temporary-server mode with the panel as its owner.
  - Apps the desktop's launcher started for the agent (GLib's, behind `xdg-open` and `gio open`; it sets
    `GIO_LAUNCHED_DESKTOP_FILE`) are the user's: the reaper and the sweep of strays leave them. Not KDE's launcher, nor
    a program started directly in the background; on Windows the job object still ends everything jcode started.
    jcode and the MCP check start with a cleared environment, so their own processes never carry the variable. Tests
    whose processes stand in for jcode's commands clear it (a test run from a desktop-launched app inherits it).
- **MCP** (`mcp.rs`, `mcp_page.rs`; Code screen only):
  - Only servers set up in LLM Panel reach jcode: the user's list `~/local-llm/mcp.json` (Claude's `mcpServers` format;
    `"disabled": true` turns one off), plus a project's own servers the user allowed. `JCODE_DISABLE_CLAUDE_MCP=1` stays:
    Claude Code's servers come in only if the user adds them on the MCP page.
  - Before each session the panel writes `$JCODE_HOME/mcp.json` (`shared: false`, short names mapped back to their
    origin) and runs jcode with `JCODE_DISABLE_PROJECT_MCP=1`. jcode offers each server's tools by name
    (`mcp_tools = "eager"`) and sends `mcp_ready`; `list_tools` answers "Session is busy" during a turn, so the panel
    asks again at `turn_done`.
  - **A project's own servers** (`.mcp.json`, `.jcode/mcp.json`, `.claude/mcp.json`): a card asks the first time the
    project is opened ("Allow it" / "Don't allow"); nothing starts before the answer. Answers live in
    `~/local-llm/mcp-projects.json` (mode 600) with a fingerprint of what each server runs, so a change asks again.
    A server not allowed is listed on the MCP page with its switch off, and can be turned on there. The project's files
    are never edited; files that can't be read or parsed start nothing.
  - **Gate policy** (`jcode::mcp_check`, decided before the modes' list): a tool of a server given to the session and on
    follows the mode (Ask: a card with Always allow per tool; Review and Turbo: runs). Tools of any other server, a
    server turned off, and managing servers through jcode's `mcp` tool are refused. `mcp` search/list run freely. A
    call that names the tool as `mcp__<server>__<tool>` counts as `<tool>` (`mcp::call_tool`). A tool name that fits
    two server names (`mcp__llm_panel___x`: `llm_panel`'s `_x` or `llm_panel_`'s `x`) belongs to the longer name
    (`mcp::tool_server`).
  - **The MCP page** ("…" menu → MCP servers…, or the plug in the top bar): Installed (switch, Check, edit, delete, Add
    server, Paste JSON, and This project), On this machine (other apps' settings, read only, to copy: Claude Desktop,
    Claude Code, Cursor, VS Code, OpenCode, Windsurf, Codex…), Catalog (the official MCP Registry, fetched only when the
    tab is opened; Install shows the command and asks first). Check runs `jcode mcp test` once, in a private home.
- **Terminal** (`terminal.rs`): a panel under the composer, toggled by the top-bar button, Ctrl+` or the "…" menu. It runs
  the user's shell (`$SHELL`, else passwd, else `/bin/sh`) in the project folder on its own PTY, with colours, resizing,
  5,000 lines of scrollback, Ctrl+C to the shell and Ctrl+Shift+C/V to copy and paste.
  - Run: a per-project command (`Settings::code_run`), asked the first time with a guess from the project's files.
    "Open in system terminal" starts the desktop's terminal there. The height is `Settings::term_height`.
  - No approvals: it's the user's terminal. While it has focus, keys go to the shell, except Ctrl+1, Ctrl+2 and Ctrl+`.
  - It ends when the project changes or the panel quits: a hang-up, then SIGKILL after 2 s; if the
    panel dies, a small `sh` script (`platform::term::Watch`, waiting on a pipe from the panel) does the same, since
    the kernel's hang-up alone leaves a program that handles SIGHUP running (on Windows: a job object). What was
    detached on purpose (`nohup`, `setsid`) stays. The PTY, spawning and kill code is in `platform::term`; the shell's life, its
    input bytes and their tests are the engine's `term_core`, shared with the Qt app.
  - The shell doesn't get LLM Panel's own variables (`LLM_PANEL_…`, among them dsh's marks, and
    `QTWEBENGINE_CHROMIUM_FLAGS`): on Linux it starts through `env -u`. A program can't read the clipboard (OSC 52 `?`
    gets no answer); it can still set it, as in egui before.
- **Memory:** with Chat's memory switch on, the note (`memory::for_prompt`, 2,048 tokens at most) goes into jcode's
  system prompt through `$JCODE_HOME/prompt-overlay.md`, rewritten at each start. jcode's own memory is off
  (`[features] memory = false`, `memory_sidecar_enabled = false`). The "…" menu has the switch and "Edit memory…".
- **Pictures** (`code.rs` "pictures", `agent.rs`, the "paste" part of `app.rs`): the composer takes pictures, sent
  with the message so the model sees them.
  - In: Ctrl+V (a screenshot, a copied picture, copied files), the paperclip (a dialog for pictures), or a drop (X11
    and Windows; winit has none on Wayland). Copied or dropped files that aren't pictures go into the message as their
    paths, each on a line of its own; copied files with no picture among them paste as text, as before. A dropped
    folder still opens as the project. Pictures become JPEGs of 1,280 px at most (`store::image_attachment`, on a
    worker thread; a chip with a spinner meanwhile), shown as 48 px chips with a cross (a very wide or tall one shows
    its middle). Enter while one is still being made sends once it's in.
  - Out: `send_message` and `soft_interrupt` (steering) carry `images: [[mime, base64]]`. jcode keeps them in the
    session and sends them with every request as `image_url` data URLs (the model's `input = ["text", "image"]` in
    jcode's config). A message of pictures alone goes with the text "See the attached picture." ("…pictures."): jcode
    keeps no transcript row, so no place for its pictures, for a message without text. The transcript hides that text.
  - The transcript shows them above the message, 160 px high as in Chat; a click shows one big (Chat's viewer). On
    resume they come from jcode's history (`images`: those from `user_input` anchored to the n-th user prompt;
    `agent::place_images`). Rewind puts the message's words and pictures back in the composer (no longer LLM Panel's
    Plan-mode or rejected-files notes).
  - An answer to the agent's question or plan is text: pictures stay in the composer for the next message, with a line
    saying so.
- **Features:** project picker, sessions (resume, rewind, undo rewind, compact), steering (Enter), Stop (Esc), the Think
  level chip, the approval modes, plan checklist, diffs with line numbers, context meter, "Not finished" calls on resume,
  pictures in messages, and a clean stop when the model is stopped mid-task.
  - Stop before the message reached the agent (Review's snapshot, or jcode making the session) puts its words, before
    anything typed since, and its pictures back in the composer.
  - Try again (after the coding agent stopped) puts the session shown back on once the new engine is up; with MCP
    servers waiting for an answer, it leaves the screen instead.
- **jcode quirks:**
  - One session per connection: jcode ties a harness connection to the first session created or attached on it, and
    a later `create_session` there hands that session back, even after `detach_session`. So the client opens a fresh
    connection for each new session (`Live::reconnect`, as jcode's own desktop does), closes the old one and drops
    what it still sends. Resuming attaches on the current connection: jcode moves it to that session.
  - While a resumed session is still loading, jcode answers its model catalog from the connection's provider, so it can
    report the Think level of the session the connection had before as the resumed one's. So `CodeScreen::effort`
    takes jcode's reports only for a session the screen has already given its level.
  - Replies can arrive out of order. rewind, attach and set_reasoning_effort hold back the session's next commands.
  - `cancel` doesn't kill running commands, so Stop also kills the daemon's non-gate children.
  - Rewind's `message_index` is the number of messages to keep (user and assistant rows of the history), 1 at least:
    jcode refuses 0 ("Invalid message number: 0. Valid range: 1-N"), so nothing in jcode takes back a session's
    first message (its own `/rewind N` starts at 1; to start over it has `/clear`, a new session). So "Rewind last
    turn" on a first turn starts a new session, as New session does, with the message's words and pictures in the
    composer; the old session is left as it was (Resume session lists it, and Undo rewind resumes it). A row that only
    labels a tool's picture never counts as the user's message (`HistoryMessage::is_prompt`), though LLM Panel's
    build of jcode doesn't list those rows. A rewind jcode still refuses reaches the screen as
    `agent::REWIND_REFUSED`: the words and pictures leave the composer again and a line says "Couldn't rewind: …
    Nothing was removed."
  - `compact` refuses at ≤10 messages or low context use, and a manual compact only acknowledges the request: the
    screen rereads the history.
  - Strip the U+2063 reasoning markers, and filter `list_sessions` by `working_dir`.
  - Don't rename sessions: that stops jcode's own naming.
  - Never `set_model` anything but `qwen4-unbound`.
  - Run with `JCODE_NO_TELEMETRY=1 DO_NOT_TRACK=1 JCODE_NO_AUTO_UPDATE=1` and `--no-update`.
  - Run with `JCODE_DISABLE_CLAUDE_MCP=1`. It keeps out Claude Code's MCP servers, which belong to other apps and can
    include paid services. While `JCODE_HOME` is set, jcode reads Claude Code's `.claude.json` from
    `$JCODE_HOME/external/`.
  - Run with `GIT_OPTIONAL_LOCKS=0` and git's `diff.autoRefreshIndex=false` (through `GIT_CONFIG_*`). Without them,
    jcode's `git status` and `git diff` rewrite the project's `.git/index`. Also `safe.bareRepository=explicit`: a
    bare repository committed inside a project isn't used unless named with `--git-dir` (its settings could run
    programs from `git log`).
  - The model is offered only the tools in `config.toml`'s `[tools] enabled` list: read, write, edit, apply_patch, bash,
    agentgrep, todo and mcp (with `mcp_tools = "eager"`, each server's tools by name too). The official jcode starts the
    MCP servers in a project's `.mcp.json`, `.jcode/mcp.json` and `.claude/mcp.json` with no way to turn that off;
    LLM Panel's build adds `JCODE_DISABLE_PROJECT_MCP`.
  - The official `todo` tool refuses to complete the last item without `future_work`, and Qwen can retry that forever:
    - LLM Panel's build makes it optional (`JCODE_OPTIONAL_FUTURE_WORK=1`, set by the panel);
    - the system prompt still asks for it (`[]` if nothing is left), without saying the call fails;
    - the loop guard in `code.rs` stops a turn when the same call fails the same way 3 times in a row (`STUCK_AFTER`;
      for a command, the command must match too). It leaves one row and one amber line.
  - `system-prompt.md` in `JCODE_HOME` is written when it's missing or still one of the panel's earlier versions
    (`OLD_SYSTEM_PROMPTS`); one the user changed is kept. When you change `SYSTEM_PROMPT`, add the old text to
    `OLD_SYSTEM_PROMPTS`.
- **Known limits:**
  - After Stop, jcode records the killed command as a success, so it shows "Ran" on resume.
  - A command running when the panel is killed keeps going until it ends.
  - Right after a manual Compact, a resumed session shows the old size until the next reply.
  - With the official jcode (no `JCODE_OPTIONAL_FUTURE_WORK`), the model in Turbo sometimes never sends `future_work`;
    the loop guard then stops the turn after the work is done, with no final answer.
  - Rewinding a session's first turn leaves the old session behind (jcode can't empty a session): sent again, the
    message makes a second session with a similar name in Resume session. The first turn's Always-allow rules stay
    with the old session.
  - An approval card left open for more than 24 h stays on screen after the gate said no; answering it then does
    nothing.
  - In Ask, an exact Always-allow command rule still applies to a command that names `~/local-llm` (the user chose that
    command).

## Build, test, install
- Build: `cargo build --release`. Expect 0 warnings.
- Test **only under a fake HOME**:
  `env HOME=$TMP CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup XDG_RUNTIME_DIR=$TMP cargo test --release --workspace`
  (as of 2026-12-23: 961 passed, 17 ignored: 33 unit tests in the egui
  app, one ignored (the terminal's memory use, run by hand); 519 in the engine, five ignored (among them
  `dsh::tests::write_a_launch`, under Platform, and `a_disk_that_fills_up_during_a_reject`, which wants two small
  disks: `LLM_PANEL_SMALL_DISKS=<store>:<project>` on bwrap's `--size N --tmpfs`); 176 in the Qt app, three ignored (`standalone.rs` writes the canary page;
  `time_a_streamed_word` and `what_streaming_code_costs`, by hand), its chat backend's (`qt/src/session.rs`) each in a
  child process; 11 in `locallm` (the TUI's), 3 in `cli/tests/command.rs` and 2 in `cli/tests/install.rs`; 40 in `tests/jcode_gate.rs`, 31 in
  `tests/plan_mcp.rs`, 41 in `tests/platform.rs` (one ignored: a real screenshot, below), 2 in
  `tests/platform_boundary.rs`, 11 in `tests/vendors.rs` (Chat's requests against `tests/dsh/fake_vendors.py`) and 65 in
  `tests/dsh_engine.rs` (two ignored; the real dsh, run in the jail by `tests/dsh/run-engine-tests.sh`; without the jail
  they pass without doing anything). `LLM_PANEL_DSH_TEST_OUT=<repo>/target/dsh-engine-test-<n>` gives a part of the jail
  suite a folder of its own, so parts run side by side (keep that name: some tests check it); run
  `leaving_with_nothing_running…` alone). `LLM_PANEL_DSH_TEST_KEY=1` runs them with a key saved, so behind the wall:
  run both ways after a change to how dsh starts. `run-engine-tests.sh --scopes` runs them against the user's systemd,
  outside the jail (one at a time, about 5 min). Without `--workspace` the engine's and the Qt app's don't run.
  Keep `XDG_RUNTIME_DIR` short (the Qt app's session tests put sockets under it, and a socket's path is limited to
  about 100 bytes: under a worktree's `target/` the window test fails with "the first window opens"). The
  platform layer's own tests run in each test program that includes it. The Qt app needs Qt 6's development files
  (qt6-base, qt6-declarative, and for its default build qt6-webengine with qt6-webchannel and qt6-positioning).
  - The two Code screen `try_again` tests only do something with `LLM_PANEL_CODE_MOCK=1` (without it they print "left
    out" and pass, since Try again would start the real jcode): `LLM_PANEL_CODE_MOCK=1 cargo test --release try_again`
    under the same fake HOME.
  - Leave `TMPDIR` short or unset: with a long one, jcode's tests can collide (`AddrInUse`).
  - Known flaky, rarely: `llm_panels_build_of_jcode_replaces_another_once_and_only_whole` ("didn't answer
    --version"). `a_lock_keeps_its_file_readable` was (a flock outlives its close while another test's child process
    holds it between fork and exec); it now waits up to 2 s for that (`fbbe0fa`).
- A real screenshot, by hand, of a private display only (never the user's screen):
  `env -i HOME=… XDG_RUNTIME_DIR=… WAYLAND_DISPLAY=… DBUS_SESSION_BUS_ADDRESS=… LLM_PANEL_SHOT_TEST_OUT=/x/shot.png
  <tests/platform's program> --ignored --exact screenshot_of_the_display_the_environment_names --nocapture`
  (`LLM_PANEL_SHOT_TEST_STOP_AFTER` / `_LINGER`: Stop after n s, keep running n s). For GNOME's portal, run it in a
  scope named like the launcher's (`systemd-run --user --scope --unit='app-gnome-llm\x2dpanel-<n>'`) with a window
  whose app id is `llm-panel` in front; a private session's store is read and reset with
  `busctl --address=<its bus> call org.freedesktop.impl.portal.PermissionStore …`.
- Windows cross-build (cargo-xwin, MSVC; Microsoft's CRT and SDK are cached in `~/.cache/cargo-xwin`):
  `XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64 CARGO_BUILD_RUSTC_WRAPPER= CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static -C link-arg=/ignore:4099" cargo xwin build --release --target x86_64-pc-windows-msvc`
  (and `cargo xwin check --all-targets`; add `--workspace --exclude llm-panel-qt` for the engine: the Qt app needs Qt
  for MSVC, see "Qt app"). Expect 0 warnings.
- Windows tests under Wine: `cargo xwin test --no-run …`, then each test program in a Wine prefix of its own (never
  `~/.wine`) as `wine cmd /c "set HOME=<scratch folder>&& <program>.exe"`: Wine doesn't pass the Unix `HOME` on, and
  without it the tests use `\tmp\local-llm`. Last run on main `c8e7b4f` (v0.3.0, 2026-12-20, twice): 198 unit tests, 10 gate,
  5 plan_mcp, 12 platform (plus the GDI screenshot by hand, `DISPLAY` on a private Xwayland), 2 boundary, 13 viewer.
  The audit fixes merged after it ran there one branch at a time, not yet together (the platform fixes: 198 unit, 10
  gate, 5 plan_mcp, 15 platform, 2 boundary, 13 viewer; agent safety: 205 unit, 10 gate, 5 plan_mcp).
  `platform::sys::under_wine()` leaves out what Wine does differently (paths keep the case they were typed in; ACLs a
  Unix mode can't hold). Shutting a socket down from another thread doesn't wake a read blocked on it on Windows or
  under Wine, so nothing may count on that: `api.rs`'s requests run under `unless_cancelled`, which returns on Stop
  without waiting for the read, and the cancel tests run under Wine too. The window opens under Wine on the private
  headless display (its Xwayland, software GL: `LIBGL_ALWAYS_SOFTWARE=1` and Mesa's EGL and GLX), with the test hooks
  (earlier tries found no OpenGL context). To send from it, use a remote profile: Wine can't see the model server's
  Linux process.
- Never write the real `~/local-llm/panel-state.json`, `chats/`, `memory.md`, `mcp.json`, `mcp-projects.json` or
  `jcode/home` from tests. Run test instances beside the user's with `LLM_PANEL_SOCK` / `LLM_PANEL_DAEMON_SOCK`.
- Test hooks (env vars):
  - `LLM_PANEL_SHOT`: screenshot, then quit. `LLM_PANEL_DELAY` and `LLM_PANEL_OPEN` go with it.
  - `LLM_PANEL_PROMPTS`: steps joined with `|||`.
  - `LLM_PANEL_CODE_MOCK`, `LLM_PANEL_CODE_DEMO`, `LLM_PANEL_CODE_SPEED`: the scripted engine.
  - `LLM_PANEL_JCODE_LOG`: frames and gate decisions.
  - `LLM_PANEL_APPROVAL_SOCK`, `LLM_PANEL_PLAN_SOCK`.
  - `LLM_PANEL_TEST_BROKEN_GATE`: the self-test must refuse to start.
  - `LLM_PANEL_MCP_CATALOG`: the Catalog tab reads the registry's answer from this file instead of the network.
- Chat steps (`ART:`, named for the artifacts they were made for): `FAKE:<file>` (a reply streamed from a file without
  the model: the user's line, `---`, the reply), `WAIT:idle`, `SLEEP:<s>`, `SHOT:<png>`, `STATE:<label>` (this window's
  focus, to stderr).
- Windows for screenshots when the monitor is off (all DRM connectors disconnected, nothing paints): a private headless
  GNOME compositor, software-rendered, so it takes no GPU memory:
  `dbus-run-session -- sh -c 'mutter --headless --wayland --no-x11 --virtual-monitor 1440x900 --wayland-display lp-x & …'`
  with `WAYLAND_DISPLAY=lp-x GDK_BACKEND=wayland LIBGL_ALWAYS_SOFTWARE=1` for the programs. Mutter's RemoteDesktop
  D-Bus API on that private bus gives a virtual keyboard and pointer for focus tests.
- Memory and search steps: `REMEMBER:<n>` (message index, negative from the end), `FACT:<text>`, `ONELINE`,
  `SAVEFACT`, `UNDO`, `MEMORY`, `MEMTEXT:<text>` (`\n` for new lines), `MEMSAVE`, `MEMON`, `MEMOFF`, `NEW`, `CLOSE`,
  `SEARCH:<query>`, `OPENHIT` (opens the first result).
- Paste steps (`PASTE:`, no model needed but for `SEND`), on the composer of the screen shown (Chat, or Code with a
  project open): `READY[:tag]` (the window and the composer have focus; prints `PASTE:READY <tag>` for a driver to
  press the keys), `WAIT[:n]` (n attachments or pictures, none still on its way), `TEXT:<s>` (the composer holds s),
  `REPORT[:tag]` (text, attachments or pictures, how the last paste was taken, frames while it was made), `SEND`. Run
  them on the private display with Xwayland (no `--no-x11`), as the user's desktop has it.
- Think steps (no model needed): `THINK` (on / off), `THINK:<off|low|high|max>`, `THINKMENU` (opens the menu).
- Code screen steps:
  - `CODE`, `CODE:PROJECT:<dir>`, `CODE:NEW`, `CODE:SESSION:<n>`;
  - `CODE:SEND:<text>`, `CODE:STEER:<text>` (pictures in the composer go with it);
  - `CODE:ATTACH:<path>[,<path>…]` (as the paperclip's dialog gives them), `CODE:DROP:<path>[,<path>…]` (as a drop),
    `CODE:PICS:<n>` (n pictures in the composer, none on its way);
  - `CODE:UNTIL:approval|idle|running|ready|installed|cmd|plan|tools=N|rules|norules|model|nomodel|review|noreview`,
    `CODE:UNTIL:mcpcard|mcp|checked|catalog|termbusy|termidle`;
  - `CODE:ALLOW|ALWAYS|DENY`, `CODE:ANSWERALL[:always]`, `CODE:RULES`, `CODE:REVOKE`;
  - `CODE:MODE:<ask|review|turbo|plan>`, `CODE:MODEMENU`, `CODE:PLANKEY` (Shift+Tab);
  - Plan mode's cards: `CODE:UNTIL:question|planready|card`, `CODE:ANSWER:<n|text>`, `CODE:BUILD[:<mode>]`,
    `CODE:BUILDIN:<mode>`, `CODE:KEEPPLANNING:<text>`, `CODE:TYPE:<text>` (composer text, not sent), and
    `CODE:PLANALL[:<mode>]` (first option to each question, approval cards refused; with a mode each plan is built
    in it until the turn ends, without one it stops at the plan card);
  - `CODE:SHOT:<png>`: a screenshot mid-run (the run goes on);
  - `CODE:ACCEPT:<file>`, `CODE:REJECT:<file>`, `CODE:ACCEPTALL`, `CODE:REJECTALL` (leaves "terminal" rows, like the
    button), `CODE:REJECTASK:<file>`, `CODE:REVIEWOPEN[:file]`;
  - `CODE:MCP`, `CODE:MCPCLOSE`, `CODE:MCPALLOW|MCPDENY` (the project card), `CODE:MCPTAB:<installed|machine|catalog>`,
    `CODE:MCPEDIT:<name|new>`, `CODE:MCPCHECK[:name]`, `CODE:MCPPASTE:<json>`, `CODE:MCPSEARCH:<query>`,
    `CODE:MCPINSTALL:<n>`, `CODE:MCPPROJECT:<name>:<on|off>`;
  - `CODE:MENU` (the "…" menu), `CODE:TERM`, `CODE:TERMTYPE:<text>` (`\n` is Enter), `CODE:TERMRUN`, `CODE:TERMASKRUN`;
  - `CODE:THINK[:on|off|low|high|max]`, `CODE:THINKMENU`, `CODE:INSTALL`, `CODE:WAIT:<ms>`;
  - `CODE:COMPACT|REWIND|UNDO|STOP`, `CODE:STOPMODEL|STARTMODEL`;
  - `CODE:OPEN:…`, `CODE:SCROLL:…`.
- A hidden Wayland window gets no frames, so `LLM_PANEL_SHOT` never fires (seen 2026-12-20). Use the private headless
  display below; XWayland (`env -u WAYLAND_DISPLAY DISPLAY=:0`) draws the same pixels too, but on the user's screen.
- Screenshots without the user's screen (a test window hidden behind other windows never draws): a private headless
  display, `dbus-run-session -- mutter --headless --no-x11 --virtual-monitor 1500x980 --wayland-display lp-test` with its
  own `XDG_RUNTIME_DIR` and `HOME`; run the test window with the same `XDG_RUNTIME_DIR` and `WAYLAND_DISPLAY=lp-test`.
  Stopping `dbus-run-session` leaves mutter, the session's `dbus-daemon`, `gvfsd` and `gvfsd-fuse` running: stop each
  by its pid (they're the processes whose `XDG_RUNTIME_DIR` is that folder).
- Look at a screenshot of every screen you change. Keep screenshots in `design-shots/`, which git ignores. The design
  notes are in `design-shots/README.md` in the main checkout.
- The model server: check what's running before starting it. Only one instance fits. Stop only what you started. For
  compaction tests, `CTX=32768 ~/local-llm/start-server.sh` gives a small context.
- Install on this computer: `cargo build --release -p locallm -p llm-panel-qt`, then
  `packaging/linux/install-local.sh` (`--dry-run` first; `--undo` puts LLM Panel back). It refuses while the window or
  the daemon runs and stops nothing itself, keeps what it replaces in `~/local-llm/backup/switch-<date>-<time>/`,
  renames each program into place, and swaps LLM Panel's launcher and link for LocalLM's. Data and the model server are
  never touched. Try it only with a fake `HOME`. `--undo` first copies `panel-state.json` (0600) into its backup folder
  (see "Keys"), and takes away what would start nothing: the launchers of apps installed from LocalLM (back at the next
  install) and `locallm.service`. `cli/tests/install.rs` runs it all on homes like the user's: install, again, dry runs,
  undo, install after undo, a failed `ldd`, a step that fails half way.
- Setup's own step (`setup::install_programs`) copies both programs from beside the running one, and
  `desktop::install_launcher` writes the link and `locallm.desktop`.
- Bundle: `packaging/linux/build-bundle.sh` packs the installed `locallm` and `locallm-app`, the icon, `install.sh`
  (`install-local.sh`) and a README into `~/local-llm/locallm-cachyos.tar.gz` (~17 MB; glibc 2.44, Qt 6.12 or newer from
  the system: qt6-base, qt6-declarative, qt6-webengine, qt6-webchannel, qt6-positioning). No jcode and no dsh in it.
  `LOCALLM_BIN_DIR` and `LLM_PANEL_BUNDLE_OUT` pick other programs or another output: test bundles go to a scratch
  folder, never over the real one.
- Windows bundle: `packaging/windows/build-bundle.sh` cross-builds `llm-panel.exe` (with the jcode sums), checks jcode
  against its `BUILD-INFO` and the exe for Visual C++ runtime imports, and writes
  `target/windows-bundle/llm-panel-windows-x64.zip` (`llm-panel.exe`, `README.txt`, `jcode\`). `LLM_PANEL_BUNDLE_OUT`
  picks another output; `LLM_PANEL_EXE` packs an exe built already.
- Windows, built on Windows: `packaging/jcode/build-windows.ps1` and `packaging/windows/build-bundle.ps1` are the two
  scripts for a Windows PC (Windows PowerShell 5.1, rustup's MSVC toolchain, Visual Studio Build Tools' C++ workload,
  Git; `powershell -NoProfile -ExecutionPolicy Bypass -File …`): the same pinned jcode, patches, checks, `BUILD-INFO` (its
  toolchain line names MSVC, not cargo-xwin) and zip, with plain `cargo build`. Where they differ: the rustc wrapper is
  cleared with `--config "build.rustc-wrapper=''"` (PowerShell can't pass an empty variable), `AWS_LC_SYS_PREBUILT_NASM=1`
  (Visual Studio has no NASM), the exes' import tables are read by the scripts (no llvm-objdump), jcode's checks run
  natively with a scratch `JCODE_HOME`, and the bundle pins `CARGO_TARGET_DIR` to the repo's `target`. Keep both
  scripts pure ASCII (5.1 reads a BOM-less script as ANSI).
  `.gitattributes` keeps LF line ends in Windows checkouts (the patches' sums), and the
  jcode clone gets `core.autocrlf=false`. `.github/workflows/windows.yml` runs both scripts on `windows-latest` (pushes
  to main, manual runs), uploads the zip as a workflow artifact (never to a release), then runs
  `cargo test --workspace --release --target x86_64-pc-windows-msvc --no-fail-fast` with the zip's RUSTFLAGS and a
  scratch `HOME`; it caches cargo and jcode's `out\`. No test needs a GPU (only `server.rs` runs `nvidia-smi`, and it
  has no tests). Written on Linux without PowerShell. The first run (`ec83bbd`) built the zip with both scripts; its
  test step failed on the two Stop tests in `api.rs` (a socket's shutdown doesn't wake a blocked read on Windows),
  fixed by the chat and server fixes.

## Qt app (`qt/`)
`locallm-app` (package `llm-panel-qt`, a name its C++ includes use): LocalLM's window, and the app Linux ships.
Qt 6.12 from the system, CXX-Qt 0.10 between Rust and QML, native Wayland; the engine is the egui app's own
(`llm_panel_engine`). It has its own frameless window in design B Graphite (the
restyle, `claude/qt-redesign`, merged and wired), the chat list (pinned, folders, days and times), Chat through the
engine's headless `Core` (the daemon's: send, stream with thinking, stop, retry and versions, errors, token counts and
tok/s, attachments and pasted pictures, compaction, memory, thinking effort, saving), the Chat screen's own actions (a
reply's Copy, Remember this and Try again; the chat's menu: pin, move to a folder, rename, make a title, export,
delete; Search in this chat; Ctrl+K's search and commands; a message typed during a reply goes when it ends), and
artifacts in the window through Qt WebEngine, with their versions (the egui app dropped artifacts on 2026-12-21; the
Qt app keeps them), Settings as a page (every setting the egui app has, Code agent included), the MCP page, the
setup wizard, the
model card (Start and Stop, the model and context menus, RAM and VRAM, the server log, the engine in the status bar)
and Tools (each tool in a terminal for a project; quitting asks as egui does), and the Code screen on DeepSeek Harness
(below). Compare is not built (the owner's choice). The owner decided
(2026-12-21): the Qt Code screen is our own Graphite screen with DeepSeek Harness as its only engine (no jcode), and
dsh starts only when the Code screen opens.
- The Code screen (`CodeScreen.qml`, `CodeSide`, `CodeRow`, `CodeDiff`, `CodeCard`, `CodeComposer`, `CodePane`,
  `CodeConsole`; `qt/src/code.rs`, the QML singletons `Code` and `CodeItems`): the state is the engine's
  `code_state::CodeState` (moved out of egui's `code.rs`, which now draws it), pumped by a thread of its own; dsh is the
  `Backend` (`src/dsh/`), started when the screen first opens and kept while anything runs. Every `code*.png` state:
  the project picker and recent projects ("4 sessions · 2 h ago", `CodeState::project_detail`), sessions, the transcript (steps, diffs, thinking, pictures), Ask approval
  cards with Always allow, Turbo's still-asks, Plan's question and plan cards (Build in Ask / Review / Turbo), Review's
  changed files with Accept / Reject, a project's own MCP servers asked first, compact, rewind and undo, Think and the
  modes, pictures by paste, the paperclip and a drop, the pane's Changes, Terminal (a full one, below) and
  Running tabs. A Write step's diff is from an empty file when dsh had written it already (`diff_for`).
  - **Questions and plans are dsh's own tools** (`ask_user_question`, `exit_plan_mode`; `code_state::panel_kind` knows them
    beside LLM Panel's): one row each, with the answer. `code_state::questions` reads dsh's answers, live and reopened. dsh doesn't say
    which call a question is of, so `gate.mjs` remembers it. dsh ends a plan that was sent back with an error: it's an
    answer (`plan::dsh_sent_back`), calm, and not counted by the loop guard.
  - **Chat and back:** the engine is parked (`code.rs`' `park`, `CodeState::parked`) and the rows stay; on return the history is
    put against them (`come_back`), and only a history that tells something else is shown anew.
  - **The context after Compact** is an estimate until the next reply (`Ev::ContextEstimate`, "~" in the meter): what it was, less
    what dsh says it took out, plus the summary, never under the session's smallest prompt.
  - **Long sessions stay quick: only what changed is made, sent and drawn.** Rules for code that touches it:
    - `CodeState::items` is `transcript::Items`. Reading gives `&Item`; `get_mut`, `last_mut`, `items[i] = …`, `step_mut`
      and `change(which, change)` give the item a new revision, and there's no `iter_mut`, so a change can't be missed.
      Look first (`get`, `iter`, `step_at`) and take `&mut` only to change: each one makes the row again. A whole new
      transcript is `vec![…].into()`. No `Cell`, `Mutex` or the like inside an `Item`: a change through one isn't seen.
    - `code_rows.rs` makes the rows. A row may show its item, whether the agent's name heads it, the project's folder,
      and the time if `ticks` says so (an unfinished step, a running thought). A row that shows anything else (a
      setting, another item) needs that in `Seen` and compared in `List::sync`, or it goes stale.
    - A row's roles: `kind`, `row` (short parts, JSON), `text`, `pics`, `diff`. Long things never go in `row`; pictures
      and diffs are the item's own `Arc`s, turned to JSON only for rows on screen. The Changes tab is a second
      `CodeItems` list (`show("changes")`) that draws only the diffs near the part on show.
    - `Code.state` is remade at each update, so nothing in it may grow with the session. `Code.review` and `Code.pics`
      are apart; Review's JSON is made from `Reviewed` alone: a new thing it shows goes in there.
    - `Pace`: what the user does shows at once; what the agent streams is joined to one update a frame, and waits for
      the window to take the last one (a second at most), then five times as long as the window took for it (500 ms
      at most; `session::rest`, Chat's updates too), so a long table leaves the window time for the user. A task's start
      and end, a card and a question show at once (`pressing`). Work that must run at every wake goes outside `publish`.
    - The growing message's blocks are made and coloured on the Code thread (`with_blocks`), not the window's.
    - **Text that grows goes in through `Tools.show`** (`cpp/richtext.cpp`), never through a TextEdit's `text`: only a
      code block's lines from the first new one on are laid out, and only those in view drawn (`ItemObservesViewport`;
      `Tools.sideways` on whatever clips it sideways). A test holds the result to the block set whole. Line numbers
      come in pieces of 100 (`Prose.numbers`). A table or a paragraph is still set whole.
    - **The pointer over a text** (`cpp/aim.cpp`; `Tools.aim`, on every `TextEdit`, a test looks): our lines are taller than
      their letters, and Qt's hit test knows only the letters' rectangle. Between two lines it answers the upper one's end,
      wherever the pointer is, so a double click took the lower line's first word and a link didn't open. The filter moves
      the event into the nearest line; the layout stays Qt's. Public API only: Qt's private symbols change with each minor
      version, and the app wouldn't start after a system update.
    - **A table is drawn again whole when its selection changes** (`Tools.redraw`): Qt draws only some of it again and leaves
      the old words under the new, so they look bold until something else redraws them. Only text in tables does it.
    - A list goes to its end by `Prose.toEnd`: `positionViewAtEnd` alone drops every row and makes them again.
    - The tests compare the rows with a full rebuild after each kind of change (add new kinds there) and count the rows
      and bytes a streamed word makes.
  - **A compaction shows** (`CodeState::summing`, since when; Chat's own the same way, `CompactingRow.qml`): a row at the transcript's foot, the composer and the status bar, by hand or by itself (dsh's
    `compaction/start` and `/end` → `SessionStatus` "summarizing", "summarized"). Stop ends one asked for by hand (`Cmd::Cancel`; dsh then changes nothing),
    and a message sent meanwhile waits for it; during a task it's a steer as ever, and Stop ends the task.
  - The tools the gate always refuses (`policy::REFUSED`: `plugin_manager`, `plugin_market`, `cordis_inspect`,
    `schedule_create`, `schedule_edit`) aren't offered to the model: `gate.mjs` calls dsh's `tools.restrict({deny})` on
    each agent as it's created (`agent/created`; subagents and resumed sessions too), with the list from the patch's
    `hide`. Their plugins stay on (dsh needs `plugin-manager`), and a call to one still gets the gate's no.
  - Running (`running.rs`, `ProcessListModel`; `RunningPane`, `RunningChip`, `RunningPopover`): every process dsh
    starts, its time (a 1 s clock while any run), Stop and Stop all; the status bar's "N running"; rows from last time
    (after a crash) with their own Stop. dsh's processes are its children and end with it (see Quitting below).
    "N failed" is the engine's count (`watch::Counts::failed`: never started, or a known exit code other than 0),
    which `RunningWatch` takes from `ProcessListModel.failed`.
  - Terminal (`cpp/terminal.{h,cpp}`: the item, `TermView`; `src/terminal.rs`: the session, the frames, the input;
    `CodeConsole.qml`: the pane's tab): the user's shell on the engine's `term_core`, as the egui terminal has it. One
    per project, started when the tab is first shown, kept while hidden, ended when the project changes, at quit
    (`terminal::shutdown`) and after a crash (the watching script).
    - It's a scene-graph item: the glyphs stay on the graphics card and only changed rows are built again
      (`term_frame` names rows by a hash; a row that moved is moved). A painted item would draw and upload its whole
      picture each frame. It needs Qt's OpenGL or Vulkan drawing (the software scene graph leaves out backgrounds).
    - Redraws: the PTY thread posts one call to Qt's thread and no more until the item takes a frame (`POSTED`), so
      output costs one frame at most, and nothing is posted or drawn while the tab is hidden or the shell is idle.
    - A cell is a whole number of the screen's pixels (12 px text: 7 px wide at 100 %, where the design's picture has
      7.2). Box lines, blocks and braille are drawn as shapes (`shape`, `BOX`); wide characters, emoji and characters
      Adwaita Mono lacks are centred in their cells. Colours: `terminal::PALETTE`, kept equal to `Theme.qml` by a test.
    - Keys: all go to the shell but Ctrl+`, Ctrl+1 and Ctrl+2 (`ShortcutOverride`), and Ctrl+Shift+C / V,
      Shift+Insert, Shift+PageUp / PageDown. Dead keys and input methods; middle click pastes the primary selection;
      Ctrl+click opens http and https links. Mouse reports, with Shift to select anyway.
    - Ctrl+` shows the terminal, whatever tab the pane was on, and hides the pane when it's on the terminal already.
    - Run types the saved command, Stop is Ctrl+C, Restart, the ended line. A green dot on the tab (on the pane's
      button while it's hidden) while a command runs. Such a command is in the quit prompt (`terminal::quit_row`),
      not in the agent's Running list. `CodeState::term` gets its activity for Review's "terminal" tag.
  - The agent stopped (dsh ended, or its gate went): the transcript stays, the turn's calls end ("stopped", "not
    run"), a red card over a disabled composer says why and has Try again, and the status bar says "agent stopped".
    A dsh that died by itself is told apart from a lost gate by its pid (`watch::View::pid`). What dsh ran ends
    with it: its Running rows end as stopped (clocks stopped; rows from last time keep their Stop) and the processes
    it left are ended (`watch::dsh_gone`); a step's background command reads "stopped with the agent", a call cut
    off in its step "not finished". Try again reopens the same session with its title.
  - dsh's own settings (`home.rs`): dsh loads code named in `~/local-llm/dsh-code` (patches, `profiles/web/`, a home
    `cordis.patch.yml`, `node_modules`, `.env`), at its start and about 2 s after a change. `home::check` runs before
    each start and every 250 ms while it runs: LLM Panel's files must hold what it wrote (write them with
    `home::write` / `home::saved`), and `profiles/web/cordis.patch.yml` only the Limits page's rows and keys
    and dsh's default model (`only_limits`, from `settings::FIELDS`: a new Limits field needs nothing more, a new row its package in
    `home::package`). Otherwise dsh is stopped, or not started, and the message names the file.
  - Review and turns dsh starts itself (a subagent's result, a goal's next round): the backend holds a call that may
    change files until the screen has noted them (`Ev::SnapshotNeeded` → `Cmd::SnapshotTaken`), and refuses it if that
    fails. A background command that writes after its turn ended isn't covered until the next turn.
  - Terminals the agent opened: `typed.rs` keeps the line each may hold and the policy judges it whole. Arrows, Escape
    and history keys ask in Review and Turbo and are refused in Plan.
  - `guard::patch_files` follows dsh's own patch parser, held to `tests/dsh/patch-cases.json` (made by
    `patch-cases.mjs` from dsh's code; run it again when dsh changes). An edit whose files can't be told asks.
  - An app the agent opened through `xdg-open` or `gio open` is the user's: a "desktop" row with its own Stop, which
    nothing else ends. KDE's launcher leaves no mark, so apps it starts still end with the command.
  - **The mode has one way in:** the chip, Shift+Tab, a plan's Build and Settings all go through `set_approval_mode`;
    `CodeState::sync_gate` compares what the gate was last given with what the screen shows, at each look. A status older
    than the screen's own last write doesn't undo it (`View::wrote`, `hub::Msg::CodeWrote`): so for Think, the run
    commands, the projects and the models too.
  - **The memory note** goes into dsh's `AGENTS.md` before each task (`code.rs`' `note`, `run::write_note`), never during
    one. dsh reads it per session: a new one gets the note as it is, one that had an older note keeps that in its history.
  - Picking Plan judges the calls still waiting on a card again. A message isn't sent until dsh took the mode's sandbox.
  - The model isn't unloaded for idleness during a turn, a subagent or a compaction (`agent_use.rs`); a card left open
    past the idle time does let it go.
  - Opening a saved session: dsh keeps only live sessions for `permissionPresets/set`, so `attach` first resumes it
    (`Client::resume`: `commands/execute` `/permission` with the session as agent), then sets the mode's sandbox.
    A prompt's request id carries the backend's start time: dsh skips an id already in the session's log.
  - Settings › Code agent (`SettingsCode.qml`, `agent_prefs.rs`, `AgentPrefs`): General (the engine, Thinking effort,
    memory, screenshots' folder, the projects' modes and run commands, the shell and system terminal) and Limits
    (`AgentSettings`, rows from the running dsh's `settings::read`, saved with `save` / `reset`, conflicts reloaded;
    without dsh it says to open a project first: its file is a YAML layer that only the running dsh describes and
    checks, so it isn't read or written without it).
  - The MCP page's Check goes through the running dsh (`mcpManager/probe`, `code::dsh_probe`) for a saved server; a
    draft, or no dsh, is probed by the engine itself (`mcp::probe`: stdio, Streamable HTTP or SSE; `initialize`,
    `tools/list`, then the server's process group goes), with no jcode. So is a saved one for 3 s after the list changed
    (`dsh::mcp::Mcp::settling`): dsh may not have it yet.
  - dsh gets the servers as a project opens and whenever the MCP page saves something (`Cmd::SetServers`), so an open
    session has a new one, or loses one turned off, about 2 s later; its model is offered the tools at its next step.
- Build: `cargo build --release -p llm-panel-qt` (artifacts through Qt WebEngine, the default feature `webengine`;
  `--no-default-features` leaves it out: chat only, and every start about 30 ms quicker). 0 warnings.
- Layout: `src/main.rs` (entry; `--version`, `--demo-data`; the single window), `app.rs` (`Backend`: the status
  properties, links, test hooks, artifacts), `chats.rs` / `messages.rs` (the list models), `hub.rs` (the chat
  thread and its messages), `session.rs` (`Session`: the core, per-window views, the status, the tools opened), `mcp_page.rs` (`Mcp`: the MCP page), `setup_page.rs` (`Setup`: the setup wizard), `tools.rs` (Tools: what each
tool runs, what quitting lists and stops), `rows.rs` (a message's
  rows), `markdown.rs` (Markdown → Qt rich text, one row per top-level block;
  code coloured by syntect), `formula.rs` (formulas as text, below), `fake_server.rs` (scripted OpenAI stream on 127.0.0.1:0), `demo.rs`, `artifacts.rs`
  (the pages from memory, the URL rule, the dead proxy, Chromium's flags), `pages.rs` (a page per kind), `assets.rs`
  (the built-in libraries in `vendor/`, see its README, and the fonts), `helper.js` and `react-boot.js` (scripts those
  pages run), `artifact-frame.html` (the page around an artifact); `cpp/` (`app.cpp`: start-up, the PNG-only image
  provider; `tools.cpp`: grabs, clipboard, frame times; `desktop.cpp`: raising the window, a pasted picture or files;
  `artifacts.cpp`: WebEngine's scheme handler, interceptor and
  profile; `terminal.cpp`: the Code screen's terminal); `qml/` (`Theme.qml` holds every colour, font and size; the window, title bar, edges, list, blocks).
- Window: frameless, `startSystemMove` from the title bar (double-click maximises), `startSystemResize` from 6 px edges
  and 12 px corners, buttons on the right.
- Chat: one chat thread (`hub.rs`) runs `Session` (`session.rs`), which holds the engine's `Core` (`Core::with`, woken
  by `Repaint`, so nothing polls while idle). The QObjects send it `hub::Msg`s; it answers through
  `CxxQtThread::queue`, never blocking the window (only `open` and `reload` wait for it, up to 3 s). Each window
  (`MessageModel`) is a view with its own chat: rows are built on the chat thread (`rows.rs`, `markdown.rs`), only for
  messages that changed; a streaming reply is drawn again at most every 33 ms, and not before the window has taken
  the last update (an ack, given up after 1 s). Updates carry a sequence number and the command they answer: the
  window drops stale ones and asks for a resync on a gap; one that changes nothing it shows is never sent. `streaming`
  turns on as soon as a send leaves, and a refused send gives its text (`sendRejected`) and attachments back.
  - Code colours: `markdown::Highlighter` keeps syntect's state after a block's last finished line, so an update of a
    streaming reply colours only the lines that came since (`rows::Colours`, one per code block); one that doesn't
    continue the text before it starts over. A reply's last update carries the colours too, and `Row::keep_colours`
    hands them to a row that replaces one with the same code. The window's thread (`MessageModel::data`) colours only
    rows never coloured before: an opened chat's, as they're first shown. One very long line is done again whole at
    each update. `what_streaming_code_costs` (ignored) times it.
  - It follows the owner's settings, like egui: the profile they point at; a local model with `auto_start` on is
    started by a send (the owner kept egui's way), and `idle_unload_mins` stops it. A stopped model's note says to
    press Start, under the chats. With `notify_done` on, a reply that ends while the window isn't in front is told
    of (`Out::Notify` → `apps::notify_desktop`).
  - The artifact rule: `session::ARTIFACT_RULE` (from `93a82ce:src/api.rs`'s `ARTIFACTS_PROMPT`, reworded for this
    app), given with `Core::set_artifacts_rule`. Replies get it after the memory block while the `artifacts` setting
    (the composer's Artifacts chip, `Backend.setArtifacts`) is on; its tokens count in the chat's estimate. The
    daemon gives none, so its replies never get it.
  - A message sent during a reply is held (`MessageModel.held`, the composer's strip with "Take it back" =
    `unhold`) and goes when the reply ends well; if it ends badly it comes back through `sendRejected` with the reason.
  - QML names: `Backend` (`serverState`, `serverNote`, `serverAddress`, `modelName`, `modelShort`, `modelId`,
    `contextTokens`, `contextSize`, `ramUsed`/`ramTotal`/`vramUsed`/`vramTotal` in GB, `chatTokens`, `thinking`,
    `thinkSecs` (the running thought, s), `thinkLevel`, `memory`, `artifacts`, `showThinking`, `lastSpeed`,
    `liveSpeed`, `activity` (the status bar's line), `busy`, `canSend`, `engine` ("Basalt 0.8.0"), `profiles` (JSON,
    no keys), `remote`, `contextChoice`, `settings` (JSON); `setThink`, `setMemory`, `setArtifacts`, `memoryNote()`
    ("15 facts, 431 of 2,048 tokens"); `startModel`, `stopModel`, `selectProfile`, `setContext`, `contextChoices()`,
    `serverLog()`, `serverLogFile()`; Settings' `setSetting(name, json)`, `profileList()` (whether each has a key, never the key, for the
    editor), `saveProfiles(json, active)`, `memoryText()`, `setMemoryText`, `memoryFacts()`, `memoryChange(op, line,
    text)`, `openFolder(which, file)`, `dataFolder()`, `chatsSize()`, `modelFile(file)`, `modelFiles()`, `about()`;
    `setWindowActive`; Tools' `tools()`, `openTool(tool, dir)`, `running()`, `stopAllOnQuit()`; `toast(text, error)`). `MessageModel` (`title`, `streaming`,
    `messages`, `status`, `chatId`, `instructions`, `chatTokens`, `compacting`, `attachments` (JSON: name, kind,
    size), `attaching`, `held`, `temporary`, `editing`; `load`, `open`, `newChat`, `send`, `unhold`, `edit`, `stop`, `retry`,
    `switchBranch`, `compact`, `remember`, `forget`, `suggestFact`, `draftFact`, `copyText`, `firstRow`, `find`
    (rows with the words, JSON), `artifactVersions(id)` ([{row, version}]), `setInstructions`, `genTitle`,
    `exportChat`, `attach`, `pasteAttachments`, `removeAttachment`, `attachmentPreview` (a pending picture as a
    data URL), `clearAttachments`, `newTempChat`, `saveChat`, `beginEdit`, `cancelEdit`, `lastSent`, `lastReply`, `reply`,
    `attachmentContent(msg, index)`, `summary()` (blocks, JSON), `summaryText`; `replyDone`, `sendRejected`, `factSuggested`; per row `reasoning`, `thinkSecs`,
    `thinking`, `speed`, `versions`, `version`, `files` (JSON with sizes), `remembered`, `error`, `stopped`,
    `compacted`, `artId`, `artVersion`, `artVersions` beside the old roles). `ChatListModel` (`count`, `folders`;
    roles `kind` (chat/folder), `title`, `chatId`, `group`, `when`, `replying`, `count`, `collapsed`; `chat(id)`
    (JSON: title, pinned, folder), `chatId(row)`, `rowOf(id)`, `find(title)`, `rename`, `remove`, `togglePin`,
    `moveToFolder` (makes the folder), `newFolder`, `renameFolder`, `deleteFolder`, `toggleFolder`, `search` → `found` with each
    hit's message, marked snippet, its plain words and time).
  - The window's own parts for Chat: `ChatMenu.qml` (a chat's menu, from "…", a right click or the Menu key on a
    row), `PopupMenu.qml` / `MenuRule.qml`, `AskDialog.qml` (Remember this, a new folder, Delete with "Keep it"
    focused), `CommandPalette.qml` (Ctrl+K: chats with marked snippets, then the commands whose names have the
    words, or all of them, none lit, when none has; rich text can't elide, so a snippet is measured as plain words
    and cut to match), `FindBar.qml` (Ctrl+F). Remember this starts from the message's prose (`draftFact`: its code
    and artifacts left out, cut at 280 characters as egui cuts), the field showing its first word.
    Rename happens in place (F2 or a double click, in the row or the chat's bar; Esc restores). Opening a search hit
    lands on the row with the words, lit for 2 s (`ChatView.jumpTo`: queued "stay at the end" moves check `follow`
    when they run, so they never undo a jump).
  - What the egui app's chat had and this one gained last (parity, 2026-12-22):
    - A temporary chat (Ctrl+Shift+N, the "…" menu, Ctrl+K; `Cmd::NewTempChat`): only in memory, never in the list,
      the search or the chats folder; Save (`Cmd::SaveChat`) keeps it; leaving it mid-reply stops the reply.
    - A chat's instructions (`InstructionsDialog.qml`, an "Instructions" tag in the chat's bar) and presets, in its "…" menu; Compact
      in the context meter's menu; Ctrl+Shift+C copies the last reply.
    - Your message's Copy, Remember this and Edit (`beginEdit` / `cancelEdit`; `editing` is the message, the composer's
      draft and files wait and come back; Up in an empty composer edits the last one); Get a reply under a last message
      with none (`Cmd::Reply`).
    - Sent pictures and files: `Ev::Chat` still strips their data, `attachmentContent` asks the core for one
      (`Core::attachments`). `PictureView.qml` and `TextView.qml` show them, pending ones and the compaction summary.
    - A folder's menu (`FolderMenu.qml`: rename in place, F2, `Cmd::RenameFolder`; delete, its chats stay).
    - Ctrl+= / Ctrl+- / Ctrl+0 (text size), Esc from anywhere (edit, reply, pane), Shift+Tab and a card's keys
      anywhere on the Code screen but the terminal. Every key that nothing with the focus took comes to `body` in `Main.qml`.
  - A message's time isn't in the store, so it isn't shown. Compare isn't built (the user's choice).
- The model card (`ModelCard.qml`, the sidebar's foot): Start and Stop (the seconds it loads; "didn't start · see
  log", which opens it), the model menu (the profiles, then Models and endpoints…), the context menu
  (`ContextMenu.qml`, shared with Settings: picked while the model runs, it reloads with it), RAM and VRAM.
  `ServerLog.qml` (Ctrl+L, the sidebar's log button) reads the log's last 400 lines every second. The status bar
  names the engine (`server::engine_name`: Basalt and its BUILD.json version, llama.cpp, remote).
- Settings (`SettingsPage.qml`, per `design/screens/settings-*.png` and SPEC section 7) takes the chat's place
  (Ctrl+,, the sidebar's gear, the palette; Esc, Ctrl+1 or opening a chat leave it). Pages General, Chat, Model,
  Memory, Shortcuts, About, MCP servers (below), Code agent (above). The header's search
  (Ctrl+F there) shows every section with the words (`SettingsSearch.qml`: a row's label, description and `words`).
  A page is a `SettingsSheet` of `SettingSection`s and `SettingRow`s; values go out through `Backend.setSetting` (the
  core's SETTABLE keys) and come back in `Backend.settings`. The text size is `Theme.zoom` (90, 100, 110, 125 % ↔
  `text_size` 14.5 × zoom). The profile and preset editors are `FormDialog`s (`ProfileEditor`, `PresetEditor`): the
  running model's profile can't change how it starts or be deleted, as in egui. Kit pieces it added: `ValueSlider`,
  `NumberField`, `Dropdown`, `FormDialog`, `FormRow`.
- The MCP page (`McpPage.qml`, `McpEditor.qml`, `McpPaste.qml`, `McpInstall.qml`; `mcp_page.rs`, the QML singleton
  `Mcp`; `design/screens/mcp*.png`): Settings › MCP servers fills Settings' content (the search still finds it). The
  egui page's behaviour on the same files: the user's list `~/local-llm/mcp.json` (switch, Check, edit, remove, Add
  server, Paste JSON: one server opens in the editor, several are added at once), the Code screen's project's own
  servers (`mcp_page::project_of`) with their answers in `mcp-projects.json` (an answer now keeps its date,
  `mcp::Answer::at`, "allowed on 21 Dec"), On this machine (other apps' settings, read only, looked for on a thread each
  time the page opens; Add copies; while the user's own list is empty the Installed tab offers them too,
  `mcp_page::offer_json`), Catalog (the
  registry, only when the tab opens; Install adds the server, its runtime fetches it on the first start). Check goes
  through the Code screen's dsh when it runs, else the engine's own probe (`mcp::probe`, no jcode). Under test the catalog is read from `LLM_PANEL_MCP_CATALOG` only
  (never the network) and Check probes a stand-in MCP server written into the fake home in place of every server (`test-bin/npx`: `filesystem` 14 tools, `fetch` 1,
  `sqlite` 30 s, `playwright`/`fail` don't start).
- The setup wizard (`SetupPage.qml`; `setup_page.rs`, the QML singleton `Setup`; `design/screens/setup*.png`): over
  the window below the title bar (no search there), at the first run (`setup::needs_setup`) and from Settings ›
  Setup wizard… and About. It runs the engine's `setup::run_setup` with `install_self` true (LocalLM's two programs go
  into `~/local-llm/bin`, with the launcher and the link), with the design's
  four rows (Basalt, cuBLAS, the model with its bar, OpenCode), the last five log lines, Cancel (downloads kept), Try
  again, and Start chatting, which puts the new profile in place as egui does (`setup::place_setup_profile`, through
  the chat thread: `hub::Msg::SetupDone`). Without an RTX 50-series card: "Use a model on another computer…" opens
  a new remote profile in Settings › Model. The first run also has egui's Skip for now. The GPU is probed
  (nvidia-smi) only while the wizard shows. Under test nothing is downloaded or installed: `LLM_PANEL_QT_FAKE_SETUP`
  (`ok`, `fail`: the model's download stops at 41 %, `nogpu`) scripts the same events with made-up machines, and
  `Start chatting` gives the profile a test port (39117), never 8080; `_SPEED` scales its pauses, `_FREE` is the disk's
  room in GB. Install and Try again ask first when what's missing doesn't fit on the disk (`too_full`; a partial
  download counts as there).
- Settings and the wizard keep Tab inside (`TabFence`, their first and last child); Esc closes them wherever the keyboard
  is (`win.escaped`). Words that name Start go through `win.placed`: with the sidebar folded it's in the rail's menu.
- `win.seen` ("inUse", "shown", "hidden") is what the user sees of the window. On Wayland a minimised window is told only
  by its exposure (`Tools.exposed`), about 3 s late on mutter.
- Tools (`ToolsMenu.qml`, `tools.rs`; the design has no picture: a menu in the kit's style): Hermes TUI, and
  OpenCode, DeepSeek Harness and Aider with a page of the recent projects (`Settings.recent`,
  `Core::remember_project`) and Open folder…, each in a terminal (`platform::desktop::launch_in_terminal`) wired to
  the model in use as the egui app does: OpenCode's config merged, dsh with the patch that holds the model and then
  job 1's privacy layer (`dsh::launch_patch`, `launch_env`), Aider with its model metadata. `PopupMenu.openOver` keeps
  a menu over a button at the window's foot as it grows.
  - Quitting (`QuitPrompt.qml`, the window's only quit prompt, from `claude/quit-design-bc3284`; SPEC section 9 "The
    quit prompt") asks from `onClosing` when the coding agent has processes (rows from last time too) or a task, a
    reply is on its way, or something can keep running (the local model, launched tools). MCP servers alone don't
    ask. Two groups: "Stops when LLM Panel quits" (the task, `Code.quitInfo()`'s processes and MCP servers, the
    reply) and "Can keep running" (`Backend.running()`'s items). Cancel (it has the keyboard), "Leave them and quit"
    (only when something can be left), "Stop them and quit" (the tools by their process groups, the coding agents and
    the Hermes dashboard by what they run, the model through `Core::shutdown(true)`). Either answer ends dsh with
    `Engine::quit(20 s)` after the window closes (`code::shutdown`), and with it everything it started, MCP servers
    included (`tests/dsh_engine.rs`' `mcp_servers_end_when_dsh_quits`). `RunningQuitPrompt` is gone.
    Under test `LLM_PANEL_QT_STANDIN_LINGER=N` (30 at most) keeps the stand-in tools and scripted model server N s
    after the app exits, so `code-quit.txt` can see "Leave" left them (drive.py's `standins` and `portcheck`).
- Single window, shared with the egui app: `daemon::start_window` and `serve_raises` take the lock
  (`~/local-llm/llm-panel.lock`) and the socket (`$XDG_RUNTIME_DIR/llm-panel.sock`, or `LLM_PANEL_SOCK`). A second
  launch of either app asks the open window forward and exits; the socket goes when the window closes. With
  `LLM_PANEL_SOCK` (or `LLM_PANEL_SHOT`) set no lock is taken: test windows and `try.sh` point it into their own
  runtime folder, so they never reach the owner's window.
- Images: only through `image://lp/…` (`cpp/app.cpp`). A QML `Image` reading a file itself makes Qt load every image
  plugin installed (30 here, Widgets and PrintSupport with them): 12 MB and 15 ms for nothing.
- Artifacts (`webengine`): ids and versions come from the engine (`src/old_artifacts.rs`: `Kind::key`, the `id`
  attribute, `index`/`index_by`), one copy for the Qt app and its apps; a row shows "kind · v2 of 2" (an earlier
  version quieter), the pane has a version picker and says when an older one is shown. The pages are in Graphite
  (`src/pages.rs`: the window's colours, Adwaita Mono, a thin neutral scroll bar on every page; white stays behind a
  plain page, an app and a picture).
- Artifact isolation: what the egui app's viewer had, in the window. `llmpanel://localhost/show/<hash>`
  (the page around it, `src/artifact-frame.html`) and `lpart://localhost/a/<hash>/` (the artifact, sandboxed frame),
  from memory with the viewer's CSPs (`src/pages.rs`, `src/assets.rs` and `vendor/`: the viewer's page code and
  libraries, moved here when the viewer was removed); an off-the-record profile, every
  other address blocked, downloads cancelled, the proxy a dead local port, no web channel. Links: the page reports a
  click, the pane offers "Open in browser".
  - Chromium's sandbox stays on: never `--no-sandbox`. `artifacts::before_qt` replaces `QTWEBENGINE_CHROMIUM_FLAGS` and
    drops `QTWEBENGINE_DISABLE_SANDBOX` and `QTWEBENGINE_REMOTE_DEBUGGING` from the environment.
  - WebRTC may not send UDP itself (`--force-webrtc-ip-handling-policy=disable_non_proxied_udp`). That works only with
    the view's `webRTCPublicInterfacesOnly: false`: true overrides the flag, and STUN then reached a local listener.
  - The profile comes from a `WebEngineProfilePrototype` (Qt 6.9+ warns about a profile made directly); no storage
    name, so off the record, which the pane checks before it loads anything.
  - The frame can't be sent anywhere but `lpart:`: the page around it (`frame-src`) stops that before any request,
    Chromium's error page takes the artifact's place, and the pane says why. A `<link rel=preconnect>` still opens a
    connection without a request (no CSP covers it): only the dead proxy stops that one.
  - The page around the artifact and the artifact share one renderer process (no site isolation for custom schemes),
    as in the viewer.
- What models really write (`tests/artifact-replies/`: good ones and look-alikes, test data for `old_artifacts.rs`;
  `qt/kit/artifact-pages/`: pages with a small model's slips). Add a case there for each new slip.
  - `pages.rs` changes nothing that moves a line: an error's "line 10" is the page's own (`helper.js` is a file, not
    pasted in). `tailwind3.js` lets pages for Tailwind 3 (`tailwind.config`, `bg-opacity-50`) run on the built-in
    version 4. `react-boot.js` shows a component nobody exported. An SVG's small slips are repaired (`SVG_SLIPS`).
  - Built in only (`qt/vendor/README.md` has the versions): React, Babel, Recharts, Lucide (plain and React), Chart.js, D3,
    Mermaid, Tailwind, Three and two of its controls, jQuery, Bootstrap 5 and Font Awesome 6. Pages for Bootstrap 3 and 4
    (`bootstrap4.js`, `.css`) and Font Awesome 4 and 5, and its "kit" scripts, work too. Beside Tailwind, Bootstrap and Font
    Awesome lie in a CSS layer under Tailwind's utilities (`assets::made`). One React always: what needs it takes the page's.
    Not here: jquery-ui, bootstrap-icons, react-icons, GSAP (its licence). Any other address is said to be blocked. A link to another file ("about.html") and a form nothing takes get a note, not an error page.
- **A component's page** (`react_page`, `react-boot.js`), also saved and as an app:
  - **Height:** `#root` fills the window and grows with a longer page (`ROOT_CSS`, a grid in the weakest layer, so a page's own CSS wins). What is drawn to the
    size it finds (a canvas, a big chart, a list that scrolls by itself) would grow for ever or never shrink: `measure` tries another height, and if one of those
    follows, sets `data-lp-fixed` (`html, body, #root` 100 %). A canvas put into `body` itself turns all this off.
  - **Errors:** `explain` puts React's numbers into words (`REACT`; 18.3's codes) and names what a library doesn't have ("Reflector" isn't in the built-in
    @react-three/drei…). `look` finds those names in the compiled code, so types and unused imports are gone; they're told of only when something fails.
    `helper.js` sends every error through it. The page shows the message and its components, never a stack.
  - **Not an error:** a picture, font or sound from the internet (`soft` in `helper.js`; the pane's `absent`, the app's too) is a calm line, shown only while no
    error is; a script, stylesheet or data request stays red. "ResizeObserver loop" is dropped.
- `Segmented` never sets its own `current`: `onPicked` must change what `current` is bound to, and that must be the real value, not a copy (the plan's card had one).
- **The wider libraries** (`qt/src/libs.rs`, `qt/vendor/more/`, made by `qt/vendor/more-src/build.cjs`; 2026-12-22): Three's add-ons, React
  Three Fiber and drei, Pixi, Phaser, p5, ECharts, Plotly, Vue, Alpine, Markdown, office files and more (list: `qt/vendor/README.md`).
  - `more-src/libs.json` is the one table, for the script and for Rust: names, order, the global. A new library: its npm package there and in
    `package.json`, a line in `build.cjs`, a line in the prompt's rule (`session::ARTIFACT_RULE`) and in About, a test page.
  - `build.rs` packs them (4 MB in the program for 14 MB of scripts); unpacked at each request, never kept. A page's import map and
    scripts name only what its source names, so other pages stay as they were.
  - Most set their name only as an ordinary script: their modules (`/lib/esm/…`) load it with `__lpScript` (`helper.js`), never `import`.
  - Pages for Pixi 7 and anime.js 3 get those (`libs::older`). shadcn's `@/components/ui/*` are our own (`ui.jsx`).
  - What isn't here is told with the nearest there is (`NEAR` in `helper.js`; also on the blocked line).
  - A saved page has each library once, as a script before its modules (`standalone::scripts`).
  - Our own documents (type markdown) colour code and set `$x$` and `$$x$$`, in the theme's colours, loading only when they have some.
- **What a page asks its window for** (`PageAsks.qml`, for the pane and the apps; `artifacts.rs`, `cpp/artifacts.cpp`):
  - alert, confirm and prompt in our own `AskDialog`, plain text; the third in a run can end them. Copy, and a file to save,
    only after a click in the page: the page around it looks at its own `userActivation`, not at what the artifact says.
    The clipboard is never read. A file's bytes come by `POST llmpanel://localhost/save?SIZE` (from that page only, 64 MB)
    into memory, and are written only where the save dialog says; the profile still cancels every download. A file
    picker gives the page the picked file only. Full screen lies under a bar of ours, and Esc (an event filter) ends it.
  - A page in a loop holds its process, and the next artifact would never show: `leave` asks it first and ends that
    process by pid (only one of ours) after 0.8 s. While the user is at it, "isn't answering" with Stop it after 5 s.
- **The pane's tools** (`qt/src/pane.rs`, `zoom.js`, `PageZoom.qml`, `CodeCompare.qml`; 2026-12-22):
  - **Ask for a fix** on the error line (an error, something blocked, a page that left, crashed or was stopped) puts a short report
    after what is typed, once, and never sends. The page's words are one line of at most 300 characters in a code block, with
    backticks and hidden characters taken out, said to be output and not instructions. During an edit it waits with the draft. No
    button when the chat on show isn't the artifact's or no longer has that version.
  - **Size:** a drawing's page (SVG, Mermaid) lays its picture out larger and scrolls, so the first wheel notch stays the browser's.
    Ctrl and the wheel, a drag, `+ - 0 F` in the page, Ctrl + - 0 9 while the keyboard is in the pane (the text size's keys
    otherwise), the buttons in the corner. Other pages have the web engine's zoom, with the buttons only while it isn't 100 %. An app's window has the same.
  - **Save as PNG** (at least 2,048 px along the longer side, 8,192 at most; also without background) **or SVG:** the window asks
    the page (`lpExport`), and `save()` lets that one file through without a click in the page. An SVG is cleaned first (`clean`:
    no script, handler, outside address or link), because it opens without the pane's wall. Mermaid's is drawn again with SVG
    text, and its named colours (`var(--…)`) become rgb: other programs draw those black.
  - **Open as artifact** on a reply's code block that is a whole page, SVG or diagram (`old_artifacts::whole`), once it's written.
    Nothing is stored: its id is `code:<kind>:<title>`, so blocks of one title are versions; without a title it's a hash of its words,
    always v1. Saved data and installed apps go by that id: never change how it's made. Settings › Apps offers such an app no update; the pane does.
  - **What changed** (Code, with two finished versions or more): always from the older to the newer, the one before unless another is picked.
- **Saved data (localStorage) is an artifact's own:** its frame's host is made of the chat and the artifact's id
  (`artifacts::register`), so all its versions share it and no other artifact sees it. An installed app keeps
  `lpart://localhost` in a profile of its own: never change that.
  - **It stays after a quit, kept by LocalLM itself** (`qt/src/saved.rs`), not by the web engine: the pane's profile is off
    the record as before, so no cookies, cache or IndexedDB reach the disk. One file an artifact,
    `~/local-llm/artifact-data/<host>.json` (0600, folder 0700).
  - A hidden frame of the same host (`artifact-keep.html`, `lpart://<host>/keep`) fills localStorage before the artifact's
    frame loads and tells the page around it of each change, which goes by `POST llmpanel://localhost/keep/<host>/<turn>`.
    A clear raises the turn, so a late write is refused. `/a/…` and `/keep` answer only the page around or the same host.
  - Written about 0.3 s after a change (then every 2 s at most) and at quit, by rename. A damaged file is put aside; one
    another program wrote is merged; a failed write is told once and tried again every 10 s.
  - Limits: 20 MB an artifact (a page's own quota, about 5 million characters, comes first), 100 MB in all, the longest
    unused going first. A temporary chat's stays in memory until the chat is saved; a deleted chat's goes at once.
  - Clearing: the pane's database button (`ArtifactSaves.qml`, shown only when something is saved), Settings › Chat.
  - Install as app copies it (`apps/<id>/start-data.json`, taken in at the first start, then removed); from then on the two
    are apart. A saved page or one opened in the browser starts empty.
- The pane goes by contents, not by number: Try again and an edit write "v2" anew (`messages::versions_of`), and then it
  says the chat no longer shows this one. An installed app is offered such a version too (`rewritten` in `apps.rs`).
- An artifact outside the window (`qt/src/standalone.rs`, `standalone.html`; `Backend.saveArtifact`,
  `openArtifactOutside`): Save as… writes one HTML file (or the source, for .jsx, .mmd and .md) and Open in the browser
  the same file into `~/local-llm/artifact-pages/` (the newest 20 kept). The file holds the pane's wall itself: the
  outer page's CSP allows only `data:` and `blob:`, the artifact runs in a sandboxed `srcdoc` frame (no same origin,
  popups or downloads), libraries and fonts are packed in, a link asks first. The browser enforces it, not LocalLM,
  so the dialog says so: in Firefox with no network but a local listener, `canary.html` alone got 19 hits, the saved
  page one, a `<link rel=preconnect>` (a connection with nothing sent; no CSP covers it). HTML and SVG are only saved
  as this page; Copy gives the source. Under test nothing opens, the path is printed.
- Artifact apps (`webengine`; `src/artifact_apps.rs` and `src/app_net.rs` in the engine, `qt/src/apps.rs`,
  `qt/src/app_window.rs`, `qml/AppMain.qml`): Install as app (the pane's tool row) copies the artifact to
  `~/local-llm/apps/<id>/` and adds a launcher to the app menu (and the desktop if ticked) that runs
  `~/local-llm/bin/locallm --app <id>` (a path that outlives updates; under test, the program itself): only that artifact, in its own window under its own name and icon, no chat, no
  model, never `Backend` (`AppHost` is its own singleton).
  - Same wall as the pane (sandbox, no network, links only through "Open in browser"), unless its Internet
    switch is on (off by default; `Manifest::internet`). Each app has its own persistent web profile in
    `<id>/web` (`ArtifactWeb.appMode`: cookies never kept, HTTP cache in memory, checked before anything
    loads); apps can't see each other's data. Qt's own disk caches are off in an app's window, so Remove
    leaves nothing in `~/.cache`.
  - Internet on (`app_net.rs`): the app's web engine goes through a proxy in its own process that opens
    https and wss tunnels to public addresses only. Each name is looked up once and refused if any address
    is local, private or this computer's (rebinding can't pass); the tunnel goes to the address checked.
    The request filter lets an online app's subresources out (`app_net::web_request_allowed`), never a
    frame; the page's rules add `https:` and `wss:` only. Off applies at once; on applies at once in a
    window that started online, else at its next start (the restart banner, Restart now). The chat's
    pane never has it. An offline app's dead proxy reports what was tried (the "tried to reach" banner).
  - Each app window holds the app's lock and a socket (`llm-panel-app-<id>.sock` in the runtime folder, or
    `lpa-<hash>.sock` when that path is too long): `raise` (a second launch), `close` (Settings removes
    it), `sync` (Settings changed the switch), `state` (online, offline, restart).
  - `Apps` (the main window): the list for the pane, the cards and Settings › Apps; install, update,
    undo, remove, the desktop and Internet switches, open; `sweep` and `repair` when LLM Panel starts.
  - Linux: `llm-panel-app-<id>` is the `.desktop` name, icon name, Wayland app id and X11 class. No
    desktop tool is run. Windows: AppUserModelID `LLMPanel.App.<id>`.
  - Update keeps saved data (Undo puts the old copy back); Remove deletes launchers, copy and data.
  - Tests never use `Places::here()` outside a fake HOME (`Apps` refuses it under `LLM_PANEL_QT_FAKE`).
    `qt/kit/apps/apps_drive.py` runs it end to end on the private display (install from the pane, the
    app's window and storage, Internet off and on against local canaries with a hosts file for rebinding,
    Remove from the window and from Settings); `apps_gallery.py` draws the screens from `qt/qml`;
    `apps/compare.py` puts the two side by side; `net_check.py` (curl) and `net_canary.py` check the proxy.
- **Formulas** (`formula.rs`; Chat's replies and Code's): `$…$`, `$$…$$`, `\(…\)` and `\[…\]` become Unicode text before Markdown is read (`lift`), display ones
  on lines of their own. Only what's drawn changes: Copy, the file and the model have the LaTeX. All or nothing: one command it doesn't know leaves the formula
  as written. A `$` counts only if what's between two reads as a formula (`dollar`): prices, `$HOME` and code never do. While a reply streams an unfinished
  formula is held back, an unfinished `aligned` shows its finished lines. New cases go in the tables of `formula/tests.rs`.
- Shared look (polish, 2026-12-22; SPEC sections 3, 5 and 7):
  - A message's words are drawn by shared parts: `MessageBody` (a whole message from `Backend.blocks(text, look)` or the
    Code rows' `blocks` role; one `ListModel` entry a block, as a Repeater given a number makes every block again when
    it changes), `ProseText` (rich text, tables that scroll sideways, code chips), `CodeBox`; `Avatar`,
    `ThoughtPill`, `ThoughtText`. A user's message (`markdown::user_blocks`) stays as typed but for closed fences and
    backticks. Inline code has a no-break space at each end, by which `Prose.chips` finds it: no `white-space:nowrap` there.
  - `code_rows::places` works out what a row shows of its neighbours (`Place`: the head, the gap over it, a thought folded
    into the head or the step after it, a blank one hidden), compared in `List::sync`.
  - `Toast` is a stack: `show(words, bad, stay)`. Errors stay by their length with a ×; `stay` (the core's
    `load_error`, sent through `Out::Toast`) until closed; the time runs only while the window is active and drawn.
  - `StatusBar` says only what shows nowhere else; the git branch is read from `.git/HEAD` (`code::git_branch`, every 2 s
    at most while the Code screen is open).
  - A new chat's composer sits in the middle (`EmptyChat.composerY`, `Main.qml`'s `settle`), at the foot at once when the
    system asks for less motion (`win.calm`).
  - Narrow windows: hints, then words, then the thing itself go (`head.tight`, `bar.narrow` / `tiny`); a plan's card
    scrolls in the `room` left. The rail's dot opens the model menu with Start and Stop, and `win.note` says so.
  - Words are `textMuted` or lighter; `textFaint` is for disabled, decoration and line numbers.
- **Themes** (`qt/src/theme.rs`; SPEC section 2, "The other themes"): `Settings::theme` is a theme's key, or `system` with
  `theme_light` and `theme_dark`. Picked in Settings › General (`ThemePicker.qml`) or by Ctrl+K ("Theme: …").
  - `design/src/tokens.py` writes `Theme.qml`, `themes.rs` and `themes/*.tmTheme` from the toml files. A new theme is one
    toml file, then the script. `theme.rs`'s tests run `tokens.py --check` and `contrast.py --quiet`.
  - **No colour outside the tokens**, in QML (a test looks), HTML or Rust. A new QML file needs nothing else to follow a theme. QML binds to `Theme`; it never asks whether a theme is dark
    where a token can say it. A `Theme` value read once (a string built in a function) goes stale at a change.
  - **A change is live and reads nothing again** (`Main.showTheme`): `Theme.apply`, then `Backend.showTheme` for what the
    Rust side colours. Chat's rows (`relook`) and the Code screen's (`look_again`) are coloured again; words already
    laid out only get new colours (`richtext.cpp`'s `recolour`), so place, selection and a streaming reply stay. The
    terminal gets its palette (`term_core::set_palette`), an open artifact a message (`ArtifactPane.tellTheme`).
  - `Tools.desktopDark` is the desktop's setting, live, from the settings portal: Qt's own `colorScheme` says dark for
    GNOME's ordinary light mode ("no preference"). Without a portal Qt's answer counts. LocalLM never sets it.
  - An installed app's window follows the desktop live; a theme picked in LocalLM shows there when that window next comes to
    the front. A page saved with Save as… keeps the theme it was saved in.
- Tests and test windows: a fake HOME always. `LLM_PANEL_QT_DEMO=1 HOME=<fake> locallm-app --demo-data` writes 12
  made-up chats (one of 500 messages, one with an artifact of each kind) and settings that name no model server; it
  refuses the real home or a folder with chats. `LLM_PANEL_QT_STEPS` (`;`-separated, then more on stdin) drives the
  window: `qml/TestSteps.qml` lists them.
  - `LLM_PANEL_QT_FAKE=1`: the in-process scripted server (`fake_server.rs`, `127.0.0.1:0`) in place of the profile
    (remote, model `scripted`), with `auto_start` off and `idle_unload_mins` 0; `=down`: a local model on port 9 that
    isn't running. Only in memory, unless a chip saves the settings (into the fake home). The app refuses it in the
    real home or with the real window socket, and refuses `LLM_PANEL_QT_STEPS` without it. Markers in a message:
    `[[think]]` (thinks first), `[[short]]`, `[[slow]]` (120 ms a piece), `[[error]]` (HTTP 500), `[[drop]]` (the
    connection ends halfway), `[[artifact]]` (a page in an artifact block, the same id each time: a new version).
  - `LLM_PANEL_QT_FAKE=local`: a local profile ("Scripted model", on a free port) that Start runs as the scripted
    model server (this program with `LLM_PANEL_QT_SERVE=1`, from launchers it writes into the fake home: both
    `start-server.sh` and llama.cpp's `llama-server`), then the remote one. It refuses port 0 and 8080 and exits when
    the app does. Stop, and the kill after a slow stop, signal only the process the app started, by its pid
    (`Core::own_server_only`); no local profile may use port 8080. `LLM_PANEL_QT_FAKE_LOAD_MS` sets how long it loads.
  - Tools under test: nothing opens. The launcher logs what would run (the environment by its names only) and starts
    a stand-in (this program with `LLM_PANEL_QT_TOOL`) that goes with the window; quitting skips the scans for coding
    agents, so "Stop them" stops only what the test started. `LLM_PANEL_QT_FAKE_TOOLS=1` makes the four tools look
    installed (stubs in the fake home, never run).
  - Unit tests (168, among them `saved.rs`'s 10, the thoughts' places, a failed command's code, your words' code and the git branch): `standalone.rs`'s 6, `code.rs`'s 8 (one ignored), `apps.rs`'s 1, `code_rows.rs`'s 7, `terminal.rs`'s 4 (the design's colours, keys, a row's pieces, lines that meet), `agent_prefs.rs`'s 1, `mcp_page.rs`'s 5 (arguments, the editor, the rows' icons, a list changed by hand), `setup_page.rs`'s 3 (a full disk, steps on the
    design's rows, times and sizes); `rows.rs`'s 7 (code that grows on screen against code set whole, in a child process with an offscreen window; streaming code's colours against a colouring from the start, the lines coloured, kept colours); `session.rs`'s 37 run each in a child process with its own home (`target/qt-test/session/`) and
    runtime folder, against the scripted server: streaming, stop, retry and versions, errors, a stopped server,
    thinking, the chips, memory, compaction (by hand, and before a long message), attachments and pasted pictures, a
    send while busy, a 400-message chat streaming only its last rows, one window at a time; the scripted model
    server, Start and Stop acting only on the server the session started (a new context reloads it), auto-start, a
    profile on port 8080 refused, the reply-ready notification, a tool opened for a project and "Stop them and quit"
    (a failed start is in `partc-server.txt`). `tools.rs`: each tool's command as egui runs it, and quitting's list
    and stop; `app.rs`: the memory page's changes, sizes; `markdown.rs`: code blocks, a list split by one (its items
    keep their numbers), raw HTML, links, artifact cards, highlighting, tables.
  Windows only on the private headless display of `qt/kit/` (`up.sh`; `drive.py` runs a scenario with a virtual
  pointer and keyboard through mutter's RemoteDesktop; `memrun.py`, `startup.py`, `smaps.py`: memory and start-up).
  - And off the GPU: Qt WebEngine opens `/dev/dri/renderD128` (the NVIDIA GPU, the model server's) at start even under
    Mesa's software EGL. `qt/kit/nogpu.py` runs the app in bwrap with `/dev/dri` empty and each `/dev/nvidia*` as
    `/dev/null`, with no Vulkan, VA-API, GBM or CUDA to find; `drive.py`, `memrun.py` and `startup.py` use it, and
    drive.py's `gpucheck` step proves it (no GPU file open or driver mapped, in the app, its helpers or mutter).
  - Artifact checks in drive.py: `wheelcheck` (one wheel notch, grabs before and after), `sandbox` (each Chromium
    process's seccomp, no_new_privs and namespaces), `canary` / `canaryreport` (`qt/kit/canary.html` tries every way
    out to a local listener, which must see nothing). The window's `card`, `where`, `hover` and `focus` steps help.
  - Artifact scenarios (each header says what to seed): `more-libs-*.txt` (the wider libraries, four that run side by side), `artifact-libs.txt` (every built-in library in pages as a small model
    writes them, and two that aren't there), `artifact-saves.sh` (a quit, a crash, odd strings, 1 MB, clearing, a
    temporary and a deleted chat, and `saves-thief.html`, an artifact after another's data), `artifact-saves-block.txt` (a page opened from a code block), `saves-look.txt` (its pictures).
    A request's body is read in a loop (`takeBody` in `cpp/artifacts.cpp`): `readAll()` hangs the window from about 16 KB.
    `artifact-fill.txt` (heights), `artifact-words.txt` (errors in words, the calm line), `artifact-toggle.txt` (what's lit in every row of choices; step `choices`),
    `apps_drive.py fill`. A real pointer needs scale 1.
  - Code scenarios (`code-run.sh <scenario>`: the scripted model on its own port, a seeded project with git, the
    user's dsh with its own home in the fake one): `code-empty.txt` (`CODE_NO_DSH=1`), `code-task.txt`,
    `code-plan.txt`, `code-settings.txt`, `code-mcp.txt` (`CODE_MCP_ECHO=1`), `code-quit.txt`, `code-more.txt`,
    `code-recent.txt` (recent projects' "N sessions · when"), `code-error.txt` (drive.py's `killdsh` kills the
    test's own dsh by its pid mid-task, then Try again: the same session, ended rows, a new reply),
    `code-resume.txt` (a session from an earlier start resumed in Turbo, Plan, Review and Ask), `code-failed.txt` (the failed count),
    `code-review.txt` (Review and the user's own work: a quit and a crash mid-task, a file changed after it was listed;
    drive.py's `mine` writes as the user, `holds` fails the run), `code-logout.txt` (SIGTERM in a Review task, dsh behind the wall) and `fixes-look.txt` (sudo's card, the Memory page; both on a home with a made-up key),
    `code-guard.txt` (an app opened on the desktop, then a plugin written into dsh's settings: stopped, and refused
    again; its header says what the home needs), `code-refused.txt` (a command Plan mode refused, live and reopened); the
    terminal's (with `CODE_ENV="SHELL=/usr/bin/zsh"`): `code-term.txt` (drawing, keys, links, the mouse),
    `code-term-screen.txt` (vim, nano, less, a resize, selection, paste, an input method, the clipboard kept from
    programs), `code-term-end.txt` (Run and Stop with a server, the ended line, another project, the quit prompt, a
    crash: `killapp`; it leaves one `sleep 7773` detached per part on purpose), `code-term-load.txt` (processor time,
    memory, frames under a flood), `code-term-look.txt` (125 %, Review's tag; `code-plan.txt` needs a picture `shot.png` in the test home), `code-term-keep.txt` (with the
    keyboard in the terminal the app's shortcuts, a waiting card's keys and Esc go to the shell); `code-run.sh` writes the test home's `.zshrc`; drive.py's `do` waits for a step,
    `find`, `cpu`, `threads` (each of the app's threads), `procs`, `hold`, `mclick` and `tplclick` help; `code-compare.py` makes the sheets into `design-shots/qt-code-screen/compare/`. `code-long.txt` measures a session of any length (drive.py alone, with the scripted agent of `code_script.rs`; its header says how). `code-plan.txt` needs a picture at `HOMEDIR/shot.png` and port 18093 free.
  - Company models: `CODE_VENDORS=PORT code-run.sh` starts `fake_vendors.py` too and turns the choice of models on
    (`LLM_PANEL_QT_CODE_VENDORS`): `profiles.txt` (the editor), `keynote.txt` (what protects the key, at 125 %), `code-models.txt`, `code-models-more.txt`. Steps:
    `editor:ACT[=VALUE]`, `codemenu:model`, `codewait:server|waits|need`. Without it Code uses one scripted model.
  - `code-shapes.txt` and `chat-shapes.txt` measure long answers as they stream (code, tables, chips, words, thoughts:
    "code 600 5" is 600 lines 5 ms apart; `spin:1` asks for every frame). `code-end.txt` (the transcript stays at its end; a
    failed edit's name), `fix-focus.txt`, `fix-start.txt`, `setup-full.txt` and `seen.txt` (how often the card is looked at;
    its header says what the home needs) fail the run by themselves: drive.py's `says TEXT` and `count FILE S MIN MAX`.
  - `select.txt` (`MON=1920x1300`): selecting, links and copying with a real pointer on the lines' lower edges; fails by itself.
  - Web search: `CODE_SEARCH=18095 code-run.sh` starts `fake_search.py` (dsh's proxy then too, so plain http pages open):
    `web-search.txt` (Settings), `code-search.txt` (the rows and cards), `code-answers.txt` (questions, plans sent back, a page's size, Chat and back,
    Compact; its header says how). `server-proxy.txt` (drive.py alone): a local model with a proxy in the environment. Step `websearch:…`.
  - Theme scenarios (`THEME=<key>` in the environment; drive.py puts it for `THEME` in a line): `themes-chat.txt`,
    `themes-pages.txt` (home seeded by `mcp-seed.py`), `themes-code.txt` (with `code-run.sh`), `themes-scale.txt` (1.25, 1.5
    and the text sizes): pictures of every screen. `themes-live-chat.txt`, `themes-live-art.txt`, `themes-live-code.txt` change it under what's open;
    `themes-same.py` compares those with the same screen opened in that theme. `themes-system.txt` with `scheme-portal.py`, a stand-in
    portal for the private bus (it refuses the user's): the desktop's setting, the picker's keys, Ctrl+K, a restart. Step `stay:`.
  - Polish scenarios: `polish-code.txt` (the transcript's rhythm, tables, plan; with `code-run.sh`), `polish-chat.txt`,
    `polish-new.txt` (a new chat, the messages over the composer), `polish-models.txt` (40 models, less motion) and
    `polish-rail.txt` (Start and Stop from the rail). Steps: `toast:!TEXT` (an error), `toast:!!TEXT` (stays),
    `manymodels:N`, `calm:1`. `key` goes to the window with the focus and doesn't wait for `app` steps: put a `mark`
    before it, and run scenarios with keys one at a time on a display.
  - `fix-chat.txt` (formulas, old replies' names) and `fix-code.txt` (with `code-run.sh`: a compaction, its Stop, a message that waits, the list's gap: step
    `codegap`): pictures; the second fails by itself when a title touches its time.
  - Parity scenarios: `parity-temp.txt` (temporary chats, instructions, presets, Compact's menu), `parity-chat.txt` (on
    a home seeded by `parity-seed.py`, run with `design/qt/drive.py`: edit, Get a reply, files and summary in full,
    folders, text size, Esc, artifacts saved), `parity-code.txt` (with `code-run.sh`: the Code screen's keys).
  - Chat scenarios: `chat.txt` (thinking, done, Stop, an error), `chat-down.txt` (a stopped model: the note, a send
    given back), `chat-b.txt` (pins and folders, the thought, the reply's actions, Remember this, the menus, Search
    in this chat, the palette, a held message, two versions of an artifact), `chat-b-pointer.txt` (the same with a
    real pointer and keyboard: run it with `design/qt/drive.py`, which adds `find`); Part C's `partc-server.txt` (the
    model card's states, its menus, the log, a failed start, a remote profile), `partc-settings.txt` (every page, the
    search, the editors, the memory note's two modes, a larger text, Enter sends off), `partc-tools.txt` (the Tools
    menu, tools opened as stand-ins, the quit prompt), `partc-fixes.txt`, and `partc-compare.py` (the compare sheets,
    into `design-shots/`); the MCP page's `mcp.txt` (on a home seeded by `mcp-seed.py` after `--demo-data`, the
    catalog from `mcp-catalog.json`), `mcp-found.txt` and `mcp-many.txt` (`mcp-seed.py HOME found|many|none`: an empty list
    beside other apps' servers), `code-mcp-add.txt` (servers added with a session open; its header says how) and the wizard's `setup.txt`, `setup-fail.txt`, `setup-nogpu.txt`, with
    `mcp-setup-compare.py` (sheets into `design-shots/qt-mcp-setup/compare/`); `QTKIT` in a scenario line is `qt/kit`; drive.py's `waitexit` waits for an app that quits by itself; `one-window.sh`: the egui and
    Qt apps both ways round, the second launch raising the first; `switch_drive.py`: the whole switch from LLM Panel in a home like the user's (install, start, raise, an app, the Code screen, the daemon, undo), in a wall with a process list and network of its own. drive.py types with `text WORDS`, right-clicks
    with `rclick`, and `key` takes any one character; the app's `rect:` step finds buttons in menus and dialogs too.
  - **README pictures** (`qt/kit/readme/`): `seed.py HOME` (invented chats, the project "shelf", a made-up card and memory), then `stage.sh chat.txt`,
    `share.txt`, `wizard.txt`, `theme.txt` (`THEME=graphite`, `chalk`) and `CODE=1 stage.sh code.txt` (its scripted model is `code_llm.py`, given to `code-run.sh` by
    `CODE_LLM`), then `finish.py SHOTS/raw assets/readme` (WebP; writes a stand-in address over the loopback one). Look at each, on white and on dark.
  - For the owner's own try on the real screen, `qt/kit/try.sh` runs the built app on a throwaway home with the demo
    chats and the scripted server (`LLM_PANEL_QT_FAKE=1`, a socket in its own runtime folder) and removes both on
    exit. Never run it in a test.
- Windows: `.github/workflows/qt-windows.yml` (by hand only, not run yet) builds it with Qt for MSVC and windeployqt;
  the Windows workflow leaves the Qt app out until then.

## Design
LocalLM's window is Graphite, the default, or one of five other themes (Umber, Onyx; Chalk, Vellum, Fog): `design/` holds
them, `design/system/tokens.toml` Graphite's values and all sizes, `design/system/themes/*.toml` the others' colours,
`qt/qml/Theme.qml` what the window uses (see "Themes" under "Qt app"). Graphite's values stay as they are.
The egui app (Windows, going away) has a fixed Archcraft "Lilac & Rose" accent, `#e58fbd`, with Inter + JetBrains Mono, Phosphor icons and Noto Emoji (all in
`assets/`). It doesn't read KDE colours. The user cares a lot about looks: new UI must match.

## Platform
Linux x64, and Windows 10 (1903+) / 11 x64, merged in `1cf65a2` (compiled and run under Wine only, not yet tried on a
Windows PC).
- All OS code is in `src/platform/`. Linux: Unix sockets, signals, process groups, `PR_SET_PDEATHSIG`, `/proc`. Windows:
  named pipes with a user-only DACL (named like jcode's, from the path), "kill on close" job objects, Toolhelp
  snapshots, ACLs, `LockFileEx`, ConPTY through alacritty. Product code decides with `platform::WINDOWS`;
  `tests/platform_boundary.rs` fails on `libc::`, `windows_sys`, `cfg(unix)`, `Command::new(` and the like outside it.
- On Windows: data in `%USERPROFILE%\local-llm` (`HOME` is set from the profile when missing); the exe is a windowed
  program, and CLI subcommands print to the console they were started from (`start /wait llm-panel status`).
- The gate fails closed on Windows too: a crash exits 2 (`exit_on_signals`) and the panel kills with exit code 2. A
  kill from elsewhere (Task Manager: code 1) still reads as "allow" to jcode.
- jcode's command tool runs `cmd.exe /D /S /C` on Windows, so `guard.rs` reads cmd.exe and PowerShell lines there.
- Windows has no process groups. `proc::signal_group(pid)` ends the jobs made for `pid`, and reaches the process and its
  tree only while `pid` is a process started from LLM Panel (running, or ended but still open), checked by its recorded
  parents and start times (`started_here`). `descendants(pid)` is empty once `pid` is gone. Windows reuses pids and
  keeps a dead parent's pid in its children, so pass only your own children and keep the `Child` until it's reaped.
- Linux launch buttons (OpenCode, Aider, Hermes, DeepSeek) use the first terminal app on the PATH: Konsole, Ptyxis,
  GNOME Console, GNOME Terminal, kitty, Alacritty, Ghostty, WezTerm, foot, xdg-terminal-exec, then xterm. With none, an
  error lists them (`desktop::terminal_command`, tested without starting anything). Ptyxis gets `--standalone`: a
  running Ptyxis gives new windows its own environment, and the API key would be lost (Ptyxis 50.1). Ptyxis starts
  programs through `systemd-run --scope`, so on a private D-Bus session every launch exits with status 1; put a
  stand-in `systemd-run` first on the PATH to test it.
- **DeepSeek Harness button:** `dsh web --patch ~/local-llm/dsh-patch.yml` in a terminal. The patch is the active
  profile's model, then `src/dsh/privacy.patch.yml`, which turns off everything that reaches DeepSeek: telemetry, the
  thumbs and /feedback, session-log uploads, the account and DeepSeek's models, DeepSeek web search, the Plugins page
  (installs, npm update checks, the market), recommendations and upstream skills. `web_fetch` stays. Every row the
  layer names must exist in dsh's web profile (dsh warns about one it can't find), and `plugin-manager` must stay on.
  `dsh::tests::write_a_launch` (ignored) writes the exact patch and environment for a check in a network jail.
- Hermes and DeepSeek Harness are hidden on Windows; OpenCode is found, not installed; `install-service` is an HKCU Run
  entry; Basalt starts as `basalt.exe serve` (`start-server.cmd`).

## Recent changes
Installed on the user's PC: the code of `82c5001` (2026-12-23, 11:29). `main` has everything below, but for branches said to be not merged.
- **2026-12-23, pictures fit Glimmer** (branch `claude/glimmer-pictures`, not merged): a 3.2 megapixel picture from another device ran out of the card's memory, and its
  program tried it again for ever. Pictures are made smaller before Glimmer gets them, on all three ways in, and one that doesn't fit is told once, in words (see "Pictures"
  under "Glimmer"). Stand-in engines and the real dsh in the jail only: the limits are guesses until `tests/glimmer_pictures.rs` has run on the real card. Seen and left: Chat's
  attaching ignores a photo's EXIF turn, for every model.
- **2026-12-23, README and licence** (branch `claude/readme`): the README is written anew for LocalLM, with new pictures (see "README pictures"); the old
  one's speeds and benchmarks had no source and are gone. LocalLM's own code is under MIT (the user's decision). The GitHub releases hold no files now, so
  Linux is built from source: a new computer runs `target/release/locallm`, whose wizard installs it (`install-local.sh` wants `~/local-llm` to be there).
  Glimmer alone is a whole setup too (its tab is there at the first run, and it's in use when there's no Qwen), but only Qwen's setup copies LocalLM itself
  into `~/local-llm/bin`: after Glimmer alone, `install-local.sh` does. The wizard doesn't install dsh; the README gives the npm command, not tried on an empty computer.
- **2026-12-23, the model's name and context for other devices** (`82c5001`): the list of models says both in every state and for
  both engines, and Settings › Model shows them with Copy (see "The list of models"). `SettingRow` has a `note` (a plain line under a value), and a value too
  long for its row loses its middle, not its end without a sign (Model file in a narrow window). Stand-in engines on loopback only; not tried: the real engines, another device, Windows.
- **2026-12-22, Think's menu** (`3e546dd`): Glimmer's note for Off ran over "Off" and out of the menu. A row that puts something of its own at
  its right end says how wide it is (`MenuRow.trailing`), so the menu makes room. Kit scenario `think-menu.txt`.
- **2026-12-22, small faults from the last check** (branch `claude/fix-chat`, in `main`): replies keep the name of the model that wrote them;
  formulas read as text; a compaction in Code shows and can be stopped, and its request comes from the cache at every Think level; Think Off on Glimmer hides
  the scrap of a thought; a gap between a session's title and its time. See "Who wrote a reply", "Formulas", "A compaction shows", "Compaction" and "Glimmer".
  Run once with the real Glimmer (Think Off with formulas; a Code session at Low: 97 % of the compaction's prompt from the cache, none before). 942 workspace
  tests, 64 jail tests with and without a key. Not tried: a real compaction that starts by itself (dsh sends the same events), the real Basalt, Windows.
  `code-plan.txt` waits 90 s for an approval that never comes, before this too; `parity-chat.txt`'s step `zoom:` now belongs to the artifact pane.
- **2026-12-22, small artifact faults** (branch `claude/fix-artifacts`, in `main`): a component 100 % high fills the pane, a saved page
  and its app; Preview | Code always shows what is; React's errors say what's missing; a blocked picture or font isn't red (see "A component's page" under "Qt app").
  The plan card could light another mode than Build it would use (after Keep planning). A real 3D scene was seen filling only in Firefox, saved. Not tried: a real model,
  the real screen, Windows.
- **2026-12-22, Glimmer** (branch `claude/glimmer`, in `main`): a second local model with its own engine, and its setup (see "Glimmer").
  Run for real: each preset, Chat with code, a picture and an artifact, Plan with a question, Build with tests, Stop, the idle stop, the share switch on loopback, a card too full before
  and during the load. 97 to 99 % of a Code step's prompt came from its cache. Not tried: a whole real install, a swap between both real models, another device, Windows.
  904 workspace tests, the jail suite with and without a key.
- **2026-12-22, checked with the real model** (`87c2994`: search, MCP page and themes together; Basalt, a test home, the user's
  own SearXNG): nothing that would hold up an install. A search takes 1.6 to 3.7 s; Plan searched, opened pages and planned with no card;
  an address of this computer asked first; an MCP server added while a session was open was used 2.6 s later. 804 workspace
  tests and 61 jail tests (with and without a saved key) pass. What it found is fixed on `claude/small-fixes-4`.
- **2026-12-22, the wider libraries** (branch `claude/artifact-pages`; not merged): some 50 more libraries for artifacts, and code colours and
  formulas in documents (see "The wider libraries" under "Qt app"). The program goes from 46.5 to 50.5 MB; start, memory and how fast a page
  opens stay the same. 3D pages were seen drawing only as saved pages in Firefox with software drawing: the private display's web engine has no
  WebGL. Kit: `more-libs-3d.txt`, `-play`, `-react`, `-docs`. Not tried: a real model, the real screen, sound, Windows.
- **2026-12-22, more for artifacts** (branch `claude/artifact-pages`, in `main`): Recharts, Lucide, jQuery,
  Bootstrap and Font Awesome are built in (2.4 MB; the program goes from 43.7 to 46.5 MB), and what an artifact saves is
  there after a quit (see "What models really write" and "Saved data" under "Qt app"). Start, memory and how fast a page
  opens stay within the noise of the runs before. The canary hears nothing. Not tried: a real model, the real screen, Windows.
- **2026-12-22, the artifact pane's tools** (branch `claude/artifact-pane`, in `main`): Ask for a fix, size and
  PNG / SVG for drawings, Open as artifact, What changed (see "The pane's tools" under "Qt app"). Also fixed, there before: a page that saved a
  file over about 16 KB hung the window for good (`keepFile` read Qt's request body with `readAll`, which never ends there).
  Kit: `pane-zoom.txt` then `pane-files.py HOME`, `pane-fix.txt`, `pane-long.txt` (500 messages), `pane-keys.txt`, `pane-looks.txt` (homes
  by `pane-seed.py`), `apps_drive.py zoom`. Streaming in 500 messages with the pane open: 60 frames a second, as before.
  Not tried: the real file dialogs, a real model, a touchpad's pinch, Windows.
- **2026-12-22, artifacts looked through** (branch `claude/artifacts-check`, in `main`):
  about twenty faults, see "What models really write", "What a page asks its window for" and "Saved data" under "Qt app".
  Main ones: blocks with slips weren't read, and Maven's `<artifact>` became one; an error while a page loaded was wiped at
  once; a page in an endless loop kept the pane; all artifacts shared one localStorage; copy, save, file pickers and full
  screen did nothing; dialogs were black on black; Enter didn't press a dialog's button (`AskDialog`, everywhere);
  diagrams didn't follow the theme; the pane showed a replaced version as the chat's. Kit: `artifact-slips.txt`,
  `artifact-asks.txt`, `artifact-versions.txt`, `apps_drive.py versions`. The canary still hears nothing. Not tried: the real file
  dialogs (tests answer for them), a real model, Windows.
- **2026-12-22, use from my other devices** (branch `claude/share-model`, in `main`): Settings › Model opens
  the local model to the user's Tailscale network (see "Use from my other devices"). The idle unload no longer stops the model under a
  request from another device or from any program here (before: only a few known programs, by pid). Checked on loopback with scripted
  models and the official clients; not tried from another device on the real tailnet, nor with the real Basalt.
- **2026-12-22, faults from a check with the real model** (branch `claude/small-fixes-4`, in `main`): SearXNG is asked in the desktop's language; long web pages come without menus and in parts, and search
  engines' own pages are refused while search fails (see "Web search"); a question is one row with its answer and a plan sent
  back isn't red, reopened too; WEB rows say the page's size and time; Chat and back keeps what's open and the thoughts; the
  meter after Compact (see "Qt app"). With `HTTP_PROXY` or `HTTPS_PROXY` set and no `NO_PROXY`, the window asked the
  proxy for 127.0.0.1 and a running model read "loading" for good: each program adds this computer to `NO_PROXY` at its
  start (`platform::direct`). dsh gets no proxy settings, as before. Scripted models and a private display only; the
  Windows code only compiled.
- **2026-12-22, selecting takes the line under the pointer** (branch `claude/select-fix`, in `main`): on a line's lower edge (and the first line's upper one) a double click or drag took words of the next line, and
  links didn't open, in every text with fixed lines. See "The pointer over a text" under "Qt app". The unit test
  `the_pointer_takes_the_line_it_is_on` double-clicks each row of pixels of 16 kinds of text at the four text sizes. Looks and frame times as
  before.
  A table's words no longer stay bold after they were selected (`Tools.redraw`; `a_cleared_selection_leaves_no_mark`).
  `themes-live-chat.txt` wants `qt_twin.py`'s chats, and clicks in its list now, not wherever `locate` lands.
- **2026-12-22, web search** (branch `claude/web-search`, in `main`): the agent had no search
  provider at all, and Plan refused `web_search` and `web_fetch`. Both work now, in every mode (see "Web search"). Checked with
  stand-ins for the three services, with the local and a company's model; `web_fetch` also on example.com and iana.org.
  Real results came only from curl (three DuckDuckGo requests, the third blocked), never through the app.
- **2026-12-22, the MCP page says what it found** (branch `claude/mcp-page`, in `main`): an empty
  Installed list names other apps' servers with an Add for each, "On this machine" has its number from the start, and
  Code's plug opens Installed. A server added while a Code session is open reaches it about 2 s later (before: never, and
  a new session's first request went without the tools). Nothing waits for a server: a message sent within those 2 s
  goes without its tools. Jail test `a_server_added_reaches_the_open_session`, with a remote server that wants a key
  (`tests/dsh/mcp_http.py`). 778 workspace tests and the jail suite (58) pass, the MCP and Settings scenarios with no QML warning.
- **2026-12-22, themes** (branch `claude/themes`, in `main`): five beside Graphite, a picker, and
  going with the desktop's light or dark setting (see "Themes" under "Qt app"). Graphite looks as before, pixel for pixel but
  for the new section in Settings. Checked on private headless displays with scripted models: every main screen in every
  theme, changes during a streaming reply, with a running command and with an artifact open; frame rates as before.
  "Go with the desktop" was tried with a stand-in portal only, never the real desktop. Windows not looked at.
- **2026-12-22, last fixes before the install** (branch `claude/last-fixes`, from `claude/speed-fixes`; in `main`):
  - A reply that starts with code or an artifact showed as empty until its chat was opened again: its first row began as
    an empty text, and a `DelegateChooser` never chooses again for a row it has. A row whose kind changes is taken out
    and put in again (`rows::change`; the Code screen's list did so already). Kit: `first-rows.txt`, `first-place.txt`,
    `code-first.txt`, with drive.py's `drawn` and `codedrawn`, which look at the pixels; markers `[[code]]`, `[[page]]`,
    `[[table]]`, `[[say]]WORDS`.
  - Enter on the Code screen lost the words whenever the agent couldn't take them (the model stopped, a compaction, the
    first second after Chat). The composer keeps them until the engine has them (`CodeState::submit`): what passes by
    itself is waited for (`CodeState::waits`; a stopped model is started if `auto_start` is on; an edit, Esc or "Don't
    send yet" takes it back), the rest stays with a toast that says why. What the agent never read comes back too: refused
    by the engine (`agent::NOT_SENT`), lost with a crash, or steered in just before Stop, which empties dsh's inbox. The
    engine's changes to the composer reach the window as `Code.words(was, now)`, so words typed since stay. Kit: `code-enter.txt`.
  - A task in Review mode that ends with files listed opens the pane on them (`CodeState::review_ends`), once per end; a
    pane that's open already keeps its tab. Closed, its button carries the count of files that wait. Kit: `code-reviewpane.txt`.
  - The note about rejected files told the model that every file it had created was gone. It speaks of the files it names
    only, in words that hold for one file, all of them, or some after others. `split_rejected` still reads the old words
    and LLM Panel's name in older sessions.
  - The context meter shows the estimate while a chat's first reply streams (it read 0).
- **2026-12-22, speed and small fixes after the audit** (branch `claude/speed-fixes`, from `claude/final-merge`; in `main`):
  - Compacting a company's chat asks at the last reply's thinking level, so its cache holds. Made-up servers only.
  - Long code blocks and tables stream smoothly again (software-rendered; the Code screen, frames a second): 600 lines 38
    → 60, 1,500 lines 18 → 59, a table of 120 rows 43 → 56, of 300 rows 10 → 53. Left: single frames of 50 to 110 ms with
    long tables, which Qt lays out whole.
  - The Code transcript stays at its end when the composer grows or the window shrinks; a failed edit says which file
    beside the open pane; Tab stays in Settings and the wizard; a refused send says where Start is with the sidebar folded;
    no `nvidia-smi` while the window is hidden; setup asks before a download the disk has no room for.
  - The design gallery has a stand-in for `Tools`.
  - Known, left as they are: the first switch into Plan in a running session makes the model read the conversation again,
    once (dsh adds `exit_plan_mode` to its tools, which stand at the start of the prompt; a session that starts in Plan
    never pays). The model for Plan and Build is worked out again at each look, 0.4 s of the Code thread's time for 300 words with
    40 profiles (70 to 80 ms with a few); kept answers could go stale and send words to the wrong model.
- **2026-12-22, tonight's five branches in one** (branch `claude/final-merge`, in `main`: `claude/safety-fixes`,
  `claude/guard-fixes`, `claude/review-fixes`, `claude/small-fixes-3`, `claude/qt-polish`, all from `a58c1b3`). Scripted models and
  made-up keys only, private displays and the jail only, this kernel (ptrace_scope 1) only; Windows not looked at.
  - **Which model, which mode:** the words could go to another model than the screen named; a mode set in Settings didn't
    reach the gate; a step prepared as the model changed ended the turn; a plan whose model was refused left the agent
    waiting; memory turned off still went out in new Code sessions; a file taken off an edited message was sent; the local
    model never unloaded after dsh died with a plan waiting; Esc didn't close the Code pane.
  - **The guard and the API keys:** the agent could read the keys' file (`xargs`, `git diff --no-index`, a failed `cd`, any
    script): it's in a folder of its own, hidden by a namespace (see "The wall"). In Turbo and Review a keyword
    (`if …; then rm -rf ../x; fi`), a failed `cd` or `find -exec sh -c` ran without the card: the guard has a shell
    reader. "Always allow" for a command held in any folder.
  - **Review and the user's own work:** after a quit or crash in a task, everything changed since was listed as the
    agent's; Reject wrote over edits made after the list, wrote through a folder replaced by a link, turned links into
    files, and deleted a file over 8 MiB the agent had only moved; the agent didn't hear of rejected files once the screen
    was left; a failed snapshot dropped what was typed since. See "Review" under "Approval modes". Limits: what the user
    changes while an agent's command or subagent runs, or before an edit of the agent's to the same file, still counts as
    the agent's (what Reject takes out is kept). There's no Undo for a Reject in the window.
  - **Small fixes:** a summary cut at its limit no longer replaces the chat; cut replies say so; thinking isn't in the
    context meter. A chat whose save failed is saved again at quit (`Core::unsaved`, told on the desktop if it still
    can't be), and nothing is said to be saved, moved or deleted that isn't. The install script's undo and the profiles
    after it; an endpoint's key stays with its server. Save as and Export ask about a file the dialog didn't. The MCP
    page's project is the Code screen's. An early edit in a full chat doesn't compact it; a refused edit comes back as
    that edit. SIGTERM (a logout) saves the reply so far and closes with no quit prompt (the chat thread sees
    `stop_requested`). Test servers bind port 0 themselves and say which they got.
  - **Polish:** the Code transcript has Chat's rhythm and drawing, blank thoughts are gone and others fold into the head or
    a step, tables and inline code follow the design, small text is 12 px at 4.5 : 1 or better, the status bar repeats
    nothing and has the git branch, a new chat's composer starts in the middle, errors stay until they can be read, menus
    stay in the window and scroll. In small windows nothing draws over itself, and the model can be started from the rail
    (there was no way before). See "Shared look" under "Qt app".
  - **Found while joining them:** a plan built in Review during a task that had its snapshot took a second one, so what
    the agent changed before was no longer listed (`CodeState::build`). A model that took longer to load than the idle time could be unloaded as it got
    ready (`Core::was_ready`). `install-local.sh` didn't see running programs when `~/local-llm` is a link.
  - Checked on the joined branch: 763 workspace tests, 57 jail tests three ways (no key, a key saved, scopes), every kit
    scenario, `switch_drive.py` and `apps_drive.py`, with no QML warning. `code-run.sh` resets the project at each
    launch, so a scenario about what a quit leaves must do both starts itself (as `code-review.txt` does).
- **2026-12-22, models from companies** (branch `claude/model-vendors`, in `main`; it has `claude/qt-combine`
  `129971c` in it): DeepSeek, OpenAI and Anthropic with the user's own keys in Chat and Code, a key file, and a model for
  Plan and one for Build (see "Models from companies"). A plan's row now says "you approved it". 688 workspace tests, 46
  jail tests and 42 kit scenarios pass, with scripted companies only: no real key was used.
- **2026-12-22, audit fixes** (branch `claude/audit-fixes`, in `main`): the Qt audit's bugs B1 to B20, but B15 (it was
  in the `Console` the new terminal replaced). Serious ones: the idle unload stopped a Code task; Review missed
  turns dsh starts itself; an indented patch header changed files outside the project; a plugin could be put into
  dsh's settings; a command typed into a terminal in parts got past Plan and Turbo; a browser the agent opened was
  killed at quit; an unreadable `panel-state.json` was replaced by defaults. Small ones: temp names, the memory note
  (encodings, two programs at once), saved group numbers, the profile editor, the sandbox after a failed set, cards
  when Plan is picked, Hermes at quit, thinking in the context meter, the MCP list, NAT64, ended apps. The toast shows on every
  screen now (it was inside the chat, so errors in Settings and Code were never seen). Each has a test;
  the agent ones run against the real dsh in the jail and in scopes.
- **2026-12-22, two Code screen fixes** (branch `claude/qt-combine`, in `main`): after Rewind a server left running
  read "stopped with the agent" (dsh forks the session; the job stays the first session's, and its fork's
  `session/end-seed` says `inherited`). It reads "in background" now, and its end comes from the first session's
  events (`Worker::watch_inherited`); one that ends while the screen is left reads as ended at once
  (`CodeState::commands_ended`). And a killed dsh is no longer sometimes said to have "lost its gate": the gate's
  socket closes just before the process counts as ended (`platform::proc::ending` reads the kernel's exiting flag).
- **2026-12-22, chat speed** (branch `claude/chat-speed`, in `main`): four things that did work twice. A compaction's
  request now starts with the last reply's whole prompt (it shared 46 characters before), so the model server reads
  only the last answer and the question for the summary (see "Compaction"). A streaming code block colours only its
  new lines (20 KB of code: 35 → about 0.2 ms an update), and a finished reply keeps those colours, so the window's thread
  doesn't colour it again (30 ms for 20 KB). Four tools the agent may never use are no longer described to it (39.1 →
  31.5 KB of tool descriptions). Not tried with the real model: whether the memory note stays out of a summary, and the
  cache hit in `server.log`.
- **2026-12-22, long Code sessions** (branch `claude/code-speed`, in `main`): a session got slower as it grew: each
  streamed word made every row again, and each edit rebuilt every diff of the hidden Changes tab. Now only changed rows
  are made (see "Long sessions stay quick" under "Qt app"). At 1,200 rows a streamed word costs the Code thread 17 to
  29 µs (was 30 to 34 ms, 49 to 56 with steps open); opening takes the window 0.15 to 0.18 s of CPU (was 3.9), ten
  edits 0.1 s (was over 47, not finished in a minute), and the app ended at 247 MB (was 6.8 GB).
- **2026-12-22, MCP servers in the Running list** (branch `claude/qt-combine`, in `main`): a server could read "exited"
  for good while it ran: dsh starts it as a short probe, then for real, with one row id, and a scan between the two
  ended the row. A later process now brings it back (`watch::servers_back`), also after a Stop and turning it on again.
- **2026-12-22, a full terminal in the Qt app** (branch `claude/qt-terminal`, in `main`): the pane's Terminal is the
  user's shell on a PTY, drawn by `TermView` (see "Qt app"); it replaces `Console`, which ran one command without
  input and left it running after a crash. The shell's life, its input bytes and their tests moved from egui's
  `terminal.rs` to the engine's `term_core`. Both apps' shells now end after a crash too, whatever handles the
  hang-up, and get none of LLM Panel's own variables. A bracketed paste can't be ended by text hidden in it. The quit
  prompt counts on its own clock. On a private headless mutter in the GPU wall with real keys: vim, nano, less, a
  resize, dead keys, `yes` at 60 fps with no frame over 25 ms, a crash of the app with nothing left but the detached
  `sleep`; no QML warning. Not looked at on Windows (the user put it aside), nor with a real input method.
- **2026-12-22, LocalLM** (branch `claude/qt-switch`, in `main`): the Qt window becomes the app on Linux, under a new
  name. `locallm` is a small command without Qt that runs `locallm-app`; setup, the bundle and `install-local.sh` install
  the two; the egui app stays for Windows only. The Code screen: a call Plan mode refused reads "refused · Plan mode",
  and one the user denied or stopped at its card reads as not run, live and reopened (reopened, a command read
  "exit 0"; `code_state::is_plan_refusal`, `USER_DENIED`). `switch_drive.py` passes (30 checks), and so do the kit's
  scenarios with no QML warning, on private headless displays in the GPU wall. Never tried on the real screen.
  Start to first frame, software-rendered: 386 ms through `locallm`, 390 ms direct; `locallm --version` 2 ms.
- **2026-12-22, Qt parity with egui** (branch `claude/qt-parity`, in `main`): what the egui app's Chat had and the Qt
  app didn't: temporary chats, a chat's instructions and presets, Compact by hand, editing a message, Get a reply,
  pictures, files and the summary in full, folders renamed and deleted, the missing keys; and the pane's Save as… and
  Open in the browser (see "Qt app"). `Placeholders.qml` is gone. Engine: `Cmd::NewTempChat`, `SaveChat`, `RenameFolder`, `Reply`, `Core::attachments`. Left out: Compare (the
  user's choice), what belongs to jcode only, installing or removing Hermes and dsh, the Hermes dashboard.
- **2026-12-21, Code screen resume fixes** (branch `claude/code-resume-fixes-54ae54`, in `main`): opening an older
  session failed with "Couldn't set the sandbox: permission: no live session" (dsh sets a preset only on a live
  session; the panel now resumes it first, and request ids no longer repeat from one start to the next, which made
  dsh skip the first prompt). After the agent died, Try again left the killed command "in background" and its
  Running row ticking, and added a "New session" row: dsh's commands now end with it, a call it never finished reads
  "not finished", and the session is listed again once live. Jail tests
  `a_saved_session_resumes_in_every_mode` and `a_session_cut_off_by_a_dying_dsh_reopens_clean` (jail and scopes);
  kit `code-resume.txt` and `code-error.txt` pass on a private headless mutter in the GPU wall with no QML warning.
- **2026-12-21, Qt small fixes** (branch `claude/qt-small-fixes-df6c19`, in `main`): the design gallery runs
  again (stand-ins for `MessageModel` and `Backend` in `design/system/standin/`); the artifact pane's link and
  refused-load rows are `ArtifactBanner`s; the quit pictures are on the overview sheet; MCP Check without dsh
  probes the server itself (`mcp::probe`: stdio, Streamable HTTP, SSE; no jcode); recent projects say "N
  sessions · when"; the agent-stopped state as `code-error.png` draws it (scripted: `code-error.txt`); the
  Running list's failed count is the engine's; Ctrl+K's "MCP servers" opens the page. Settings › Code agent ›
  Limits still needs a running dsh (see "Qt app"). On a private headless mutter in the GPU wall: the touched
  scenarios pass with no QML warning.
- **2026-12-21, artifact apps wired into the Qt app** (branch `claude/artifact-apps-2-aa8aa6`, in `main`):
  Install as app in the pane, the update offer on a card, Settings › Apps, and `llm-panel-qt --app <id>`
  with its own profile, lock, socket and Internet switch (see "Qt app"). On a private headless mutter in
  the GPU wall, with a fake HOME and its XDG folders: `apps_drive.py`'s 85 checks pass with no QML
  warning (launchers only in the fake home; storage kept per app and across restarts; every canary row
  blocked off and on, the local listener heard nothing; nothing left after Remove).
- **2026-12-21, Qt MCP page and setup wizard** (branch `claude/qt-mcp-setup-9dd9ce`, in `main`): Settings › MCP
  servers is the real page (three tabs, the editor, Paste JSON, Install, the project's servers and answers) and the
  setup wizard runs at the first run and from Settings, every design state (see "Qt app"). Engine: `mcp::Answer::at`;
  a flag naming "path" is no longer masked as a secret (`secret_word`: "pat" only as a word, egui too);
  `setup::download_detail`, `setup::place_setup_profile`, `run_setup`'s `install_self`; `platform::sys::disk_free`.
  On a private headless mutter in the GPU wall: the four scenarios pass with no QML warning, nothing reached the
  network or installed anything (catalog from a file, Check and every setup step scripted); compare sheets in
  `design-shots/qt-mcp-setup/compare/`.
- **2026-12-21, Qt Settings, model card and Tools** (branch `claude/qt-foundation`, in `main`): Settings as a page
  with every setting the egui app has (Code agent and MCP servers stand-ins), the model card's Start and Stop, its
  two menus, the server log and the engine in the status bar, Tools (Hermes TUI, OpenCode, DeepSeek Harness with job
  1's privacy layer, Aider, each in a terminal for a project) and a quit prompt that handles what they leave running
  as egui does (see "Qt app"). Engine: `Server::own_only` (`Core::own_server_only`: under test, Stop signals only the
  pid the core started), `server::engine_name`, `Core::set_profiles`, `recent_projects` / `remember_project` /
  `forget_project`; `text_size`, `enter_sends` and `presets` settable. Fixes: a numbered item after a code block keeps
  its number; search snippets drop artifact tags. On a private headless mutter: every scenario passes with no QML
  warning; tests never reached the owner's model server (a scripted one on its own port, stopped by its pid).
- **2026-12-21, Qt Chat in Graphite** (branch `claude/qt-foundation`, in `main`): the restyle (`claude/qt-redesign`)
  merged and wired to the Chat backend (see "Qt app"): the list's pins, folders and times, the reply's thought,
  speed, Copy, Remember this and Try again, the chat's menu, rename in place, Search in this chat, Ctrl+K, a message
  held during a reply, the Think menu, attachments, and artifact versions with a picker. Engine: artifact ids and
  versions are back in `src/old_artifacts.rs` (`Kind::key`, `index`, `index_by`), one copy for the Qt app and its
  apps. The artifact pages are Graphite (colours, Adwaita Mono, a neutral scroll bar). On a private headless mutter:
  the scenarios pass with no QML warning, the canary saw nothing, the first wheel notch scrolls with no click first.
- **2026-12-21, Qt Chat backend** (branch `claude/qt-foundation`, in `main`): Chat in the Qt app goes through the
  engine's `Core`, on a chat thread of its own (see "Qt app"); the artifact rule is back, for the Qt app only, behind
  its Artifacts switch (`Settings.artifacts`); the egui and Qt apps share one lock and socket
  (`daemon::start_window`). Engine hooks for it: `Core::with`, `set_artifacts_rule`, `send_with`, `live_chat` /
  `pending_chat` / `compacting_chat` / `live_speed`; `think_effort` and `artifacts` settable; `SendRejected` carries
  attachments, `StateView` the RAM, `ChatMeta` the message count. On a private headless mutter: streaming into the
  500-message chat at 60 fps with no frame over 25 ms, both ways; the QML is the old one until the restyle lands.
- **2026-12-21, Qt foundation** (branch `claude/qt-foundation`, in `main`): the engine became a library both apps
  use (no files moved; `egui::Context` became `Repaint`), and `qt/` is the start of the Qt Quick app (see "Qt app").
  On a private headless mutter, software-rendered: a reply streaming into the 500-message chat at 60 fps with no frame
  over 25 ms. Artifacts show in the window through Qt WebEngine (on by default): all five kinds render, the first
  wheel notch scrolls with no click first, and a network canary saw nothing. With WebEngine: first frame in 166 ms
  (egui 139 ms), 229 MB PSS idle (egui 113 MB), and 437–488 MB with an artifact open (egui and its viewer 474–487 MB).
  Since merged with main after the artifact removal: the egui app has none, and the viewer's page code and libraries
  the Qt app used moved into `qt/` (`src/pages.rs`, `src/assets.rs`, `src/helper.js`, `src/react-boot.js`, `vendor/`).
- **2026-12-21, DeepSeek Harness privacy** (`a3efdb6`, merged in `f1e6dea`): stock dsh uploaded the conversation to
  `dsh-otel-collector.deepseeksvc.com` after a thumbs up or down (seen in a network jail). The button now starts it
  with the privacy layer and `PRIVACY_ENV` (see Platform). In the jail, with the button's exact patch, only the
  agent's own `web_fetch` and `curl` went out; the old settings reached the collector 11 s after the feedback. dsh's
  Plugins page is gone, and with it the settings on it (web search and fetch, subagent, agent loop, shell); values
  saved before still apply.
- **2026-12-21, artifacts removed** (`4313c0a`, merged in `e012247`): the user asked for the feature to go (the viewer's wheel still failed
  for them on the first turn). Gone: `llm-panel-viewer` (`viewer/`), the cards, the Artifacts switch, the prompt rule,
  the Open button on code blocks, the Wayland activation tokens (`platform::desktop::Activator`, and the
  `wayland-backend` dependency), and the viewer in Setup and in both bundles. Old chats' blocks show as titled code
  blocks (see "Old artifacts"). Tried on a private headless mutter with a fake HOME (Chat and Settings screenshots);
  Windows checked with cargo-xwin only.
- **2026-12-20, artifact wheel** (`71ae718`, merged in `b91bc9d`): the mouse wheel did nothing over a Markdown or
  plain HTML artifact until something changed the page's size (WebKitGTK counted the frame, hidden while it loaded, as
  not scrollable). The frame is now covered while it loads instead of hidden; it looks the same. On a private headless
  mutter the first wheel never scrolled before (21 runs) and always did after; not tried on the NVIDIA session or on
  Windows.
- **2026-12-20, audit fixes** (merged in `76ea4ad`, `e973814`, `015d4e2`, `05db390`, `2c10d34`): the 5 high and 12
  medium findings of five audits; the 40 low ones are still open. All pass together on Linux (counts under "Build,
  test, install") and the Windows build compiles with no warnings. Not tried in a real window; Windows only under Wine,
  branch by branch, and in CI.
  - **Code screen** (`4ff5b62`): Review's Reject deleted the user's files the snapshot didn't watch (ignored by git, or
    in a `SKIP_DIRS` folder) once the task made git see them; the snapshot now records them. Stop during the
    snapshot, then sending again, let the old snapshot send the new message and the agent's first changes went
    unlisted. Review picked while a new session's first message waited took no snapshot. Try again dropped the
    session, and a death mid-compaction kept the composer locked. Stop lost a message that hadn't gone yet.
  - **Agent safety** (`e031988`): "Always allow" for edits covers the project only; any call that names LLM Panel's
    own folder `~/local-llm` asks in Review and Turbo too; the panel stops jcode if the gate program is removed or
    changed; a card nobody answers is a no after 24 h (jcode's hook limit is now a year); `link/..` counts where Linux
    puts it; a project MCP server named `llm_panel_` can't pass as LLM Panel's own; quitting no longer kills apps the
    agent opened through the desktop's launcher (Linux).
  - **Chat and server** (`2c4dc4d`): Stop on a profile could stop another server with the same model file on another
    port (now it's the server on the profile's port); a Send pressed while the model started went into whichever chat
    was open by then (`QueuedSend` keeps the chat and the edited message, else a toast says nothing was sent); Stop
    didn't stop a request on Windows while the server sent nothing (`unless_cancelled`; found by the first CI run).
  - **Links and AltGr** (`aa214be`): clicking a link in a Chat reply did nothing (egui's `open_url` needs eframe's
    `links` feature, which the build leaves out); http, https and mailto now open with the system's default program,
    with no shell. On Windows the TUI types AltGr characters: crossterm reports AltGr as Ctrl+Alt, so a Ctrl+Alt key
    whose character isn't an ASCII letter counts as text.
  - **Platform** (`a7b6fa1`): on Windows, ending a group whose leader was gone could reach unrelated processes;
    `signal_group` now reaches only processes started from LLM Panel, and `descendants` of a gone pid is empty. The
    Linux launch buttons find Ptyxis (the user's desktop), foot and xdg-terminal-exec, and say when no terminal is
    found.
- **2026-12-20, building the Windows zip on Windows** (`85ae605`): PowerShell versions of the two Windows build scripts
  (`packaging/jcode/build-windows.ps1`, `packaging/windows/build-bundle.ps1`) build the zip on a Windows PC with plain
  cargo and Visual Studio Build Tools, no Linux needed, and `.github/workflows/windows.yml` builds it and runs the tests
  on GitHub's Windows runners (the zip is a workflow artifact). `.gitattributes` keeps LF line ends on Windows. Not run
  yet: the first CI run is their first test (see "Build, test, install").
- **2026-12-20, v0.3.0** (`c8e7b4f`, tag `v0.3.0`): the version goes to 0.3.0 for the first release with a Windows
  zip: the GitHub release carries `llm-panel-windows-x64.zip` (sha256 `acb3ec5b…`) beside the Linux bundle
  (`2fcd9cc2…`), and README's Windows section downloads it from the latest release instead of building it on Linux.
  Both files are builds of `c8e7b4f`; the Linux bundle was packed from `target/release` with `LLM_PANEL_BIN`, not from
  the installed binary. The zip ran under Wine (counts under "Build, test, install"): the window, jcode from the zip,
  pictures, paste and the GDI screenshot work. Sending from the Code screen wasn't tried: under Wine the panel didn't
  see a stand-in model server as running.
- **2026-12-20, rewinding a first turn** (`b159dde`): "Rewind last turn" on a session's first
  turn did nothing useful (jcode refuses `message_index` 0, so the message stayed in the session while its words and
  pictures went back to the composer, and sending again gave the agent the message twice). It now starts a new
  session with the message's words and pictures in the composer and leaves the old session as it was; Undo rewind
  resumes it. A rewind jcode still refuses says so and takes the words back out of the composer. Checked on a private
  display with jcode and a stand-in model: the first turn's rewind sends jcode no `rewind`; sent again, the message
  reaches the model once, with its picture, in a new session; Undo rewind brings the old session back; a second
  turn's rewind still keeps the first turn; a first turn in which the agent read a picture rewinds the same way.
- **2026-12-20, pictures on the Code screen** (`d20529c`): the Code screen's composer
  takes pictures by Ctrl+V, the paperclip or a drop, and they go to jcode with the message (and with a steer), so the
  model sees them; the transcript shows them, on resume too, and rewind puts them back (see "Pictures" under Code
  screen). Checked on a private display with jcode and a stand-in model server that logged each request's pictures:
  a screenshot pasted into a Wayland window, copied files (a picture and a text file), a picture alone from an X11
  window, a steer with a picture, a real drag and drop onto an X11 window, pictures waiting while a question was open,
  resume, rewind, and a click that shows one big. Not with the real model (its server was down). The Windows build
  compiles (`cargo xwin check --all-targets`); not run under Wine.
- **2026-12-20, New session fix** (`11f902a`): New session on the Code screen gave back the session just left (jcode
  ties a connection to its first session), so "new" sessions were one and each answer saw the questions before it. A
  new session now gets a connection of its own (`Live::reconnect`). And a resumed session always gets the Think level
  before its first message: jcode could report the previous session's level for it, so it ran at its own. Checked
  with jcode and a stand-in server (separate sessions, Plan and Turbo each in its own, resume keeps its history and
  gets the level) and once with the real model: a new session no longer knew the first one's code word, the resumed
  one did.
- **2026-12-20, screenshots** (`429d7a0`, `4e3701d`): the Code agent's `screenshot` tool, in LLM Panel's
  own MCP server; the panel takes it with the compositor's screen copy, X11 or the desktop portal on Linux, and GDI on
  Windows, saves it with a small copy, and the agent looks at it with `read` (see "Screenshots" under Code screen).
  Ask mode asks first. jcode now gets the desktop session's variables. Tried on private displays only: GNOME 51's
  portal, X11 on Xwayland, GDI under Wine, and the whole call on the Code screen with a stand-in model; the
  compositor path (Sway and the like) against a fake compositor in the unit tests.
- **2026-12-20, paste into Chat** (`bd0be60`): Ctrl+V attaches screenshots, copied pictures and copied files (see "Paste
  (Chat)"); `store::image_attachment` puts transparent images on white (they often came out black). Tried on a private
  GNOME display as a Wayland and an X11 window, with a stand-in model server, and the Windows build under Wine on that
  display; not yet with the real model.
- **2026-12-20, artifacts in Chat** (`6a85599`): the `<artifact>` block, cards, versions, the
  Artifacts switch, and the `llm-panel-viewer` program with offline libraries (removed on 2026-12-21). Both bundles carry
  the viewer. Tried end to end with the real model; on Windows cross-built, and run under Wine only up to its
  "WebView2 is missing" message.
- **2026-12-20, model card** (`76471cb`): Start / Stop is a small button beside the model's name, so
  the card has no button row. Start is tinted: "▷ Start", or "Start" or "▷" when the whole name needs the room; Stop is
  a quiet square. RAM and VRAM share one row under the context menu (`mem_meters`), with totals when they fit, one per
  row at the largest text sizes. RAM comes from `platform::sys::ram_mib()` (`/proc/meminfo`, `GlobalMemoryStatusEx`)
  into `server::Info::ram`. With several profiles the name is the profile menu. A remote profile shows the meters only
  when its endpoint is on this machine (loopback, `on_this_machine`). Short of room, the status drops "Basalt" and the
  context menu shows just the size before anything is cut.
- **2026-12-20, thinking effort** (`c35558b`, `5bdd3e8`): Think is a pill with a menu in both composers, Off · Low ·
  High · Max (default High), sent as the model's own `reasoning_effort` levels; see "Thinking effort". Checked with the
  model: thinking grows with the level on both screens.
- **2026-12-20, Plan mode** (`93d1eb5`…`4dcb84b`): a fourth mode, read-only at the gate, with
  LLM Panel's own MCP server for questions and plans (`plan.rs`), the question and plan cards, Build it / Keep planning,
  Shift+Tab, and `guard/read_only.rs`. Tried on the real model: the agent asked through the card, its answer came back
  after a 37 s wait, it presented a plan, Build it switched to Turbo and it built and tested; Stop with a question open
  ended the call and the session went on.
- **2026-12-20, sidebar button** (`c6f14c7`): the button that hides the sidebar is at the top left of the sidebar's
  header (`icon::SIDEBAR`, Phosphor sidebar-simple); with the sidebar hidden, the Chat, Code and Compare top bars show it
  in the same spot. The header row is 44px, level with the top bar. It's no longer in the Chat "…" menu; Ctrl+B stays.
- **2026-12-20, Windows port** (merged in `1cf65a2`): the platform layer (`73077f7`), its Windows
  body (`f7cd371`), LLM Panel's jcode for Windows (`b9c8fc2`), Windows-ready product code (`9c6fc4a`), the Windows
  bundle (`a6f668e`), the tests under Wine (`b723423`). Linux behaves as before.
- **2026-12-19, Code screen terminal, MCP and memory** (`57a8017`…`b8ff0bf`; merged in `0aca22b`):
  - a terminal panel (`terminal.rs`), with the Review rule for files changed from it during a task;
  - MCP servers: the MCP page, the user's list, projects' own servers asked on first open, the gate's MCP policy;
  - the memory note in jcode's prompt;
  - LLM Panel's build of jcode (two patches), shipped in the bundle and put in place at each start.
- **2026-12-19, approval modes** (`d7502f9`, `5157123`; merged in `4997eb3`):
  - Ask, Review and Turbo, and the list of what asks in every mode;
  - jcode no longer rewrites `.git/index`;
  - a message sent while a session resumes is no longer lost;
  - no Claude Code MCP servers, and MCP tools ask in every mode (replaced by the MCP policy above);
  - the plan-update loop guard.
- **2026-12-19, Chat memory** (`2405bd6`; merged in `680ebe7`): the memory note, Remember this, the memory view, and chat
  search.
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
- Don't use `ctx.open_url`: without eframe's `links` feature it does nothing. Open a URL as `md.rs` does
  (`link_command` / `run_opener`).
- The user wants short, plain explanations with one clear recommendation.
