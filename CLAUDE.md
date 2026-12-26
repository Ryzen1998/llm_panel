# LocalLM: notes for Claude

LocalLM (called LLM Panel until 2026-12-22) is a native desktop app for a local, uncensored model on an NVIDIA RTX
50-series GPU: a Rust engine with a Qt Quick window. Linux x64 is what ships.
- **Two programs:** `locallm` (package `locallm`, `cli/`; no Qt) is the command: `tui`, `daemon`, `status`, `stop`,
  `setup`, `install-service` and the Code screen's MCP server. With no subcommand, or `--app <id>`, it runs
  `locallm-app` (package `llm-panel-qt`, `qt/`; the window) from its own folder and waits for it.
- **Both use the engine** (`llm_panel_engine`, package `engine/`, sources in `src/`), which never draws.
- **The older app is gone** (2026-12-23): LLM Panel, drawn with egui, its coding agent jcode and its Windows zip. The
  tag `last-with-llm-panel` has them. What the user's computer may still have from it (`~/local-llm/bin/llm-panel`,
  `~/local-llm/jcode/`) is theirs.
- **Names:** people and the model read "LocalLM". Kept as they were: the data folder and its files, the lock
  (`llm-panel.lock`), the socket, `LLM_PANEL_*` variables, crate and module names, installed artifacts' ids
  (`llm-panel-app-<id>`), the MCP server's name `llm_panel`, the GitHub repo. Below, "the panel" means the app.

