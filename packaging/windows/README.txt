LLM Panel: local AI chat, a coding agent and the model server
(NVIDIA RTX 50-series, Windows 10/11 x64)

How to install:
  1. Unzip this folder anywhere, for example in Downloads.
  2. Double-click llm-panel.exe. The app isn't signed, so Windows may say it protected
     your PC: click "More info", then "Run anyway".
  3. Click "Install & Set Up".

Setup puts everything in your user folder, %USERPROFILE%\local-llm (no admin rights needed):
  - LLM Panel itself (local-llm\bin\llm-panel.exe, with llm-panel-viewer.exe beside it) and a
    Start-menu shortcut
  - uv and the Basalt engine (its latest Windows x64 release) with its Python environment
  - CUDA 13 cuBLAS (two DLLs from NVIDIA's nvidia-cublas package), beside basalt.exe
  - Qwen4-35B-A3B-Unbound (NVFP4, about 32 GiB; the download resumes if it stops)
  - OpenCode's settings for your local model. To use OpenCode, install it from opencode.ai
    (for example: npm i -g opencode-ai); LLM Panel finds it.

Coding: the Code screen (Ctrl+2) runs jcode, an open-source coding agent, on your local
model; you choose how much it asks before edits and commands (Ask, Review or Turbo). The
jcode it uses comes in this folder (jcode\): LLM Panel's build of jcode 1.11.5 for Windows,
with two small changes so that it starts only the MCP servers you set up in LLM Panel and so
that a finished plan ends with its answer. jcode\BUILD-INFO lists what was built and the
files' checksums; LLM Panel checks them before using it, so nothing is downloaded for it.
jcode is MIT-licensed, (c) Jeremy Huang (github.com/1jehuang/jcode): see jcode\LICENSE.

Artifacts: in Chat the model can make pages, small apps, charts, diagrams and documents. Each
shows as a card in the reply; Open shows it in LLM Panel's own viewer window
(llm-panel-viewer.exe), never in a browser. The viewer works offline: the libraries the model
uses (React, Chart.js, D3, Mermaid, Tailwind, Three.js) come with it, and an artifact can't
reach the network or your files. The switch is the Artifacts button under the message box.

From a terminal: llm-panel.exe is a windowed app, so Command Prompt doesn't wait for it.
Use "start /wait llm-panel status" (or setup, stop, --help) to see its output before the
prompt comes back. "llm-panel tui" opens the terminal UI in a window of its own.

Requirements:
  - NVIDIA RTX 50-series GPU (Blackwell) with a current driver (R580 or newer)
  - Windows 10 (version 1903 or newer) or Windows 11, 64-bit
  - For artifacts: the Microsoft Edge WebView2 Runtime. It comes with Windows 11 and current
    Windows 10; if it's missing, Open says so and where to get it.
  - About 40 GB of free disk space
