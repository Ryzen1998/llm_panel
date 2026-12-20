# LLM Panel: notes for Claude

LLM Panel is a native Rust/egui desktop app (Linux x64; Windows 10/11 x64, see "Platform") for a local, uncensored model
on an NVIDIA RTX 50-series GPU.
It has:
- chat, with artifacts (pages, small apps, charts, diagrams) shown in its own viewer window;
- model-server control;
- a Code screen, where a coding agent works in a project folder, with a terminal and MCP servers;
- a headless daemon with a terminal UI;
- a first-run installer.

`README.md` is the public GitHub readme (`Ryzen1998/llm_panel`). The `AGENTS.md` in the home folder belongs to another
project; ignore it here.

## Where things live
- Repo: `~/local-llm/panel-rs`, branch `main`, version 0.2.0.
- Installed binary: `~/local-llm/bin/llm-panel`, with the artifact viewer `llm-panel-viewer` beside it.
- App data: `~/local-llm/` (`store::root()` is `$HOME/local-llm`):
  - `panel-state.json`: settings;
  - `chats/*.json`: chats;
  - `memory.md`: the memory note (see "Memory" below);
  - `mcp.json`: the MCP servers set up in LLM Panel; `mcp-projects.json`: the answers about projects' own servers;
  - `basalt/`, `models/`: the engine and model;
  - `jcode/`: the coding agent (`build/` holds LLM Panel's build of it, see "Code screen");
  - `code-review/`: Review mode's snapshots, one folder per project;
  - `viewer/`: the artifact viewer's window size (`window.json`) and WebKit's data (`web/`);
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
| `md.rs` | Markdown → egui, with code cards (HTML and SVG code blocks get an Open button). |
| `artifact.rs` | Artifacts: the `<artifact>` block parser (also while it streams), versions, Markdown for Copy and Export. |
| `artifact_ui.rs` | The artifact card in Chat, its code view, the Artifacts switch. |
| `viewer.rs` | Starts and drives the viewer program over JSON lines; turns its failures into a message. |
| `store.rs` | Settings, chats, attachments (JSON, backward compatible). |
| `server.rs` | Finds the model server through `/proc` (`-m serve.server`), starts it detached, stops it with signals, polls its state. |
| `setup.rs` | First-run installer: uv, Basalt, CUDA 13 cuBLAS, the model, OpenCode, the desktop entry. |
| `core.rs`, `daemon.rs`, `proto.rs` | Headless core, the daemon on a Unix socket, its line-JSON protocol. |
| `tui.rs` | Terminal client of the daemon. |
| `memory.rs` | The memory note `~/local-llm/memory.md`: read, write, add, remove, the prompt block and its budget. |
| `memory_ui.rs` | Chat's memory UI: the Remember this dialog, the memory view, the on/off switch, the Remembered line under a message. |
| `search.rs` | Chat search: an in-memory inverted index over saved chats (BM25, word starts), snippets with marked words. |
| `theme.rs` | Palette, type, radii, custom-painted controls. |
| `code.rs` | The Code screen: state and drawing, the review panel, the project MCP card, the loop guard. |
| `terminal.rs` | The Code screen's terminal (`alacritty_terminal`): PTY, drawing, keys; OS-specific code in `mod os`. |
| `mcp.rs` | MCP servers: the user's list, projects' own servers and the answers, what jcode gets, the scan of other apps, the registry. |
| `mcp_page.rs` | The MCP page: Installed / On this machine / Catalog, the editor, Paste JSON, Check, Install. |
| `agent.rs` | Engine interface (`Backend`, `Cmd` / `Ev`) and a scripted mock engine. |
| `jcode.rs` | jcode client: install (LLM Panel's build first), config, system prompt, memory overlay, approval gate, modes and MCP policy, reaper, Always-allow rules. |
| `guard.rs` | What still asks in Review and Turbo mode (see "Approval modes"). A safety net, not a sandbox. |
| `review.rs` | Review mode's snapshot store: the snapshot before a task, the changed files, Accept / Reject, recovery. |
| `platform/` | All OS code: `mod.rs` picks `linux/*.rs` or `windows/*.rs` for each area (ipc, proc, fs, signals, user, sys, desktop, term). |
| `viewer/` | `llm-panel-viewer`, a separate program (wry + tao): `src/main.rs` (window, serving, containment), `pages.rs` (a page per kind), `assets.rs` (the built-in libraries), `chrome.html` (the window's bar), `helper.js`, `react-boot.js`, `vendor/` (libraries, see its README). |
| `tests/jcode_gate.rs` | The gate's exit codes and the reaper, run as jcode runs them (Linux and Windows). |
| `tests/platform.rs`, `tests/platform_boundary.rs` | The platform layer on its own; no OS code outside `src/platform/`. |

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

## Artifacts (Chat)
- **The block:** the model writes `<artifact id="…" type="…" title="…">…</artifact>` on its own lines; no tool calls
  (the user's choice). Types: `html`, `react` (one component, default export), `svg`, `mermaid`, `markdown`; Claude's
  MIME types and other spellings are read too (`artifact::Kind::parse`). The block stays in `Message::content`: no new
  stored fields, old chats load as they are, Export Markdown keeps the source (as a titled code block).
- **Versions:** blocks with the same id along the chat's messages (`artifact::index`). The card says "Version n of m";
  earlier versions stay reachable (their cards, and the viewer's version menu).
- **Rule in the prompt:** `api::ARTIFACTS_PROMPT`, added to Chat's system prompt only while the switch is on (not to
  compaction). Short, with one example.
- **Switch:** `Settings::artifacts` (`"artifacts"`, default on): the Artifacts pill after Think and Memory, and in
  Settings. Off only drops the rule; cards still show for blocks already in chats.
- **Card:** replaces the block in the message as soon as its opening tag streams ("Writing · n lines"), with Code (the
  source in the chat) and Open. HTML and SVG code blocks in ordinary replies get an Open button too.
- **Viewer:** `llm-panel-viewer` (in `viewer/`), started on the first Open through `platform::proc::spawn_owned`, so it
  dies with LLM Panel. One window, reused: Open shows another artifact in it, a new version of the shown artifact
  replaces it in place (a "Writing v2…" pill meanwhile). Closing the window ends the program. JSON lines on stdin
  (`show`, `pending`, `shot`, `quit`) and stdout (`ready`, `closed`, `fatal`, `shot`). WebKitGTK 4.1 on Linux,
  WebView2 on Windows; without them LLM Panel works and Open explains what to install (`platform::desktop::
  webview_missing`).
- **Contained:** the artifact runs in a sandboxed iframe on its own origin (`lpart://`), served from memory, with a CSP
  that allows only that origin, `data:` and `blob:`; navigation elsewhere, new windows and downloads are refused; the
  web engine's proxy is a dead local port. No file access. Links open in the browser only from the viewer's own "Open
  in browser" on a user click. CDN URLs of the built-in libraries are rewritten to the local copies.
- **Built-in libraries** (offline, in the viewer binary): React 18 + ReactDOM, Babel, Chart.js, D3, Mermaid, Tailwind
  (browser build) and Three.js; versions, licences and sums in `viewer/vendor/README.md`.
- **Focus (Wayland):** Open asks for an xdg-activation token tied to the click (`platform::desktop::Activator`: its own
  seat objects and event queue on the window's Wayland connection; winit's tokens carry no serial, and GNOME then
  leaves an open viewer behind). X11 and Windows don't need it.
- **Memory:** about 390 MB PSS for a page or document, 470 MB for React, 510 MB for a Three.js scene (viewer, web and
  network processes, measured software-rendered); all of it is freed when the viewer window closes.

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
  5. start `jcode api-bridge` (own process group, cleared env, telemetry off).
  Before each session the panel writes `$JCODE_HOME/mcp.json` (see "MCP" below).
- **Approvals:** jcode's `pre_tool` hook runs `llm-panel jcode-gate`, which asks the panel over its socket.
  - jcode runs the tool on exit 0 and blocks it on exit 2. **Any other outcome counts as allow**, so the gate exits 0
    only on an explicit allow and 2 on everything else.
  - The panel refuses to start jcode if the self-test fails. Never weaken this.
- **Approval modes:** a chip next to Think picks one per project folder (`Settings::code_modes`; Ask when unset). A
  change applies from the next tool call. Read-only tools never ask, in any mode.
  - **Ask** (default): bash, edit, write, apply_patch, MCP tools and unknown tools ask.
    - "Always allow" covers all edits, one exact command, or one MCP tool. It's kept per jcode session in
      `~/local-llm/jcode/approvals.json`, which is ignored if others could write it.
    - The rules are listed under the shield in the top bar, each removable. They apply only in Ask.
  - **Review:** nothing asks; the user reviews the changes when the task ends.
    - `review.rs` snapshots the project before each task, in `~/local-llm/code-review/<name>-<hash>/`.
    - When the task ends or stops, a panel lists the changed files with diffs, changes made by commands included.
      Accept / Reject work per file or for all.
    - Reject puts the file back byte for byte, or deletes it if the agent created it. Git is never touched.
    - The next message tells the agent which files were rejected. A review left open by a crash is finished when the
      project is reopened.
    - Files over 8 MiB (`COPY_CAP`) can't be rejected. Projects with more than 50,000 files can't use Review.
    - **The terminal during a task:** if the user used the Code screen's terminal while a reviewed task ran (Enter, a
      paste or Run, or a command still running at the start or end), changed files that none of the agent's edit, write
      or apply_patch calls named are tagged "terminal": they may hold the user's own work. Reject all leaves them, and
      rejecting one asks first ("Reject anyway"). Files the agent changed through bash in such a task are tagged too
      (the safe side). Without terminal use, nothing changes.
  - **Turbo:** nothing asks.
  - **What asks in every mode:** in Review and Turbo, `guard::still_asks` still asks, with its reason on the card and no
    Always allow:
    - `sudo`, `doas`, `pkexec`, `su` and `run0`;
    - `git push`;
    - recursive deletes outside the project, of the project itself, or of an unknown target;
    - edits outside the project;
    - any tool that isn't jcode's own file or command tool and isn't an MCP tool (MCP has its own policy, below).
- **Clean-up:** `llm-panel jcode-reaper` kills the instance's processes when the panel quits or dies. jcode's daemon also
  exits ~2 s after the panel dies, because it runs in temporary-server mode with the panel as its owner.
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
    call that names the tool as `mcp__<server>__<tool>` counts as `<tool>` (`mcp::call_tool`).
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
  - It ends when the project changes or the panel quits: a hang-up, then SIGKILL after 2 s; the kernel hangs it up if the
    panel dies (on Windows: a job object). The PTY, spawning and kill code is in `platform::term`.
- **Memory:** with Chat's memory switch on, the note (`memory::for_prompt`, 2,048 tokens at most) goes into jcode's
  system prompt through `$JCODE_HOME/prompt-overlay.md`, rewritten at each start. jcode's own memory is off
  (`[features] memory = false`, `memory_sidecar_enabled = false`). The "…" menu has the switch and "Edit memory…".
- **Features:** project picker, sessions (resume, rewind, undo rewind, compact), steering (Enter), Stop (Esc), the Think
  chip, the approval modes, plan checklist, diffs with line numbers, context meter, "Not finished" calls on resume, and a
  clean stop when the model is stopped mid-task.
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
  - Run with `JCODE_DISABLE_CLAUDE_MCP=1`. It keeps out Claude Code's MCP servers, which belong to other apps and can
    include paid services. While `JCODE_HOME` is set, jcode reads Claude Code's `.claude.json` from
    `$JCODE_HOME/external/`.
  - Run with `GIT_OPTIONAL_LOCKS=0` and git's `diff.autoRefreshIndex=false` (through `GIT_CONFIG_*`). Without them,
    jcode's `git status` and `git diff` rewrite the project's `.git/index`.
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

## Build, test, install
- Build: `cargo build --release` (LLM Panel only; `-p llm-panel-viewer` or `--workspace` for the viewer, which needs
  WebKitGTK 4.1's development files). Expect 0 warnings.
- Test **only under a fake HOME**:
  `env HOME=$TMP CARGO_HOME=~/.cargo RUSTUP_HOME=~/.rustup XDG_RUNTIME_DIR=$TMP cargo test --release`
  (150 unit tests, one of them ignored (the terminal's memory use, run by hand), plus 12 in `tests/jcode_gate.rs`, 8 in
  `tests/platform.rs` and 2 in `tests/platform_boundary.rs`; the viewer's 13 with `-p llm-panel-viewer`).
- Windows cross-build (cargo-xwin, MSVC; Microsoft's CRT and SDK are cached in `~/.cache/cargo-xwin`):
  `XWIN_ACCEPT_LICENSE=1 XWIN_ARCH=x86_64 CARGO_BUILD_RUSTC_WRAPPER= CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS="-C target-feature=+crt-static -C link-arg=/ignore:4099" cargo xwin build --release --target x86_64-pc-windows-msvc`
  (and `cargo xwin check --all-targets`; add `--workspace` for the viewer). Expect 0 warnings.
- Windows tests under Wine: `cargo xwin test --no-run …`, then each test program in a Wine prefix of its own (never
  `~/.wine`) as `wine cmd /c "set HOME=<scratch folder>&& <program>.exe"`: Wine doesn't pass the Unix `HOME` on, and
  without it the tests use `\tmp\local-llm`. Under Wine: 143 unit tests, 10 gate, 11 platform, 2 boundary.
  `platform::sys::under_wine()` leaves out what Wine does differently (paths keep the case they were typed in; a
  socket's shutdown doesn't wake a blocked read; ACLs a Unix mode can't hold). The window can't open under Wine here (no
  OpenGL context).
- Never write the real `~/local-llm/panel-state.json`, `chats/`, `memory.md`, `mcp.json`, `mcp-projects.json` or
  `jcode/home` from tests. Run test instances beside the user's with `LLM_PANEL_SOCK` / `LLM_PANEL_DAEMON_SOCK`.
- Test hooks (env vars):
  - `LLM_PANEL_SHOT`: screenshot, then quit. `LLM_PANEL_DELAY` and `LLM_PANEL_OPEN` go with it.
  - `LLM_PANEL_PROMPTS`: steps joined with `|||`.
  - `LLM_PANEL_CODE_MOCK`, `LLM_PANEL_CODE_DEMO`, `LLM_PANEL_CODE_SPEED`: the scripted engine.
  - `LLM_PANEL_JCODE_LOG`: frames and gate decisions.
  - `LLM_PANEL_APPROVAL_SOCK`.
  - `LLM_PANEL_TEST_BROKEN_GATE`: the self-test must refuse to start.
  - `LLM_PANEL_MCP_CATALOG`: the Catalog tab reads the registry's answer from this file instead of the network.
- Artifact steps (`ART:`): `FAKE:<file>` (a reply streamed from a file without the model: the user's line, `---`, the
  reply), `WAIT:idle|viewer|lines:N`, `SLEEP:<s>`, `OPEN[:n]` (the n-th card from the end, 0 the last), `CODE[:n]`,
  `SNIPPET`, `SHOT:<png>`, `VSHOT:<png>` (the viewer's page), `VLOG:<file>` (the viewer's stderr), `STATE:<label>` (this
  window's focus, to stderr), `ON`, `OFF`. Viewer env vars: `LLM_PANEL_VIEWER` (another viewer program),
  `LLM_PANEL_VIEWER_DEVTOOLS` (inspector, console to stdout, `eval`), `LLM_PANEL_VIEWER_VISIBLE`,
  `LLM_PANEL_VIEWER_DATA` (another data folder).
- Windows for screenshots when the monitor is off (all DRM connectors disconnected, nothing paints): a private headless
  GNOME compositor, software-rendered, so it takes no GPU memory:
  `dbus-run-session -- sh -c 'mutter --headless --wayland --no-x11 --virtual-monitor 1440x900 --wayland-display lp-x & …'`
  with `WAYLAND_DISPLAY=lp-x GDK_BACKEND=wayland LIBGL_ALWAYS_SOFTWARE=1` for the programs. Mutter's RemoteDesktop
  D-Bus API on that private bus gives a virtual keyboard and pointer for focus tests.
- Memory and search steps: `REMEMBER:<n>` (message index, negative from the end), `FACT:<text>`, `ONELINE`,
  `SAVEFACT`, `UNDO`, `MEMORY`, `MEMTEXT:<text>` (`\n` for new lines), `MEMSAVE`, `MEMON`, `MEMOFF`, `NEW`, `CLOSE`,
  `SEARCH:<query>`, `OPENHIT` (opens the first result).
- Code screen steps:
  - `CODE`, `CODE:PROJECT:<dir>`, `CODE:NEW`, `CODE:SESSION:<n>`;
  - `CODE:SEND:<text>`, `CODE:STEER:<text>`;
  - `CODE:UNTIL:approval|idle|running|ready|installed|cmd|plan|tools=N|rules|norules|model|nomodel|review|noreview`,
    `CODE:UNTIL:mcpcard|mcp|checked|catalog|termbusy|termidle`;
  - `CODE:ALLOW|ALWAYS|DENY`, `CODE:ANSWERALL[:always]`, `CODE:RULES`, `CODE:REVOKE`;
  - `CODE:MODE:<ask|review|turbo>`, `CODE:MODEMENU`;
  - `CODE:ACCEPT:<file>`, `CODE:REJECT:<file>`, `CODE:ACCEPTALL`, `CODE:REJECTALL` (leaves "terminal" rows, like the
    button), `CODE:REJECTASK:<file>`, `CODE:REVIEWOPEN[:file]`;
  - `CODE:MCP`, `CODE:MCPCLOSE`, `CODE:MCPALLOW|MCPDENY` (the project card), `CODE:MCPTAB:<installed|machine|catalog>`,
    `CODE:MCPEDIT:<name|new>`, `CODE:MCPCHECK[:name]`, `CODE:MCPPASTE:<json>`, `CODE:MCPSEARCH:<query>`,
    `CODE:MCPINSTALL:<n>`, `CODE:MCPPROJECT:<name>:<on|off>`;
  - `CODE:MENU` (the "…" menu), `CODE:TERM`, `CODE:TERMTYPE:<text>` (`\n` is Enter), `CODE:TERMRUN`, `CODE:TERMASKRUN`;
  - `CODE:THINK[:on|off]`, `CODE:INSTALL`, `CODE:WAIT:<ms>`;
  - `CODE:COMPACT|REWIND|UNDO|STOP`, `CODE:STOPMODEL|STARTMODEL`;
  - `CODE:OPEN:…`, `CODE:SCROLL:…`.
- Look at a screenshot of every screen you change. Keep screenshots in `design-shots/`, which git ignores. The design
  notes are in `design-shots/README.md` in the main checkout.
- The model server: check what's running before starting it. Only one instance fits. Stop only what you started. For
  compaction tests, `CTX=32768 ~/local-llm/start-server.sh` gives a small context.
- Install: build, copy to `~/local-llm/bin/llm-panel.new`, then `mv` it over `llm-panel` (atomic). Keep a dated backup
  (`llm-panel.bak-YYYYMMDD-HHMM`). The same for `llm-panel-viewer` (`--workspace` builds it).
- Bundle: `packaging/linux/build-bundle.sh` packs the installed binary, the viewer beside it and LLM Panel's build of
  jcode (`jcode/`: launcher, `.bin`, `BUILD-INFO`, `LICENSE`, sums checked first) into
  `~/local-llm/llm-panel-cachyos.tar.gz` (Linux x64, glibc 2.44, ~75 MB; the viewer adds 3.4 MB). It replaces
  `~/local-llm/build-bundle.sh` (the same script without the viewer). `LLM_PANEL_BIN`, `LLM_PANEL_VIEWER_BIN` and
  `LLM_PANEL_BUNDLE_OUT` pick other binaries or output: test bundles go to a scratch folder, never over the real one.
  Setup copies the viewer from beside the launched binary into `~/local-llm/bin`.
- Windows bundle: `packaging/windows/build-bundle.sh` cross-builds `llm-panel.exe` (with the jcode sums) and
  `llm-panel-viewer.exe`, checks jcode against its `BUILD-INFO` and both exes for Visual C++ runtime imports (and the
  viewer for a `WebView2Loader.dll` one: the loader is linked in), and writes
  `target/windows-bundle/llm-panel-windows-x64.zip` (~63 MB: `llm-panel.exe`, `llm-panel-viewer.exe`, `README.txt`,
  `jcode\`). `LLM_PANEL_BUNDLE_OUT` picks another output; `LLM_PANEL_EXE` and `LLM_PANEL_VIEWER_EXE` pack exes built
  already.

## Design
A fixed Archcraft "Lilac & Rose" accent, `#e58fbd`, with Inter + JetBrains Mono, Phosphor icons and Noto Emoji (all in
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
- Hermes and DeepSeek Harness are hidden on Windows; OpenCode is found, not installed; `install-service` is an HKCU Run
  entry; Basalt starts as `basalt.exe serve` (`start-server.cmd`).

## Recent changes
- **2026-12-20, artifacts in Chat** (branch `claude/chat-artifacts`): the `<artifact>` block, cards, versions, the
  Artifacts switch, and the `llm-panel-viewer` program with offline libraries (see "Artifacts"). Both bundles carry
  the viewer. Tried end to end with the real model; on Windows cross-built, and run under Wine only up to its
  "WebView2 is missing" message.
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
- The user wants short, plain explanations with one clear recommendation.