It has:
- chat;
- model-server control;
- a Code screen, where a coding agent (DeepSeek Harness, "dsh") works in a project folder, with a terminal and MCP servers;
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
  - `mcp.json`: the user's MCP servers; `mcp-projects.json`: the answers about projects' own servers;
  - `basalt/`, `models/`: the engine and model;
  - `dsh/`: the coding agent, DeepSeek Harness; `dsh-code/`: its settings and sessions for the Code screen, and the Always-allow rules;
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
| `engine.rs` | The engine, `llm_panel_engine` (package `engine/`, sources here): the modules that don't draw, used by the window (`qt/`) and the command (`cli/`). |
| `repaint.rs` | `Repaint`: how the engine says something changed (the window queues a call on its UI thread, the daemon and tests pass a no-op). |
| `programs.rs` | LocalLM's two programs: their names, where they are (`beside_me`, `installed`), and what to say when a Qt library is missing (which packages). |
| `../cli/src/main.rs` | `locallm`: the subcommands, the hidden `code-mcp`, and running the window. It starts `locallm-app` as a child (which ends with it) and doesn't exec it, so when a Qt library is missing (exit 127) it can name it in the terminal and on the desktop. It compiles `tui.rs` by path. |
| `md_parse.rs` | The Markdown parser (no drawing), for the TUI. |
| `api.rs` | OpenAI-compatible streaming (SSE), compaction summaries, titles. A reply cut off mid-stream is reported as an error. |
| `effort.rs` | Thinking effort: the levels and what a request sends for each. |
| `links.rs` | Links from replies (and the Qt app's artifacts) open with the system's default program: http, https and mailto only (`openable`, `link_command` / `run_opener`). |
| `apps.rs` | The other programs LocalLM launches and watches (OpenCode, Aider, DeepSeek Harness, Hermes), found by what they run. |
| `artifact_apps.rs` | Artifacts installed as apps: the app's folder (copy, icon, saved data, lock, the Internet switch), launchers (Linux `.desktop` + hicolor icons; Windows Start menu/desktop shortcuts with an `.ico` and AppUserModelID), update/undo, remove, sweep, repair. |
| `app_net.rs` | An installed app's internet: the proxy that opens https and wss tunnels to public addresses only (names looked up once and checked, rebinding refused), the address rules, the app page's rules with the internet on. `platform::net`: this computer's addresses and networks. |
| `old_artifacts.rs` | Artifact blocks: the parser (also while a block streams) and `to_markdown`. The window shows the blocks as artifacts; the TUI, Copy and Export as titled code blocks. |
| `store.rs` | Settings, chats, attachments (JSON, backward compatible). |
| `server.rs` | Finds the model server through `/proc` (`-m serve.server`), starts it detached, stops it with signals, polls its state: every 1.5 s, 5 s while the window hasn't the keyboard, 10 s while it's hidden, without `nvidia-smi` then (`Seen`, `set_seen`: the Qt window only; a server that loads or stops is always watched at 1.5 s, and coming back looks at once). A profile's own server (Start's "already running", Stop's target, the status) is the one whose command line names the profile's port, `--port N` or `--port=N` (`profile_server_pid`); the whole model file name decides only for a server that names no port. `find_pid` (port or model file) is setup's "any server running". |
| `pictures.rs` | Pictures made small enough for Glimmer (see "Pictures" under "Glimmer"). |
| `glimmer.rs` | Glimmer, the second local model: its folder, presets, key, what a failed load says, who uses it (see "Glimmer"). `setup/glimmer.rs`: its setup. |
| `setup.rs`, `setup/` | Setup (see there). `all.rs`: the choice, what's missing, the run, for the window and the terminal (`all/cli.rs`); `setup.rs`: LocalLM itself, Basalt, cuBLAS, Qwen4, OpenCode; `glimmer.rs`; `agent.rs`: dsh. |
| `keys.rs` | API keys: `~/local-llm/.keys/keys.json`, apart from the settings (see "Models from companies"), and the check that no call names them. |
| `vendor.rs`, `vendor/api.rs`, `vendor/models.txt` | DeepSeek, OpenAI and Anthropic: their models' facts (one table), and Chat's requests in each one's own protocol, the list, Check, errors in plain words. |
| `share.rs`, `share/` | "Use from my other devices": the forwarder that opens the local model to the user's Tailscale network (see there). `http.rs` (reading and writing requests), `serve.rs` (one connection), `key.rs`, `tailscale.rs`. |
| `web_search.rs`, `web_search/searxng.rs` | The Code agent's web search (Qt app): Tavily, the user's own SearXNG server, DuckDuckGo (see "Web search"). |
| `code_models.rs` | The Code screen's model for Plan and for Build: the picks, what a mode needs before it can work, a plan that waits for its builder. `dsh/models.rs`: the same for dsh (routes, the provider patch, which request may go out). |
| `core.rs`, `daemon.rs`, `proto.rs` | Headless core, the daemon on a Unix socket, its line-JSON protocol. |
| `tui.rs` | Terminal client of the daemon. |
| `memory.rs` | The memory note `~/local-llm/memory.md`: read, write, add, remove, the prompt block and its budget. |
| `search.rs` | Chat search: an in-memory inverted index over saved chats (BM25, word starts), snippets with marked words. |
| `code_state.rs` | The Code screen's state, apart from the drawing: sessions, steps, cards, modes, Review, the run commands, `guess_run_command`. |
| `transcript.rs` | `Items`: the transcript's items with a revision each (`Mark`), so a view makes again only the rows that changed. |
| `term_core.rs` | The Code screen's terminal, all but the drawing: the shell on its PTY (`alacritty_terminal`), the session (project, Run command, pending input, activity, restart, clean end), the palette, key, paste, mouse and wheel bytes, Ctrl+click links, the environment the shell doesn't get. OS code in `platform::term`. |
| `mcp.rs` | MCP servers: the user's list, projects' own servers and the answers, what the agent gets, the scan of other apps, the registry. |
| `agent.rs` | Engine interface (`Backend`, `Cmd` / `Ev`, messages' pictures). |
| `guard.rs` | What still asks in Review and Turbo mode (see "Approval modes"). A safety net, not a sandbox. `guard/shell.rs`: the shell reader behind it (see "How a line is read"). `guard/read_only.rs`: the commands Plan mode lets run. |
| `plan.rs` | LocalLM's own MCP server (`locallm code-mcp`: the `screenshot` tool), and the words of a question's or plan's answer between the card and the engine. |
| `shot.rs` | The Code agent's `screenshot` tool: the delay, taking it (`platform::screen`), saving the full size and a small copy, the texts the agent gets back. |
| `review.rs` | Review mode's snapshot store: the snapshot before a task, the changed files, Accept / Reject, recovery. |
| `dsh.rs` | DeepSeek Harness as the launcher button starts it: the patch rewritten at each launch (the profile's model, then `dsh/privacy.patch.yml`) and its environment (`PRIVACY_ENV`). |
| `dsh/` | The Code screen's engine: `run.rs` (starts dsh), `code.patch.yml` (what of dsh the screen leaves out), `env.rs` (what it keeps of the environment), `rules.rs` (Always allow), `home.rs` (its settings folder: what may be there), `gate.rs` / `gate.mjs`, `policy.rs` (what a call may do), `address.rs` (whether `web_fetch`'s address is of the public internet), `page.rs` (what the agent gets of a web page), `typed.rs` (what a terminal's line holds), `backend.rs`, `watch.rs` / `procs.rs` (the Running list), `opened.rs` (apps the agent opened on the desktop), `mcp.rs`, `settings.rs`. |
| `agent_use.rs` | Whether the Code screen's agent is using the model: it isn't unloaded for idleness then. |
| `platform/` | All OS code: `mod.rs` picks `linux/*.rs` or `windows/*.rs` for each area (ipc, proc, fs, signals, user, sys, desktop, term, screen, wall). `linux/wall.rs`: the namespace that hides the API keys from dsh. `direct.rs`: this computer is never asked through a proxy. `linux/screen/`: Wayland screen copy, X11, the desktop portal and the small D-Bus client it uses. |
| `qt/` | LocalLM's window, `locallm-app` (see "Qt app"). |
| `cli/tests/plan_mcp.rs` | `locallm code-mcp` run as dsh runs it: a call reaches the panel and its answer comes back; no panel fails at once. |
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
  a moment later. So none above `Preset::picture_blocks` (blocks of 28 x 28 pixels; **the one table**, measured on the real card on 2026-12-23: Fast and Automatic 2,400, 1.9 megapixels; Low memory and Safe 4,000) reaches it.
  - By the preset picked, never by what's free: a picture must give the same bytes in every request, or the engine reads the conversation again. Automatic has Fast's.
  - Chat (`api::fit_pictures`) and the share switch (`serve::smaller`) go through `pictures::fit`: whole blocks as the engine cuts them (`muse_smart_resize`), PNG stays
    PNG and JPEG JPEG, one at a time, results kept (128 MB). One within the limit or that can't be read goes on as it came; one above 64 megapixels is refused.
    The request's text is never written anew (`pictures::exchange` changes only the addresses): the keys' order is part of the prompt. dsh does it itself (`requestImagePixelBudget`).
  - One that doesn't fit all the same (`glimmer::picture_didnt_fit` reads the log): plain words, once. Another device gets a 400, since programs try a 500 again;
    the Code screen's comes through `gate.mjs` (`failed`). Any other failure stays as it is.
  - Not covered: programs on this computer that ask port 8099 themselves (Hermes, OpenCode, Aider), and films.
  - **To measure** (11 minutes, the real card, LocalLM's model stopped): `tests/glimmer_pictures.rs`, its header has the command. It says which numbers to put into the table.
- **Setup** (`setup/glimmer.rs`; see "Setup"): the engine at a pinned commit, PyTorch for the toolkit there is (cu130 for 13, cu128 for 12.8), the build, model and
  drafter at pinned revisions with SHA-256 (`glimmer-files.txt`). `.locallm-setup.json` marks a folder setup made; any other is only looked at. Run with stand-ins only, never whole for real.
- **Tests:** `tests/glimmer.rs` (core, `tests/glimmer/stand_in.py`), `tests/glimmer_setup.rs` (`sources.py` for GitHub, the package index and Hugging Face; wants uv and Python 3.12),
  `tests/glimmer_real.rs` and `tests/glimmer_pictures.rs`' `measure` (ignored: the real engine and card, by hand). Kit: `glimmer.txt`, `glimmer-pictures.txt`, `glimmer-real.txt` (the window on one that runs; headers say how).

## Setup (Linux)
- **One run for everything** (`setup/all.rs`): `Part`s in order (LocalLM itself, Qwen4, Glimmer, the agent, OpenCode), one `Choice`, events. The window's page
  (`qt/src/setup_page.rs`, `SetupPage.qml`) and `locallm setup` (asks, or `--model qwen|glimmer|both|none`, `--no-agent`, `--opencode`, `--ctx N`, `--yes`, `--force`; `locallm setup glimmer`) both run it.
  A part that fails doesn't stop the next. Each model gets its profile the moment it's there; Qwen4 is in use if both are.
- **LocalLM itself** goes into `~/local-llm/bin`, the menu (the icon is written from the program) and `~/.local/bin` whatever is chosen, and at Skip for now.
- **Carry on:** the choice is in `~/local-llm/.setup.json` until all of it is done; a run that was cut off opens the page at the next start (`first_page`).
- **Never `sudo`:** what's missing is one command to copy (`glimmer::command`: pacman, apt, dnf, zypper; CUDA and Node.js only for Arch, else a link). The page looks again when the
  window is in front again. Beside Qwen4 the rest can still be missing: it's looked at again when its turn comes.
- **The agent** (`setup/agent.rs`): dsh `0.3.0-rc.2` by `npm ci --ignore-scripts` with our lock file (`setup/dsh/`, 665 packages on Linux x64), made in `~/local-llm/.dsh-setup`, tried with
  `--version`, then renamed to `dsh`. No install script is needed (compared with an install that ran them: the same files). A `dsh` folder that's there is never touched. A new version: both files in
  `setup/dsh/`, `agent::VERSION`, and see that it still runs without scripts. The Code screen installs it too (`AgentInstall.qml`), and says when Node.js is missing or too old (`agent::cant_run`).
- **Somebody else's folder** (`basalt`, `glimmer-exl3-cpp`, `dsh` not made by setup) is refused with a reason and left as it is.
- **Tests:** `tests/setup_all.rs` on `tests/glimmer/sources.py` (every place it fetches from, on loopback; `LLM_PANEL_SETUP_SOURCES`, refused in the account's own home), with the real curl, git, uv, npm, node.
  Kit: `side-by-side.sh setup.txt setup-more.txt setup-cards.txt` (made-up computers, `LLM_PANEL_QT_FAKE_SETUP`), `code-install.txt`, and `setup-real.py glimmer|qwen|both`: an empty home to a first chat
  with setup's own code and stand-in engines, in a network of its own (`LLM_PANEL_QT_FAKE=own`, refused anywhere else).
- **Not known without the real downloads:** a whole Basalt, cuBLAS, CUDA build or model; `npm ci` from the real registry; any distribution but Arch.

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
  thinking budget would be another thing on each screen.
- **Settings:** `thinking` + `think_effort` (Chat), `code_think` + `code_effort` (Code). Off turns the switch off and
  keeps the level for next time; files from before the levels load at High. `Effort` reads any unknown value as High.
- **Chat:** requests send `chat_template_kwargs.enable_thinking` and `reasoning_effort` (`api::thinking_fields`), only
  to the local server. The daemon and the TUI use the saved level.
- **Code:** `Cmd::SetReasoningEffort` with the same values, before the first message of a session and later only when
  the level changes. A session's level is never assumed: the first message after opening one, new or resumed, carries
  it, and the engine's reports of the level count only after that.
- `server.log` prints the same room-based "thinking budget" line for every thinking request and none for Off, so the
  level shows in `tg=`. `/v1/models` lists `supported_efforts` max, high, low and none (default high).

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
    settings held the keys) and `backup/**/panel-state.json` (an undo's copy may be the older app's own, with keys typed there).
  - An "Other" profile's key stays with its server (`keys::same_server`: scheme, host, port; the path may change): saved
    with another address, it's gone, and the editor says so and asks for it.
  - The older app drops a profile's `id`, `vendor` and `listed` when it saves. `keys::undo_copies` gives them back at the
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
  only while LocalLM (or its daemon) runs, and only for a local profile in use. On Windows it is built and tested with a stand-in only, never behind its firewall.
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
  anything put into a reply's request goes into the summary's too (`Core::reply_extra`).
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

## Artifact blocks
- A reply holds an artifact as `<artifact id="…" type="…" title="…">…</artifact>` in `Message::content`; the files and the model get it as it is. The window
  shows it in its pane (see "Qt app"). `old_artifacts::to_markdown` shows each block as a bold title (" (unfinished)" for a cut-off one) and a fenced code
  block: the TUI, Copy and Export use it. A fence around a block is dropped; a block further inside a code block (an example) stays as it is.
- What the older app's separate viewer left (`~/local-llm/bin/llm-panel-viewer`, `~/local-llm/viewer/`) can be deleted; nothing uses it.

## Paste (Chat and Code)
- Ctrl+V in either composer takes a copied picture or copied files, as a drop does; text pastes as before
  (`clipboard_image_png`, `clipboard_files` in `qt/cpp/desktop.cpp`). On the Code screen files that aren't pictures go into
  the message as their paths.
- Reading and converting run on a worker thread; `store::image_attachment` puts transparency on white (transparent pictures
  often came out black), scales to 1,280 px at most and stores a JPEG.

## Code screen
The state and its rules are the engine's (`code_state.rs`); the agent is dsh (`src/dsh/`), and the window's part is under "Qt app".
- **The engine's interface** (`agent.rs`): the screen sends `Cmd`s, a `Backend` answers with `Ev`s. `dsh/backend.rs` is the one that
  ships; tests have a recorder, and `qt/src/code_script.rs` a scripted one.
- **dsh's start** (`dsh/run.rs`): `dsh web` on 127.0.0.1 with a cleared environment. `dsh::env::KEEP_ENV` is all it keeps; that
  includes the desktop session (`DISPLAY`, `WAYLAND_DISPLAY`, `DBUS_SESSION_BUS_ADDRESS`…), so the agent's commands can reach the
  user's desktop. A test pins the list: nothing that changes which programs run comes in.
- **The gate** (`dsh/gate.mjs`, `gate.rs`, `policy.rs`): a plugin in dsh asks the panel over a socket about every tool call. It runs one only
  on an explicit yes; no panel, a closed socket or an unreadable answer is a no. Nothing uses dsh until the plugin said hello, and dsh is
  stopped when it goes or its files change (`dsh/home.rs`). Never weaken this.
- **Approval modes:** a chip next to Think picks one per project folder (`Settings::code_modes`; Ask when unset). A
  change applies from the next tool call. Read-only tools never ask, in any mode.
  - **Ask** (default): edits, commands, MCP tools, the web and unknown tools ask.
    - "Always allow" covers edits in the project, one exact command (in the project's own folder only,
      `policy::at_home`), or one MCP tool. It's kept per session (`dsh/rules.rs`, `~/local-llm/dsh-code/approvals.json`,
      which is ignored if others could write it).
    - An edit outside the project or in LocalLM's own folder asks with its reason (`guard::still_asks`) and no Always
      allow, and Always allow on another card doesn't let it, or any waiting call that asked with a reason, through.
    - The rules are listed under the shield in the top bar, each removable. They apply only in Ask. Whoever opens a session is told
      its rules after `Ev::Attached` (`tell_rules`).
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
  - **On Windows every command asks, in every mode** (`policy::COMMANDS_ASK`, 2026-12-26): the guard's reading of PowerShell
    isn't good enough yet to say which may run by themselves. A command that Review, Turbo or Plan would let run is judged as
    in Ask (`policy::commands_ask`); edits, MCP tools and the web go by the mode. The screen gets it as `commandsAsk`; tests of the
    modes against the real dsh leave it out (`Dsh::by_the_mode`). It goes once the guard is good enough.
  - **Plan:** read-only. The agent looks around, asks questions and proposes a plan; nothing changes until the user
    approves it. Shift+Tab turns it on and off (back to the mode before it), anywhere but in the terminal.
    - The gate runs what reads (`policy::FREE`), LocalLM's own tool, `web_search` and `web_fetch` (see "Web search"). `bash` runs only
      when `guard::read_only_command` passes every command in the line: a strict allowlist (`ls`,
      `cat`, `head`, `wc`, `grep`, `rg`, `find` without actions, `git status/log/diff/show/…`, `tree`, `jq`…; on Windows
      `dir`, `type`, `findstr`, `where`, read-only `git` and PowerShell `Get-ChildItem`/`Get-Content`/`Select-String`…).
      No redirection but to `/dev/null` or `NUL`, no substitution, expansion, background `&` or shadowing `.bat`, and
      no `printf` options (`printf -v` sets variables: PATH, GIT_CONFIG_*, bash's `BASH_CMDS`). On Windows also no
      `""` (git and PowerShell read it as a quote where cmd.exe saw two), no paths on other computers (`\\host\share`,
      `//host`), and a `cd` must name one folder; a `.bat` is looked for in every folder the line may run in (a `cd`
      that fails leaves cmd.exe where it was). Every other call is refused with a message saying Plan mode is
      read-only, not to retry, and to call `exit_plan_mode`. Always-allow rules don't apply; the only card Plan shows is
      `web_fetch`'s for an address of this computer or its network.
    - Limits: git trusts the settings of the project's own repository: they can name programs (`core.fsmonitor`, a textconv, diff
      or clean filter, `gpg.program`…), which `git status`, `diff`, `log` or `show` then run, in every mode. In Plan they can't write
      but can read and reach the network. A clone never brings such settings along; a copied folder can. On Windows a `.git` file can point to another
      computer. A partial clone fetches missing objects when read.
    - **A bare repository inside the project** (a clone can bring one) isn't used by any git of the agent's, in every mode: `safe.bareRepository=explicit`
      through `GIT_CONFIG_PARAMETERS` (`dsh::GIT_ENV`; dsh drops variables with KEY in the name, so not `GIT_CONFIG_COUNT`). Worktrees, submodules, bare
      remotes and `--git-dir` work; git run inside a bare repository says which setting stops it. The user's terminal hasn't the setting.
    - **Questions and plans** are dsh's own tools (`ask_user_question`, `exit_plan_mode`). A question's card has a button per option
      (keys 1–9), or an answer typed in the composer (Enter). The plan's card builds in Ask / Review / Turbo (keys 1–3; default: the
      mode before Plan, Ask after a restart): **Build it** (Y) sets the project's mode, tells the gate, then answers, so the agent
      builds in the same session (Review takes its snapshot first); **Keep planning** (N) sends back what's typed.
      `plan.rs` has the words between the card and the engine.
    - Stop, the turn's end and quitting answer an open question, so the call never hangs.
  - **Stop** (`Worker::cancel`; the loop guard's too): the gate's `stop` goes first, and only then do the open cards, questions and screenshots get their no, on the
    same socket. Keep that order: dsh aborts the turn before it answers, and `gate.mjs` then drops what waited, so the turn ends as stopped whatever it waited for. A no sent
    first is an answer: a plan's ended the turn as finished, a card's sent the model on. Until the turn has ended its new calls and questions are refused (`Sess::stopped`).
    - `stop` in `gate.mjs` does it in one go, so nothing comes in between: the turn, what the agent hadn't read, the subagents. dsh's own `session/cancel` leaves the last two;
      only the Stop of a compaction asked for by hand uses it.
    - **Unread messages:** the gate takes them out of dsh's inbox and names them, and only those go back to the composer (`Ev::Unread`, `CodeState::unread`): one read as Stop
      came is in the conversation, one sent after Stop goes to the agent. So the composer gets them when dsh answers, not at the click. Leaving a session at work gives them
      back too.
      - **Left by a quit, a crash or an older LocalLM:** `leftover` in `dsh/backend.rs` finds them as a session is opened, in dsh's inbox (the gate's `unread`) and in its log
        (`conv::lost`: what dsh had taken out of the inbox as it closed), and `Ev::Leftover` puts them before what's in the composer, with a line under the transcript. They stay the
        session's until they go another way: sent, taken out, or worked on and carried to another session; then `Cmd::DropUnread` takes them out of the inbox and notes their ids in
        `dsh-code/settled.json`. Left as they are, they leave the composer with the session. So nothing is sent unasked, and a crash in between shows them again rather than never.
        Ones the screen gave back as dsh died are only taken over (`CodeState::took_back`).
      - Once in a while the agent takes them up in the very moment dsh closes: then they're in the conversation, with no answer.
      - In memory only, so gone with a quit: a typed draft, a message that waits for its session or for Review's snapshot.
    - **Subagents:** all of the session's end, also theirs, those being made and those from before a Rewind (`drainDescendants`, dsh's way for a session that closes; it then refuses new
      ones, which `closingRoots` undoes: a private field, look at it when dsh changes). Their steps read "stopped", live and reopened (`conv::Jobs`), and the agent hears of it with the
      next message. A review waits for them (`Ev::HelpersDone`).
    - **Subagents after the turn:** the gate tells which are at work (`helpers`, from dsh's `subagent/start` and `/end`) → `Ev::Helpers`, `CodeState::helpers`. The composer says how many and
      for how long, or that one waits for the user, with Stop (Esc) beside Send. Each has a row in the Running list (`Kind::Helper`) with its own Stop (`stopSome`: that one and
      its own, and dsh tells the agent at once, in a turn; the last one at work ends as Stop ends them all, with no turn). Their cards outlive the turn (`Step::helper`). Another session
      and Rewind wait for them. The screen lets the engine go only when it's `quiet()`: none at work, and 2 s for the turn a result starts.
    - Subagents' sessions aren't listed: `list_sessions` leaves out dsh's `origin: "subagent"`, and nothing else (a fork has a parent too, but not that origin).
    - What the agent left running in the background stays. dsh tells the agent of its end in a turn by itself, Stop or not: that's how dsh is meant to work.
    - No answer within 5 s: the stop lies in the gate's socket, ahead of the no's. After 10 s more dsh is asked whether it's there, and ended if it says nothing.
    - What a stop ended reads "stopped", or "not run" if it never ran, live and reopened (`conv::ended_by_stop`).
  - **Screenshots:** LocalLM's own MCP server (`plan.rs`: `locallm code-mcp`, `llm_panel` in every session) has one tool,
    `screenshot {delay_seconds?}` (0–30; a bad value is refused before the panel hears of it). The app's process takes the whole
    screen, every monitor (`shot.rs`, `platform::screen`), and
    saves `~/local-llm/screenshots/screenshot-<date>-<time>.png` plus a `-small.png` copy, long side 1,568 px (folder
    0700, files 0600, never overwritten, the newest 20 pairs kept). The answer gives both paths; the agent sees the
    picture by calling dsh's `read_image` on the small copy.
    - A call reaches the panel only if the gate let it through (`dsh/backend.rs` matches the two). The name `llm_panel` is kept free: a
      user's or project's server of that name is renamed, and a tool name that fits two servers belongs to the longer name.
    - Ask mode asks first: "Allow a screenshot of your screen?" with no JSON, and Always allow covers the session.
      Review, Turbo and Plan take it without asking. The row has a camera, then "your desktop may ask you to allow
      it" while it may (`shot::phase`), "in N s" counting down the delay, and the small copy as a thumbnail. Stop, the turn's end and quitting answer the call at once.
    - How, by session (`screen::methods`, from `XDG_SESSION_TYPE`, `WAYLAND_DISPLAY`, `DISPLAY`). Wayland: the
      compositor's screen copy (`ext-image-copy-capture-v1`, else `wlr-screencopy`; Sway, Hyprland, river, labwc, niri,
      COSMIC; asks nobody), then the XDG desktop portal (GNOME, KDE); never X11 there. X11: the root window (x11rb,
      `GetImage` in strips), then the portal. Windows: GDI `BitBlt` of the virtual screen, per-monitor DPI aware.
      The portal is reached with our own small D-Bus client (`screen/dbus.rs`), no D-Bus crate.
    - The portal asks once and keeps the answer (permission store, table `screenshot`) under the app id it gives
      LocalLM: `locallm` when started from the launcher (systemd scope `app-gnome-locallm-….scope` and
      `locallm.desktop`; `portal::own_app_id` works it out the same way), else the empty id every unnamed app
      shares. GNOME 51 asks "Allow LocalLM to Take Screenshots?" (Deny has the focus) **only while LocalLM's
      window is in front**; from behind another window it says no without asking or keeping anything, and the agent
      is told to have the user click LocalLM and call again. So a screenshot with a delay asks first, at once,
      while the user is still in LocalLM (`screen::would_ask`), then waits and takes the picture. A kept "Deny" gets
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
    - any command or edit that names a path in LocalLM's own folder `~/local-llm` (the gate, dsh's settings,
      `mcp.json`, `approvals.json`, Review's copies, the scripts and programs the panel runs), or runs there; a
      redirection's file and the part after a word's `=` count (`guard::panel_risk`). A project kept in that folder
      (`~/local-llm/panel-rs`) is the user's, but not one under `~/local-llm/jcode`. Words only: code inside
      `python -c`, `node -e` or a script the agent wrote isn't read (`dsh/home.rs` watches dsh's own files);
    - what runs a command outside the agent (`systemd-run`, `flatpak-spawn`);
    - a command the guard can't read (a program or script only the shell will know);
    - any tool that isn't the agent's own file or command tool and isn't an MCP tool (MCP has its own policy, below).
  - **How a line is read** (`guard/shell.rs`, not cmd.exe's): keywords, blocks, functions, `case`, `$( )`, here-documents
    fed to a shell, `sh -c`, `eval`, `find -exec`, `xargs` and the like, down to each program. It keeps every folder the
    line may be in (a `cd` may fail) and every value a variable may have. `See` is what looks at the programs: `Risk`
    (what asks) and `Reach` (the keys). A new shape goes into `no_shape_of_a_line_hides_what_asks`; an everyday line
    that asked wrongly into `everyday_lines_dont_ask`.
  - Not on the list: `git clean` and `rsync --delete` outside the project, script files, other languages' code.
  - **On Windows** (`guard/win.rs`, `WinRisk` and `WinReach` in `guard.rs`): PowerShell, cmd.exe inside it, and Git Bash and WSL through the reader above. What isn't
    read asks. It follows what a listing gives (`gci X | % { ri $_ }`): `listed` is a value that stands for one of the things there, `one_of_many` for one that only the shell will know.
    One named file outside the project runs, as on Linux; many ask (a pattern, a listing, a loop, names read from a file, `git clean` elsewhere).
    The lines and their answers are in `tests/guard/*.tsv`: add every new one there. `powershells_own_parser…` and `windows_does_what_the_lists_say` hold it to the real thing (runner only).
- **Clean-up:** dsh and what it started end with the app (`dsh/run.rs`, `watch.rs`, `procs.rs`; "Running" under "Qt app"). Apps the
  desktop's launcher started for the agent (GLib's, behind `xdg-open` and `gio open`; it sets `GIO_LAUNCHED_DESKTOP_FILE`) are the
  user's and stay. Tests whose processes stand in for the agent's clear that variable (a test run from a desktop-launched app inherits it).
