<div align="center">

# LocalLM

**A native, blazing-fast local AI desktop studio for NVIDIA RTX 50-Series (Blackwell) GPUs.**  
Powered by **[Basalt](https://github.com/jesdga95/basalt)** and **[Qwen4-35B-A3B Unbound](https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt)**, with a built-in Code screen (running **DeepSeek Harness** on your own model) and **[OpenCode v2](https://opencode.ai)**, set up by a wizard.

LocalLM was called **LLM Panel** until December 2026. Your chats and settings stay where they are, in `~/local-llm`.

![RTX 50-Series](https://img.shields.io/badge/GPU-NVIDIA%20RTX%2050--Series%20(Blackwell)-76b900?style=flat-square)
![Engine](https://img.shields.io/badge/Engine-Basalt%20NVFP4-b4a1db?style=flat-square)
![Model](https://img.shields.io/badge/Model-Qwen4--35B--A3B%20Unbound-e58fbd?style=flat-square)
![Linux](https://img.shields.io/badge/OS-CachyOS%20%2F%20Arch%20%2F%20Linux%20x64-63c895?style=flat-square)
![Windows](https://img.shields.io/badge/Windows%2010%2F11-preview-9aa0a6?style=flat-square)

<br/>

<img src="assets/screenshot.png" alt="LocalLM: chats on the left, a conversation, the model card" width="900"/>

</div>

---

## Why Qwen4-35B-A3B Unbound + Basalt Is Ridiculously Good

Running local AI used to mean choosing between *smart* and *fast* — or crushing a model down to 3-bit GGUF and watching it crawl at 60–80 tok/s. **Basalt** on Blackwell changes the math completely:

| Metric | **Qwen4-35B-A3B Unbound on Basalt (RTX 5070 Ti)** |
| :--- | :--- |
| **Generation Speed** | **250 – 337 tokens/sec** *(with DFlash 2 speculative decoding — ~3× faster than llama.cpp)* |
| **Coding Benchmarks** | **~73–77% SWE-bench Verified** · **~67% SWE-bench Multilingual** · **~97% HumanEval** |
| **Architecture** | 35B total / **3B active MoE** in hardware-native **NVFP4** + **int8** dense layers |
| **Context Window** | **128K** default (scales up to **256K** with elastic `int8` KV cache) |
| **Multimodal** | **GPU-accelerated Vision & Video** (`vision: dynamic` — zero idle VRAM cost) |
| **Uncensored & Polished** | **Unbound fine-tune** (~0.2% refusal rate) — also patches stock Qwen4's Chinese script leaks, empty replies, and broken tool loops |
| **API Compatibility** | Speaks **both OpenAI and Anthropic APIs** natively (`http://127.0.0.1:8080/v1`) |

> **What does 300+ tok/s actually feel like?**  
> Multi-file refactors, long reasoning chains, and full code explanations appear almost instantaneously — all 100% offline, private, and free on your own GPU.

---

## Install (Linux)

LocalLM's window uses your system's **Qt 6.12 or newer**, with Qt WebEngine. On CachyOS or Arch:

```bash
sudo pacman -S --needed qt6-base qt6-declarative qt6-webengine qt6-webchannel qt6-positioning
```

If one is missing, LocalLM names it when it starts.

1. Download **`locallm-cachyos.tar.gz`** from the **[Latest Release](https://github.com/Ryzen1998/llm_panel/releases/latest)** page.
2. Extract it and double-click **`locallm`**.
3. Follow the setup wizard.

**Coming from LLM Panel?** Quit it, then run `./install.sh` from the extracted folder instead. It puts LocalLM in LLM Panel's place, leaves your chats, settings and model alone, and keeps what it replaces. `./install.sh --dry-run` shows the changes first; `./install.sh --undo` puts LLM Panel back.

The wizard shows live progress and logs, and needs no `sudo`. It:
- **Installs LocalLM** into `~/local-llm/bin/`, adds it to your app menu and puts the `locallm` command on your PATH.
- **Installs `uv` + latest Basalt** (Linux x64 Blackwell build) and syncs its Python environment.
- **Fetches CUDA 13 cuBLAS** (`libcublas.so.13` / `libcublasLt.so.13`) directly from PyPI into `~/local-llm/basalt/lib/` — **no `sudo` and no 4 GB CUDA toolkit install needed**.
- **Downloads `Qwen4-35B-A3B-Unbound-NVFP4.basalt`** (~32.0 GiB, resumable if interrupted).
- **Installs OpenCode v2** and safely merges `basalt/qwen4-unbound` into `~/.config/opencode/opencode.json` (**preserving all your existing providers, MCP servers, and settings** — switch anytime with `/models`).
- **Auto-tunes** context (`64K` on 12 GB RTX 5070, `128K` on 16 GB+ RTX 5070 Ti) and RAM n-gram table caching (`--ple-io direct` on 16–32 GB RAM to prevent OOM during heavy coding, `--ple-io ram` on 64 GB+ RAM).

---

## Features

- **Native Rust + Qt Quick app**, dense and quick like a code editor.
- **Six Themes** — Graphite, Umber and Onyx (dark), Chalk, Vellum and Fog (light), in **Settings → General** or from `Ctrl+K`. Or let LocalLM go with your desktop's light or dark setting.
- **Artifacts**: pages, small apps, diagrams and documents the model writes open beside the chat, sandboxed and with no network. Their buttons can copy text, save a file where you choose and open one you pick; a page stuck in a loop can be stopped. **Ask for a fix** puts a page's error into your message, diagrams and pictures zoom and save as PNG or SVG, a whole page in a code block opens as an artifact too, and **What changed** compares two versions. Some 60 libraries are built in, so they work offline: Three.js, React with Recharts and shadcn-style components, Phaser, p5, Plotly, Vue, Tailwind, Bootstrap, KaTeX, Markdown, Excel and PDF files, and more. What a page saves, such as a to-do list, is there the next time. Any of them can be installed as an app of its own in your app menu.
- **A terminal side**: `locallm tui`, `locallm daemon`, `locallm status` and `locallm stop` work without the window (and without Qt).
- **One-Click Server Control** — Start, Stop, live RAM and VRAM meters, context switcher (`128K / 192K / 256K`), auto-start on first message, and smart idle auto-unload (automatically pauses while OpenCode is running).
- **A Second Local Model** — **Muse Glimmer 1.5 30B Uncensored** on its own engine, with a 256K context (Linux, 16 GB card). Pick it beside Qwen in the list of models: one stops and the other starts, and LocalLM asks first if the one that runs is in use. **Settings → Setup wizard** or `locallm setup glimmer` installs it (about 23 GB; it needs NVIDIA's CUDA toolkit and a C++ compiler). The engine is AGPL software by others, and the model has its own terms: LocalLM only downloads and starts them.
- **Use From Your Other Devices** — a switch in **Settings → Model** opens the local model to your own **Tailscale** network, with a key, while LocalLM is open. Point any OpenAI- or Anthropic-style program at it. The model stays loaded while another device uses it. Off until you turn it on (Linux).
- **Built-in Coding Agent Launcher** — Open **OpenCode v2** directly in any project folder from **Tools → OpenCode** (with recent folders history). On Linux, **Tools** also installs and runs **Hermes Agent** and **DeepSeek Harness** (started so it sends nothing to DeepSeek: no telemetry, feedback uploads, DeepSeek account or DeepSeek web search).
- **Rich Chat Workspace** — Markdown & syntax-highlighted code blocks, collapsible Thinking traces, a **Think** level picker for how hard the model thinks (Off · Low · High · Max, also on the Code screen), file/PDF/image attachments (`@` file picker, Ctrl+V for screenshots, copied images and copied files, or drag-and-drop), chat folders, pinning, search (`Ctrl+K`), auto-compaction.
- **Code Screen (`Ctrl+2`)** — a coding agent (DeepSeek Harness, found in `~/local-llm/dsh`; not in the bundle) running on your local model in any project folder, with its telemetry, uploads and DeepSeek account turned off: sessions, a list of what's running, diffs, a live plan checklist, steering mid-task, pictures in your messages (Ctrl+V a screenshot or copied picture, the paperclip, or drag-and-drop), a built-in terminal panel for running your project, and a screenshot tool so the agent can look at your screen (Ask mode asks first). Four modes:
  - **Ask** — approve each edit and command before it runs.
  - **Review** — the agent works freely; afterwards you see each changed file as a diff and accept or reject it.
  - **Turbo** — no prompts, except for the few risky commands (such as deleting outside the project) that always ask.
  - **Plan** (`Shift+Tab`) — read-only: the agent looks around, searches the web, asks you questions with one-click answers, and proposes a plan. **Build it** switches to Ask, Review or Turbo and the agent builds it; **Keep planning** sends your changes back.
- **Web Search for the Agent** — in every mode, Plan too. Uses your **Tavily** key, your own **SearXNG** server, or DuckDuckGo when neither is set up (it blocks automated searches easily). Set it up in **Settings → Code agent**. In Plan mode the agent opens public pages freely, but asks before it opens an address on your computer or your local network.
- **Models from Companies** — optionally add DeepSeek, OpenAI, Anthropic or any OpenAI-style address with your own API key, and pick one model for **Plan** and another for building: a company's model can plan while your local one builds.
- **MCP Servers** — add, check and switch MCP servers for the coding agent on the MCP page. It finds the servers other apps on your computer already use, such as Claude Code's, and offers to add them. A project's own `.mcp.json` servers are asked about the first time you open it and stay off until you allow them.
- **Memory** — a memory note the model reads in Chat and in the Code screen; save any message with **Remember this**, and edit the note anytime.

---

## Requirements

| Component | Requirement |
| :--- | :--- |
| **GPU** | NVIDIA **RTX 50-Series (Blackwell, `sm_120+`)** — RTX 5070 / 5070 Ti / 5080 / 5090 |
| **Driver** | NVIDIA R580+ (CUDA 13+ compatible) |
| **OS** | Linux x86-64 with glibc 2.44+ for the release bundle (a current CachyOS or Arch; build from source on older distros) · Windows 10 (1903+) / 11 x64 in preview |
| **RAM** | 32 GB recommended (16 GB works with automatic SSD n-gram streaming) |
| **Storage** | ~40 GB free disk space |

---

## Windows (Preview)

Windows still has the older app, **LLM Panel** (egui, with [jcode](https://github.com/1jehuang/jcode) as its coding agent), until LocalLM's window is ready there. It runs on **Windows 10 (1903+) and 11, x64**, with Chat, the model server and a Code screen, but no artifacts. Hermes Agent and DeepSeek Harness stay Linux-only, and OpenCode is found rather than installed. The Windows build is new: it is cross-built from Linux and passes its tests under Wine, but it hasn't been tried on a real Windows PC yet.

1. Download **`llm-panel-windows-x64.zip`** from the **[Latest Release](https://github.com/Ryzen1998/llm_panel/releases/latest)** page.
2. Unzip it anywhere and run `llm-panel.exe`. It isn't signed, so SmartScreen warns: click **More info → Run anyway**.
3. Click **Install & Set Up**. Everything goes in `%USERPROFILE%\local-llm`; no admin rights needed.

To build the zip yourself, on Linux: `packaging/jcode/build-windows.sh`, then `XWIN_ACCEPT_LICENSE=1 packaging/windows/build-bundle.sh`. On Windows, with rustup, Git and Visual Studio Build Tools (the "Desktop development with C++" workload), in PowerShell in the repo folder: `powershell -NoProfile -ExecutionPolicy Bypass -File packaging\jcode\build-windows.ps1`, then `powershell -NoProfile -ExecutionPolicy Bypass -File packaging\windows\build-bundle.ps1` (new: these two haven't run on a Windows PC yet). Either way it writes `target/windows-bundle/llm-panel-windows-x64.zip`.

---

## Building From Source

```bash
cargo build --release -p locallm -p llm-panel-qt   # the command, and the window (needs Qt 6's development files)
packaging/linux/install-local.sh --dry-run          # what it would change; then without --dry-run
```

`packaging/linux/build-bundle.sh` packs the Linux bundle. For the Windows zip, see **Windows (Preview)** above; the Windows app uses its own build of jcode ([`packaging/jcode/README.md`](packaging/jcode/README.md)).

---

<div align="center">
<sub>Built with Rust, Qt, Basalt, DeepSeek Harness and OpenCode v2.</sub>
</div>
