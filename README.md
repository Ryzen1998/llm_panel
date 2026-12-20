<div align="center">

# LLM Panel

**A native, blazing-fast local AI desktop studio for NVIDIA RTX 50-Series (Blackwell) GPUs.**  
Powered by **[Basalt](https://github.com/jesdga95/basalt)** and **[Qwen4-35B-A3B Unbound](https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt)**, with a built-in coding agent (**[jcode](https://github.com/1jehuang/jcode)**) and **[OpenCode v2](https://opencode.ai)** — installed in one click with zero terminal commands.

![RTX 50-Series](https://img.shields.io/badge/GPU-NVIDIA%20RTX%2050--Series%20(Blackwell)-76b900?style=flat-square)
![Engine](https://img.shields.io/badge/Engine-Basalt%20NVFP4-b4a1db?style=flat-square)
![Model](https://img.shields.io/badge/Model-Qwen4--35B--A3B%20Unbound-e58fbd?style=flat-square)
![Linux](https://img.shields.io/badge/OS-CachyOS%20%2F%20Arch%20%2F%20Linux%20x64-63c895?style=flat-square)
![Windows](https://img.shields.io/badge/Windows%2010%2F11-preview-9aa0a6?style=flat-square)

<br/>

<img src="assets/screenshot.png" alt="LLM Panel — Native Desktop UI" width="900"/>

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

## One-Click Install (No Terminal or `sudo` Required)

1. Download **`llm-panel-cachyos.tar.gz`** from the **[Latest Release](https://github.com/Ryzen1998/llm_panel/releases/latest)** page.
2. Extract it and double-click **`llm-panel`**.
3. Click **Install & Set Up** in the GUI wizard.

The built-in installer handles everything automatically with live progress bars and logs:
- **Self-installs** `llm-panel` into `~/local-llm/bin/` and adds it to your desktop app menu.
- **Installs `uv` + latest Basalt** (Linux x64 Blackwell build) and syncs its Python environment.
- **Fetches CUDA 13 cuBLAS** (`libcublas.so.13` / `libcublasLt.so.13`) directly from PyPI into `~/local-llm/basalt/lib/` — **no `sudo` and no 4 GB CUDA toolkit install needed**.
- **Downloads `Qwen4-35B-A3B-Unbound-NVFP4.basalt`** (~32.0 GiB, resumable if interrupted).
- **Installs OpenCode v2** and safely merges `basalt/qwen4-unbound` into `~/.config/opencode/opencode.json` (**preserving all your existing providers, MCP servers, and settings** — switch anytime with `/models`).
- **Auto-tunes** context (`64K` on 12 GB RTX 5070, `128K` on 16 GB+ RTX 5070 Ti) and RAM n-gram table caching (`--ple-io direct` on 16–32 GB RAM to prevent OOM during heavy coding, `--ple-io ram` on 64 GB+ RAM).

---

## Features Built Into LLM Panel

- **Native Rust + egui Desktop App** — instant startup, low RAM overhead, Archcraft "Lilac & Rose" dark theme.
- **One-Click Server Control** — Start, Stop, live RAM and VRAM meters, context switcher (`128K / 192K / 256K`), auto-start on first message, and smart idle auto-unload (automatically pauses while OpenCode is running).
- **Built-in Coding Agent Launcher** — Open **OpenCode v2** directly in any project folder from **Tools → OpenCode** (with recent folders history). On Linux, **Tools** also installs and runs **Hermes Agent** and **DeepSeek Harness**.
- **Rich Chat Workspace** — Markdown & syntax-highlighted code blocks, collapsible Thinking traces, a **Think** level picker for how hard the model thinks (Off · Low · High · Max, also on the Code screen), file/PDF/image attachments (`@` file picker, Ctrl+V for screenshots, copied images and copied files, or drag-and-drop), chat folders, pinning, search (`Ctrl+K`), auto-compaction, and side-by-side comparison.
- **Code Screen (`Ctrl+2`)** — a coding agent ([jcode](https://github.com/1jehuang/jcode)) running on your local model in any project folder: sessions, diffs, a live plan checklist, steering mid-task, pictures in your messages (Ctrl+V a screenshot or copied picture, the paperclip, or drag-and-drop), a built-in terminal panel for running your project, and a screenshot tool so the agent can look at your screen (Ask mode asks first). Four modes:
  - **Ask** — approve each edit and command before it runs.
  - **Review** — the agent works freely; afterwards you see each changed file as a diff and accept or reject it.
  - **Turbo** — no prompts, except for the few risky commands (such as deleting outside the project) that always ask.
  - **Plan** (`Shift+Tab`) — read-only: the agent looks around, asks you questions with one-click answers, and proposes a plan. **Build it** switches to Ask, Review or Turbo and the agent builds it; **Keep planning** sends your changes back.
- **MCP Servers** — add, check and switch MCP servers for the coding agent on the MCP page. A project's own `.mcp.json` servers are asked about the first time you open it and stay off until you allow them.
- **Memory** — a memory note the model reads in Chat and in the Code screen; save any message with **Remember this**, and edit the note anytime.
- **Artifacts** — in Chat, the model can make pages, small apps and games, charts, diagrams and documents. Each shows as a card in the reply and opens in LLM Panel's own viewer window, never a browser; ask for a change and the new version replaces it in place, with earlier versions kept. Everything runs offline: React, Chart.js, D3, Three.js, Mermaid and Tailwind come built in, and an artifact can't reach the network or your files. Turn it off with the **Artifacts** switch under the message box.

---

## Requirements

| Component | Requirement |
| :--- | :--- |
| **GPU** | NVIDIA **RTX 50-Series (Blackwell, `sm_120+`)** — RTX 5070 / 5070 Ti / 5080 / 5090 |
| **Driver** | NVIDIA R580+ (CUDA 13+ compatible) |
| **OS** | Linux x86-64 with glibc 2.44+ for the release bundle (a current CachyOS or Arch; build from source on older distros) · Windows 10 (1903+) / 11 x64 in preview |
| **RAM** | 32 GB recommended (16 GB works with automatic SSD n-gram streaming) |
| **Storage** | ~40 GB free disk space |
| **Artifacts** (optional) | WebKitGTK 4.1 on Linux (`webkit2gtk-4.1`) · the WebView2 runtime on Windows (built into Windows 10/11) |

---

## Windows (Preview)

LLM Panel also runs on **Windows 10 (1903+) and 11, x64**, with the same Chat, model server and Code screen. Hermes Agent and DeepSeek Harness stay Linux-only, and OpenCode is found rather than installed. The Windows build is new: it is cross-built from Linux and passes its tests under Wine, but it hasn't been tried on a real Windows PC yet.

1. Download **`llm-panel-windows-x64.zip`** from the **[Latest Release](https://github.com/Ryzen1998/llm_panel/releases/latest)** page.
2. Unzip it anywhere and run `llm-panel.exe`. It isn't signed, so SmartScreen warns: click **More info → Run anyway**.
3. Click **Install & Set Up**. Everything goes in `%USERPROFILE%\local-llm`; no admin rights needed.

To build the zip yourself, on Linux: `packaging/jcode/build-windows.sh`, then `XWIN_ACCEPT_LICENSE=1 packaging/windows/build-bundle.sh`. On Windows, with rustup, Git and Visual Studio Build Tools (the "Desktop development with C++" workload), in PowerShell in the repo folder: `powershell -NoProfile -ExecutionPolicy Bypass -File packaging\jcode\build-windows.ps1`, then `powershell -NoProfile -ExecutionPolicy Bypass -File packaging\windows\build-bundle.ps1` (new: these two haven't run on a Windows PC yet). Either way it writes `target/windows-bundle/llm-panel-windows-x64.zip`.

---

## Building From Source

```bash
cargo build --release --workspace
install -m 755 target/release/llm-panel target/release/llm-panel-viewer ~/local-llm/bin/
```

`--workspace` builds the artifact viewer (`llm-panel-viewer`, in `viewer/`) too, which needs WebKitGTK 4.1 (`webkit2gtk-4.1` on Arch and CachyOS, `libwebkit2gtk-4.1-dev` on Debian and Ubuntu). Without it, `cargo build --release` builds LLM Panel alone, and everything but artifacts works. The libraries the viewer carries, with their versions and licences, are listed in [`viewer/vendor/README.md`](viewer/vendor/README.md).

The Code screen uses LLM Panel's own build of jcode, with two small patches: `packaging/jcode/build.sh` builds it, and [`packaging/jcode/README.md`](packaging/jcode/README.md) explains the patches. For the Windows zip, see **Windows (Preview)** above.

---

<div align="center">
<sub>Built with Rust, egui, Basalt, jcode and OpenCode v2.</sub>
</div>
