<div align="center">

# LLM Panel

**A native, blazing-fast local AI desktop studio for NVIDIA RTX 50-Series (Blackwell) GPUs.**  
Powered by **[Basalt](https://github.com/jesdga95/basalt)**, **[Qwen4-35B-A3B Unbound](https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt)**, and **[OpenCode v2](https://opencode.ai)** — installed in one click with zero terminal commands.

![RTX 50-Series](https://img.shields.io/badge/GPU-NVIDIA%20RTX%2050--Series%20(Blackwell)-76b900?style=flat-square)
![Engine](https://img.shields.io/badge/Engine-Basalt%20NVFP4-b4a1db?style=flat-square)
![Model](https://img.shields.io/badge/Model-Qwen4--35B--A3B%20Unbound-e58fbd?style=flat-square)
![Linux](https://img.shields.io/badge/OS-CachyOS%20%2F%20Arch%20%2F%20Linux%20x64-63c895?style=flat-square)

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

- **Native Rust + egui Desktop App** — instant startup, low RAM overhead, Archcraft Manhattan / Lilac dark theme.
- **One-Click Server Control** — Start, Stop, live VRAM meter, context switcher (`128K / 192K / 256K`), auto-start on first message, and smart idle auto-unload (automatically pauses while OpenCode is running).
- **Built-in Coding Agent Launcher** — Open **OpenCode v2** directly in any project folder from **Tools → OpenCode** (with recent folders history).
- **Rich Chat Workspace** — Markdown & syntax-highlighted code blocks, collapsible Thinking traces, file/PDF/image attachments (`@` file picker, paste, or drag-and-drop), chat folders, pinning, search (`Ctrl+K`), auto-compaction, and side-by-side comparison.

---

## Requirements

| Component | Requirement |
| :--- | :--- |
| **GPU** | NVIDIA **RTX 50-Series (Blackwell, `sm_120+`)** — RTX 5070 / 5070 Ti / 5080 / 5090 |
| **Driver** | NVIDIA R580+ (CUDA 13+ compatible) |
| **OS** | Linux x86-64 with glibc 2.38+ (CachyOS, Arch, Fedora, Ubuntu 24.04+) |
| **RAM** | 32 GB recommended (16 GB works with automatic SSD n-gram streaming) |
| **Storage** | ~40 GB free disk space |

---

## Building From Source

```bash
cargo build --release
install -m 755 target/release/llm-panel ~/local-llm/bin/llm-panel
```

---

<div align="center">
<sub>Built with Rust, egui, Basalt, and OpenCode v2.</sub>
</div>