- **MCP** (`mcp.rs`, `dsh/mcp.rs`; the page: `qt/src/mcp_page.rs`; Code screen only):
  - Only servers set up in LocalLM reach the agent: the user's list `~/local-llm/mcp.json` (Claude's `mcpServers` format;
    `"disabled": true` turns one off), plus a project's own servers the user allowed. Claude Code's servers come in only if the
    user adds them on the MCP page (they belong to other apps and can include paid services). dsh reads no such files itself.
  - `mcp::for_session` gives each a short name that maps back to its origin; `dsh/mcp.rs` writes them into dsh's patch.
  - **A project's own servers** (`.mcp.json`, `.jcode/mcp.json`, `.claude/mcp.json`): a card asks the first time the
    project is opened ("Allow it" / "Don't allow"); nothing starts before the answer. Answers live in
    `~/local-llm/mcp-projects.json` (mode 600) with a fingerprint of what each server runs, so a change asks again.
    A server not allowed is listed on the MCP page with its switch off, and can be turned on there. The project's files
    are never edited; files that can't be read or parsed start nothing.
  - **Gate policy** (`dsh/policy.rs`, decided before the modes' list): a tool of a server given to dsh and on follows the mode
    (Ask: a card with Always allow per tool; Review and Turbo: runs; Plan: refused). Tools of any other server, or of one turned
    off, are refused.
- **Terminal** (`term_core.rs`; the window's part under "Qt app"): the user's shell (`$SHELL`, else passwd, else `/bin/sh`) in the project
  folder on its own PTY, with 5,000 lines of scrollback.
  - Run: a per-project command (`Settings::code_run`), asked the first time with a guess from the project's files.
  - No approvals: it's the user's terminal.
  - It ends when the project changes or the app quits: a hang-up, then SIGKILL after 2 s; if the
    app dies, a small `sh` script (`platform::term::Watch`, waiting on a pipe from the app) does the same, since
    the kernel's hang-up alone leaves a program that handles SIGHUP running (on Windows: a job object). What was
    detached on purpose (`nohup`, `setsid`) stays. The PTY, spawning and kill code is in `platform::term`.
  - The shell doesn't get LocalLM's own variables (`LLM_PANEL_…`, among them dsh's marks, and
    `QTWEBENGINE_CHROMIUM_FLAGS`): on Linux it starts through `env -u`. A program can't read the clipboard (OSC 52 `?`
    gets no answer); it can still set it.
- **Pictures:** the composer takes them by Ctrl+V, the paperclip or a drop, and they go with the message, or with a steer
  (`agent::Image`: MIME type and base64). A message of pictures alone goes with the text "See the attached picture."
  ("…pictures."), which the transcript hides. Rewind puts the message's words and pictures back in the composer. An answer to the
  agent's question or plan is text: pictures stay in the composer for the next message.
- **Rewind:** a session's first message can't be taken back, so "Rewind last turn" on a first turn starts a new session with its
  words and pictures in the composer; the old one stays as it was, and Undo rewind resumes it. A refused rewind reaches the screen as
  `agent::REWIND_REFUSED`: the words leave the composer again and a line says why.
- **The loop guard** (`STUCK_AFTER`): the same call failing the same way 3 times in a row stops the turn (for a command, the command must
  match too). It leaves one row and one amber line.
- **Known limits:** what still runs after the app was killed is listed at the next start, with its own Stop. In Ask, an exact Always-allow command
  rule still applies to a command that names `~/local-llm` (the user chose that command). The guard still protects `~/local-llm/jcode`, the
  older agent's folder, as the rest of `~/local-llm`.

## Build, test, install
- Build: `cargo build --release -p locallm -p llm-panel-qt`. Expect 0 warnings. The repo's root is a workspace without a program of its own:
  `engine/`, `cli/`, `qt/`; the engine's sources stay in `src/`, the test files in `tests/` (named in `engine/Cargo.toml` and `cli/Cargo.toml`).
- Test **only under a fake HOME**:
  `env HOME=$TMP CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup XDG_RUNTIME_DIR=$TMP cargo test --release --workspace`
  (912 passed, 17 ignored, as of 2026-12-26: the engine's own, among the ignored `dsh::tests::write_a_launch`, under Platform, and
  `a_disk_that_fills_up_during_a_reject`, which wants two small
  disks: `LLM_PANEL_SMALL_DISKS=<store>:<project>` on bwrap's `--size N --tmpfs`; the window's, three ignored (`standalone.rs` writes the canary page;
  `time_a_streamed_word` and `what_streaming_code_costs`, by hand), its chat backend's (`qt/src/session.rs`) each in a
  child process; the command's (`cli/tests/`: `command.rs`, `install.rs`, `plan_mcp.rs`); `tests/platform.rs` (one ignored: a real screenshot, below),
  `tests/platform_boundary.rs`, `tests/vendors.rs` (Chat's requests against `tests/dsh/fake_vendors.py`), `tests/glimmer*.rs`, `tests/setup_all.rs` and 112 in
  `tests/dsh_engine.rs` (three ignored; the real dsh, run in the jail by `tests/dsh/run-engine-tests.sh`; without the jail
  they pass without doing anything). `LLM_PANEL_DSH_TEST_OUT=<repo>/target/dsh-engine-test-<n>` gives a part of the jail
  suite a folder of its own, so parts run side by side (keep that name: some tests check it); run
  `leaving_with_nothing_running…` alone. `LLM_PANEL_DSH_TEST_KEY=1` runs them with a key saved, so behind the wall:
  run both ways after a change to how dsh starts. `run-engine-tests.sh --scopes` runs them against the user's systemd,
  outside the jail (one at a time, about 5 min).
  Keep `XDG_RUNTIME_DIR` short (the window's session tests put sockets under it, and a socket's path is limited to
  about 100 bytes: under a worktree's `target/` the window test fails with "the first window opens"). The window needs Qt 6's development files
  (qt6-base, qt6-declarative, and for its default build qt6-webengine with qt6-webchannel and qt6-positioning).
  - A flock outlives its close while another test's child process holds it between fork and exec: `a_lock_keeps_its_file_readable` waits up
    to 2 s for that.
- A real screenshot, by hand, of a private display only (never the user's screen):
  `env -i HOME=… XDG_RUNTIME_DIR=… WAYLAND_DISPLAY=… DBUS_SESSION_BUS_ADDRESS=… LLM_PANEL_SHOT_TEST_OUT=/x/shot.png
  <tests/platform's program> --ignored --exact screenshot_of_the_display_the_environment_names --nocapture`
  (`LLM_PANEL_SHOT_TEST_STOP_AFTER` / `_LINGER`: Stop after n s, keep running n s). For GNOME's portal, run it in a
  scope named like the launcher's (`systemd-run --user --scope --unit='app-gnome-locallm-<n>'`) with a window
  whose app id is `locallm` in front; a private session's store is read and reset with
  `busctl --address=<its bus> call org.freedesktop.impl.portal.PermissionStore …`.
- Windows check from Linux (cargo-xwin, MSVC; Microsoft's CRT and SDK are cached in `~/.cache/cargo-xwin`), for the engine and the command
  (the window needs Qt for MSVC, see "Qt app"):
  `XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64 CARGO_BUILD_RUSTC_WRAPPER= CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static -C link-arg=/ignore:4099" cargo xwin check --target x86_64-pc-windows-msvc -p llm-panel-engine -p locallm`.
  `--all-targets` compiles the tests too.
- Windows tests under Wine: `cargo xwin test --no-run …`, then each test program in a Wine prefix of its own (never
  `~/.wine`) as `wine cmd /c "set HOME=<scratch folder>&& <program>.exe"`: Wine doesn't pass the Unix `HOME` on, and
  without it the tests use `\tmp\local-llm`. Last run 2026-12-20, so not on anything since.
  `platform::sys::under_wine()` leaves out what Wine does differently (paths keep the case they were typed in; ACLs a
  Unix mode can't hold). Shutting a socket down from another thread doesn't wake a read blocked on it on Windows or
  under Wine, so nothing may count on that: `api.rs`'s requests run under `unless_cancelled`, which returns on Stop
  without waiting for the read.
- Never write the real `~/local-llm/panel-state.json`, `chats/`, `memory.md`, `mcp.json`, `mcp-projects.json` or
  `dsh-code/` from tests. Run test instances beside the user's with `LLM_PANEL_SOCK` / `LLM_PANEL_DAEMON_SOCK`.
- Test hooks: the window's are under "Tests and test windows" in "Qt app". `LLM_PANEL_MCP_CATALOG`: the Catalog tab reads the registry's
  answer from this file instead of the network. `LLM_PANEL_DSH_LOG=1`: what the panel and dsh say to each other.
- Windows for screenshots only on a private headless GNOME compositor, software-rendered, so it takes no GPU memory (`qt/kit/up.sh`; a hidden
  window or a monitor that's off gets no frames). Mutter's RemoteDesktop D-Bus API on that private bus gives a virtual keyboard and pointer.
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
  the system: qt6-base, qt6-declarative, qt6-webengine, qt6-webchannel, qt6-positioning). No dsh in it.
  `LOCALLM_BIN_DIR` and `LLM_PANEL_BUNDLE_OUT` pick other programs or another output: test bundles go to a scratch
  folder, never over the real one.
- `.gitattributes` keeps LF line ends in Windows checkouts (the files the window embeds are compared by their sums).

## Qt app (`qt/`)
`locallm-app` (package `llm-panel-qt`, a name its C++ includes use): LocalLM's window, and what Linux ships.
Qt 6.12 from the system, CXX-Qt 0.10 between Rust and QML, native Wayland; the engine is `llm_panel_engine`. It has its own frameless window in design B Graphite (the
restyle, `claude/qt-redesign`, merged and wired), the chat list (pinned, folders, days and times), Chat through the
engine's headless `Core` (the daemon's: send, stream with thinking, stop, retry and versions, errors, token counts and
tok/s, attachments and pasted pictures, compaction, memory, thinking effort, saving), the Chat screen's own actions (a
reply's Copy, Remember this and Try again; the chat's menu: pin, move to a folder, rename, make a title, export,
delete; Search in this chat; Ctrl+K's search and commands; a message typed during a reply goes when it ends), and
artifacts in the window through Qt WebEngine, with their versions, Settings as a page (Code agent included), the MCP page, the
setup wizard, the
model card (Start and Stop, the model and context menus, RAM and VRAM, the server log, the engine in the status bar)
and Tools (each tool in a terminal for a project; quitting asks), and the Code screen on DeepSeek Harness
(below). Compare is not built (the owner's choice). The owner decided
(2026-12-21): the Code screen is our own Graphite screen with DeepSeek Harness as its only engine, and
dsh starts only when the Code screen opens.
- The Code screen (`CodeScreen.qml`, `CodeSide`, `CodeRow`, `CodeDiff`, `CodeCard`, `CodeComposer`, `CodePane`,
  `CodeConsole`; `qt/src/code.rs`, the QML singletons `Code` and `CodeItems`): the state is the engine's
  `code_state::CodeState`, pumped by a thread of its own; dsh is the
  `Backend` (`src/dsh/`), started when the screen first opens and kept while anything runs. Every `code*.png` state:
  the project picker and recent projects ("4 sessions · 2 h ago", `CodeState::project_detail`), sessions, the transcript (steps, diffs, thinking, pictures), Ask approval
  cards with Always allow, Turbo's still-asks, Plan's question and plan cards (Build in Ask / Review / Turbo), Review's
  changed files with Accept / Reject, a project's own MCP servers asked first, compact, rewind and undo, Think and the
  modes, pictures by paste, the paperclip and a drop, the pane's Changes, Terminal (a full one, below) and
  Running tabs. A Write step's diff is from an empty file when dsh had written it already (`diff_for`).
  - **Questions and plans are dsh's own tools** (`ask_user_question`, `exit_plan_mode`; `code_state::panel_kind` knows
    them): one row each, with the answer. `code_state::questions` reads dsh's answers, live and reopened. dsh doesn't say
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
    which `RunningWatch` takes from `ProcessListModel.failed`. A subagent at work is a row too ("subagent"; "finished", "stopped" or
    "failed" after), beside the commands it runs; the quit prompt counts the two apart.
    A program that has just started has an empty environment for some milliseconds (kernel 7.4, since 2026-12-25), so nobody can say
    whose it is: `find` then has the list looked at again (`platform::proc::starting`).
  - Terminal (`cpp/terminal.{h,cpp}`: the item, `TermView`; `src/terminal.rs`: the session, the frames, the input;
    `CodeConsole.qml`: the pane's tab): the user's shell on the engine's `term_core`. One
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
    each start and every 250 ms while it runs: LocalLM's files must hold what it wrote (write them with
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
    `tools/list`, then the server's process group goes). So is a saved one for 3 s after the list changed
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
  - It follows the owner's settings: the profile they point at; a local model with `auto_start` on is
    started by a send (the owner's choice), and `idle_unload_mins` stops it. A stopped model's note says to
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
    and artifacts left out, cut at 280 characters), the field showing its first word.
    Rename happens in place (F2 or a double click, in the row or the chat's bar; Esc restores). Opening a search hit
    lands on the row with the words, lit for 2 s (`ChatView.jumpTo`: queued "stay at the end" moves check `follow`
    when they run, so they never undo a jump).
  - More of Chat:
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
  running model's profile can't change how it starts or be deleted. Kit pieces it added: `ValueSlider`,
  `NumberField`, `Dropdown`, `FormDialog`, `FormRow`.
- The MCP page (`McpPage.qml`, `McpEditor.qml`, `McpPaste.qml`, `McpInstall.qml`; `mcp_page.rs`, the QML singleton
  `Mcp`; `design/screens/mcp*.png`): Settings › MCP servers fills Settings' content (the search still finds it): the user's list `~/local-llm/mcp.json` (switch, Check, edit, remove, Add
  server, Paste JSON: one server opens in the editor, several are added at once), the Code screen's project's own
  servers (`mcp_page::project_of`) with their answers in `mcp-projects.json` (an answer now keeps its date,
  `mcp::Answer::at`, "allowed on 21 Dec"), On this machine (other apps' settings, read only, looked for on a thread each
  time the page opens; Add copies; while the user's own list is empty the Installed tab offers them too,
  `mcp_page::offer_json`), Catalog (the
  registry, only when the tab opens; Install adds the server, its runtime fetches it on the first start). Check goes
  through the Code screen's dsh when it runs, else the engine's own probe (`mcp::probe`). Under test the catalog is read from `LLM_PANEL_MCP_CATALOG` only
  (never the network) and Check probes a stand-in MCP server written into the fake home in place of every server (`test-bin/npx`: `filesystem` 14 tools, `fetch` 1,
  `sqlite` 30 s, `playwright`/`fail` don't start).
- The setup page (`SetupPage.qml`, `SetupNeeds.qml`; `setup_page.rs`, the QML singleton `Setup`): over the window below the title bar (no search there), at the
  first run (Skip for now) and from Settings › Setup wizard…, About and Settings › Model (see "Setup"). `Setup.view` is all it shows; ticks go through `Setup.choose`.
  The GPU is probed (nvidia-smi) only while it shows. A disk without the room asks first. Without a card that will do: "Use a model on another computer…".
  Under test nothing is looked at, downloaded or installed (`setup_page.rs`' head has the words for `LLM_PANEL_QT_FAKE_SETUP`), and the profile gets a test port (39117), never 8080.
- Settings and the wizard keep Tab inside (`TabFence`, their first and last child); Esc closes them wherever the keyboard
  is (`win.escaped`). Words that name Start go through `win.placed`: with the sidebar folded it's in the rail's menu.
- `win.seen` ("inUse", "shown", "hidden") is what the user sees of the window. On Wayland a minimised window is told only
  by its exposure (`Tools.exposed`), about 3 s late on mutter.
- Tools (`ToolsMenu.qml`, `tools.rs`; the design has no picture: a menu in the kit's style): Hermes TUI, and
  OpenCode, DeepSeek Harness and Aider with a page of the recent projects (`Settings.recent`,
  `Core::remember_project`) and Open folder…, each in a terminal (`platform::desktop::launch_in_terminal`) wired to
  the model in use: OpenCode's config merged, dsh with the patch that holds the model and then
  job 1's privacy layer (`dsh::launch_patch`, `launch_env`), Aider with its model metadata. `PopupMenu.openOver` keeps
  a menu over a button at the window's foot as it grows.
  - Quitting (`QuitPrompt.qml`, the window's only quit prompt, from `claude/quit-design-bc3284`; SPEC section 9 "The
    quit prompt") asks from `onClosing` when the coding agent has processes (rows from last time too) or a task, a
    reply is on its way, or something can keep running (the local model, launched tools). MCP servers alone don't
    ask. Two groups: "Stops when LocalLM quits" (the task, `Code.quitInfo()`'s processes and MCP servers, the
    reply) and "Can keep running" (`Backend.running()`'s items). Cancel (it has the keyboard), "Leave them and quit"
    (only when something can be left), "Stop them and quit" (the tools by their process groups, the coding agents and
    the Hermes dashboard by what they run, the model through `Core::shutdown(true)`). Either answer ends dsh with
    `Engine::quit(20 s)` after the window closes (`code::shutdown`), and with it everything it started, MCP servers
    included (`tests/dsh_engine.rs`' `mcp_servers_end_when_dsh_quits`). `RunningQuitPrompt` is gone.
    Under test `LLM_PANEL_QT_STANDIN_LINGER=N` (30 at most) keeps the stand-in tools and scripted model server N s
    after the app exits, so `code-quit.txt` can see "Leave" left them (drive.py's `standins` and `portcheck`).
- Single window: `daemon::start_window` and `serve_raises` take the lock
  (`~/local-llm/llm-panel.lock`) and the socket (`$XDG_RUNTIME_DIR/llm-panel.sock`, or `LLM_PANEL_SOCK`). A second
  launch asks the open window forward and exits; the socket goes when the window closes. With
  `LLM_PANEL_SOCK` (or `LLM_PANEL_SHOT`) set no lock is taken: test windows and `try.sh` point it into their own
  runtime folder, so they never reach the owner's window.
- Images: only through `image://lp/…` (`cpp/app.cpp`). A QML `Image` reading a file itself makes Qt load every image
  plugin installed (30 here, Widgets and PrintSupport with them): 12 MB and 15 ms for nothing.
- Artifacts (`webengine`): ids and versions come from the engine (`src/old_artifacts.rs`: `Kind::key`, the `id`
  attribute, `index`/`index_by`), one copy for the Qt app and its apps; a row shows "kind · v2 of 2" (an earlier
  version quieter), the pane has a version picker and says when an older one is shown. The pages are in Graphite
  (`src/pages.rs`: the window's colours, Adwaita Mono, a thin neutral scroll bar on every page; white stays behind a
  plain page, an app and a picture).
- Artifact isolation: `llmpanel://localhost/show/<hash>`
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
    undo, remove, the desktop and Internet switches, open; `sweep` and `repair` when LocalLM starts.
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
    (a failed start is in `partc-server.txt`). `tools.rs`: each tool's command, and quitting's list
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
    `code-plan.txt`, `code-stop.txt` (Stop on a plan, a question, a card and a command, then reopened), `code-stop-all.txt` (subagents and an unread message), `code-helpers.txt` (subagents after the turn), `code-unread.txt` (messages unread at a quit and a crash; both with `THEME`), `code-settings.txt`, `code-mcp.txt` (`CODE_MCP_ECHO=1`), `code-quit.txt`, `code-more.txt`,
    `code-recent.txt` (recent projects' "N sessions · when"), `code-error.txt` (drive.py's `killdsh` kills the
    test's own dsh by its pid mid-task, then Try again: the same session, ended rows, a new reply),
    `code-resume.txt` (a session from an earlier start resumed in Turbo, Plan, Review and Ask), `code-rules.txt` (its Always-allow rules listed and
    removed after a restart; fails by itself), `code-failed.txt` (the failed count),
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
    failed edit's name), `fix-focus.txt`, `fix-start.txt` and `seen.txt` (how often the card is looked at;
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
    beside other apps' servers), `code-mcp-add.txt` (servers added with a session open; its header says how) and the setup page's (see "Setup"), with
    `mcp-setup-compare.py` (sheets into `design-shots/qt-mcp-setup/compare/`); `QTKIT` in a scenario line is `qt/kit`; drive.py's `waitexit` waits for an app that quits by itself; `one-window.sh`: a second
    launch raises the first (`OTHER=` a build of LLM Panel tries it both ways round); `switch_drive.py` (`LLM_PANEL=` its program, built from the tag): the whole switch from LLM Panel in a home like the user's (install, start, raise, an app, the Code screen, the daemon, undo), in a wall with a process list and network of its own. drive.py types with `text WORDS`, right-clicks
    with `rclick`, and `key` takes any one character; the app's `rect:` step finds buttons in menus and dialogs too.
  - **README pictures** (`qt/kit/readme/`): `seed.py HOME` (invented chats, the project "shelf", a made-up card and memory), then `stage.sh chat.txt`,
    `share.txt`, `wizard.txt`, `theme.txt` (`THEME=graphite`, `chalk`) and `CODE=1 stage.sh code.txt` (its scripted model is `code_llm.py`, given to `code-run.sh` by
    `CODE_LLM`), then `finish.py SHOTS/raw assets/readme` (WebP; writes a stand-in address over the loopback one). Look at each, on white and on dark.
  - For the owner's own try on the real screen, `qt/kit/try.sh` runs the built app on a throwaway home with the demo
    chats and the scripted server (`LLM_PANEL_QT_FAKE=1`, a socket in its own runtime folder) and removes both on
    exit. Never run it in a test.
- **Quitting:** `start::at_the_end` holds what must be saved and ended (artifacts' data, dsh, the streaming reply). It runs as the event loop ends, beside the
  taking down of the window (`loop_ended`, called from `cpp/app.cpp`); 8 s after it's done (`TAKE_DOWN`) the program ends without the window, since a graphics
  driver may never come back from that (seen with Windows' software renderer). Kit: `qt/kit/win/quit-stuck.txt` (`LLM_PANEL_QT_STUCK=1`).
  The clock stops as soon as the window is gone. An artifact's last save can come while the web engine is taken down, so `main` saves once more after `finish`. On Windows the end is
  `start::end` (`TerminateProcess`): `ExitProcess` would wait for the driver. An installed app's "Restart now" and "Remove" aren't done after a stuck window.
- Windows: `.github/workflows/qt-windows.yml` (see "Platform").

## Design
LocalLM's window is Graphite, the default, or one of five other themes (Umber, Onyx; Chalk, Vellum, Fog): `design/` holds
them, `design/system/tokens.toml` Graphite's values and all sizes, `design/system/themes/*.toml` the others' colours,
`qt/qml/Theme.qml` what the window uses (see "Themes" under "Qt app"). Graphite's values stay as they are.
The user cares a lot about looks: new UI must match.

## Platform
Linux x64 is what ships; Windows (64-bit, 10 from 1809 on, 11) has a first test version (2026-12-26), run on GitHub's Windows machine only: no real model or card, no user's PC.
- **Windows' build and tests:** `.github/workflows/qt-windows.yml`, started by hand (`-f jobs="engine agent window"`; `again` with `-f package=RUN` tries a finished
  package). It builds with MSVC and Qt from Qt's own server (`packaging/windows/get-qt.ps1`), runs all tests, the real dsh (`agent-tests.ps1`), a stand-in built like Basalt
  there (`engine-test.py`), the scenarios of `qt/kit/win/` with pictures (`win_drive.py`; on Linux too, with `QT_QPA_PLATFORM=offscreen`), and installs, upgrades and removes the
  package (`package-test.ps1`). Results are the run's own files, never a release.
- **Package:** `package.ps1` makes the installer (Inno Setup, `locallm.iss`: for one user, no administrator) and a zip. Removing it leaves `local-llm`. Not signed, so SmartScreen warns.
- **A model server there** is two processes: `basalt.exe`, which LocalLM starts, and `python -m serve.server` under it, which Stop looks for. Ctrl+C is sent by a helper: our own
  program with `__llm-panel-ctrl-c` (`platform::run_helper_if_asked`, at the start of both `main`s). A test program isn't one, so there the forced end after 10 s does it.
- **No wall for the keys** there: only the words (`keys::named_by`). dsh runs its commands in PowerShell (`pwsh`).
- All OS code is in `src/platform/`. Linux: Unix sockets, signals, process groups, `PR_SET_PDEATHSIG`, `/proc`. Windows:
  named pipes with a user-only DACL (named from the path, `platform::pipe_name`), "kill on close" job objects, Toolhelp
  snapshots, ACLs, `LockFileEx`, ConPTY through alacritty. Product code decides with `platform::WINDOWS`;
  `tests/platform_boundary.rs` fails on `libc::`, `windows_sys`, `cfg(unix)`, `Command::new(` and the like outside it.
- On Windows: data in `%USERPROFILE%\local-llm` (`HOME` is set from the profile when missing); subcommands print to the console
  they were started from.
- `guard/win.rs` reads a line as PowerShell and cmd.exe do there (see "How a line is read").
- Windows has no process groups. `proc::signal_group(pid)` ends the jobs made for `pid`, and reaches the process and its
  tree only while `pid` is a process started from LocalLM (running, or ended but still open), checked by its recorded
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
- Hermes is hidden on Windows; OpenCode is found, not installed; `install-service` is an HKCU Run
  entry; Basalt starts as `basalt.exe serve` (`start-server.cmd`).

## Recent changes
Installed on the user's PC: the code of `5297551` (2026-12-26, 14:32). `main` has everything below, but for branches said to be not merged. Git has the
whole story; here is what is still worth knowing.
- **2026-12-26, Windows** (branch `claude/windows`; not merged): the window, the engine and the agent built and tested there, an installer, setup's Windows way, and a guard that
  reads PowerShell (see "Platform", "On Windows"). Every command still asks there. For Linux too: quitting always ends (see "Quitting"), and `..` after a wildcard asks in the guard.
  Seen on GitHub's machine and under Wine only. Not tried: a real Basalt, Glimmer or card there, the Tailscale switch behind Windows' firewall.
- **2026-12-26, subagents seen, and nothing unread is lost** (branch `claude/helpers-seen`): subagents that worked on after the turn showed nowhere and couldn't be
  stopped, and leaving the Code screen lost their work; their sessions were listed as "New session"; a message unread at a quit was gone, or went along with the next one. See
  "Unread messages" and "Subagents after the turn" under "Stop".
  - Jail tests: `tests/dsh/helpers_tests.rs` (each kind 20 of 20, idle and with two threads 90 % busy). Kit: `code-helpers.txt`, `code-unread.txt`.
  - Seen and left: a command that ends because LocalLM quits reads "exit 0" when its session is opened again (dsh stores "killed by signal: SIGTERM" as an ordinary result).
    Not tried: a real model, the real screen, Windows (it compiles).
- **2026-12-23, Stop stops all of it**: a message the agent hadn't read at Stop was in the composer and in dsh's inbox, so the model got it
  twice, or once unasked; subagents went on after Stop, wrote files, and their result started a new turn. See "Stop" under "Approval modes".
  - Jail tests: `tests/dsh/stop_all_tests.rs` (each kind 20 of 20, idle and with two threads 90 % busy on two processors: `LLM_PANEL_STOP_BUSY`, passed into the jail; at 100 % dsh often doesn't start in time). Kit: `code-stop-all.txt`.
  - Seen and left: Try again
    in the same moment as dsh was ended for not answering can fail once. A subagent's own background server ends when the subagent does (dsh). A session left at work and opened
    again: a message sent in the first moment, before the old turn's end has come, reads as ended while it runs (no Stop); it isn't lost.
- **2026-12-23, dsh's own git is off, and Stop always reads as stopped**:
  - dsh's list of changed files (`workspace-changes`) ran `git add --all` and `git write-tree` in the project at every turn, Plan's too, without a call the gate sees,
    and with them any program the project's git settings name. `src/dsh/code.patch.yml` turns it off, with the card in dsh's own window that shows it. Review, Rewind and
    Compact never used it. A dsh without these rows only warns. The button's dsh keeps both.
  - Stop with a plan open read as a normal end once that git no longer held the turn up (0 of 20 read as stopped). See "Stop" under "Approval modes".
  - Jail tests: `tests/dsh/stop_tests.rs` (14 kinds of wait, each 20 of 20, and again with two busy threads on two processors; `LLM_PANEL_STOP_ROUNDS`, `LLM_PANEL_STOP_LOAD`) and
    `own_programs_tests.rs` (a marker in the git settings; every program dsh starts by itself: only LocalLM's MCP server, and `systemd-run` once, before the agent's first command). Kit: `code-stop.txt`.
- **2026-12-23, two small Code faults**:
  - A session opened again listed no Always-allow rules, though they held, so they couldn't be removed. It lists them now.
  - The agent's `git status` in a bare repository inside the project ran the program its settings name, in Plan mode too (see "A bare repository inside the project").
- **2026-12-23, pictures fit Glimmer** (`claude/glimmer-pictures`): a 3.2 megapixel picture from another device ran out of the card's memory, and its
  program tried it again for ever. Pictures are made smaller before Glimmer gets them, on all three ways in, and one that doesn't fit is told once, in words (see "Pictures"
  under "Glimmer"). The limits were measured on the real Glimmer in its three presets (`tests/glimmer_pictures.rs`, 11 minutes): text of 13 px in a 2560 x 1440 picture is still read at 1,800 blocks, partly at 1,200. The rest ran on stand-in engines and the real dsh in the jail. Seen and left: Chat's
  attaching ignores a photo's EXIF turn, for every model.
- **2026-12-23, one app** (`claude/one-app`): LLM Panel (egui), its agent jcode and its Windows zip are out of the repo. What
  LocalLM does is unchanged.
- **2026-12-23, setup as one** (`claude/setup-all`): Qwen4, Glimmer or both, the coding agent and OpenCode (no longer ticked) on one page and in one run, also in the
  terminal; LocalLM is in the menu with its icon whatever is chosen; the Code screen installs its agent (see "Setup"). Before, Glimmer alone left LocalLM out of the menu, and a card Basalt
  can't use had no way on. Tried with stand-ins only, on this computer (Arch); the real dsh, from its real packages on loopback, took a message on Glimmer's stand-in.
- **2026-12-23, README and licence** (branch `claude/readme`): the README is written anew for LocalLM, with new pictures (see "README pictures"); the old
  one's speeds and benchmarks had no source and are gone. LocalLM's own code is under MIT (the user's decision). The GitHub releases hold no files now, so
  Linux is built from source: a new computer runs `target/release/locallm`, whose wizard installs it (`install-local.sh` wants `~/local-llm` to be there).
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
- **Before 2026-12-22:** the Qt window (2026-12-21) with Chat, Settings, the MCP page, the setup wizard and artifact apps; artifacts taken out of
  the older app and kept in this one; dsh's privacy layer (stock dsh uploaded the conversation to `dsh-otel-collector.deepseeksvc.com` after a
  thumbs up or down, seen in a network jail). 2026-12-20: Windows' platform layer, Plan mode, screenshots, thinking levels. 2026-12-19: the Code screen, the approval
  modes, memory and search. 2026-12-18: the RAM fix (`--ple-io direct`, an 8 GiB resident cap, a 10 GiB RAM reserve), the daemon and the TUI.

## Working rules
- Don't merge into `main`, install into `~/local-llm/bin` or push unless the user asks.
- Ask before downloading anything new.
- Never read, fetch or copy `pi_agent_rust`: its licence bars Anthropic.
- The user wants short, plain explanations with one clear recommendation.
