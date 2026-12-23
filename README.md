# LocalLM

LocalLM is a Linux desktop app for chatting and coding with an AI model that runs on your own NVIDIA graphics card. It sets the model up for you: there are two to choose from, and a wizard in the app installs either one, with everything it runs on.

![LocalLM's window: chats on the left, a conversation about growing vegetables on a balcony, and beside it the planting calendar the model made, with a slider for the month.](assets/readme/chat.webp)

- **Chat** with folders, search, files and pictures, and a memory note you control.
- **Artifacts**: pages, diagrams and small apps the model writes open beside the chat, and can be installed as apps of their own.
- **Code**: an agent works in your project folder, and you choose how much it may do without asking.
- **From your other devices**: your laptop or phone can use the model over your own Tailscale network.

LocalLM used to be called LLM Panel: see [Coming from LLM Panel](#coming-from-llm-panel).

**Contents:** [What you need](#what-you-need) · [Install](#install) · [First start](#first-start) · [Models](#models) · [Chat](#chat) · [Artifacts](#artifacts) · [Code](#code) · [Other devices](#use-it-from-your-other-devices) · [Terminal](#in-the-terminal) · [Privacy](#privacy) · [Windows](#windows) · [Licence](#licence)

## What you need

| Part | Needed |
|:--|:--|
| Graphics card | NVIDIA RTX 50 series, best with 16 GB. With less memory the model gets a shorter context. |
| Driver | NVIDIA R580 or newer |
| System | Linux on a 64-bit Intel or AMD processor with AVX2. Made and tested on CachyOS, which is based on Arch. |
| Qt | 6.12, with Qt WebEngine, from your distribution |
| Memory | 32 GB recommended. With less than 56 GB, part of the model is read from the disk as needed. |
| Disk | about 40 GB free for Qwen4, 23 GB for Glimmer |

No such card? LocalLM can also use a model that runs on another computer, or a company's model with your own API key. The wizard offers the first; both are in Settings › Model.

## Install

There is no ready-made package at the moment, so you build LocalLM from source. On CachyOS or Arch:

```bash
sudo pacman -S --needed base-devel git curl rust \
  qt6-base qt6-declarative qt6-webengine qt6-webchannel qt6-positioning
git clone https://github.com/Ryzen1998/llm_panel.git
cd llm_panel
cargo build --release -p locallm -p llm-panel-qt
target/release/locallm
```

If you use `rustup`, leave out `rust`; any Rust from 1.88 on should do. Other distributions haven't been tried. They need the same Qt parts with their development files.

The last line opens LocalLM with its setup wizard.

## First start

The wizard does the work. It looks at your computer, lists what it will fetch and how much room that takes, and starts when you press one button. You see the progress of each part. You can stop at any time and carry on later: downloads continue where they stopped.

![The setup wizard on its Muse Glimmer page: the graphics card, CUDA toolkit, compiler and Git are ticked off, then the five parts it will install with their sizes, and the button Install Glimmer.](assets/readme/wizard.webp)

At the top you choose between two models. One is enough, and you can add the other later in Settings › Setup wizard.

**Qwen4 35B** needs nothing prepared and no administrator rights. The wizard

- installs [Basalt](https://github.com/jesdga95/basalt), the engine that runs it, with its Python packages;
- fetches NVIDIA's cuBLAS library if your system doesn't have it;
- downloads the model, about 34 GB;
- sets up [OpenCode](https://opencode.ai) for it, if you leave that ticked.

**Muse Glimmer 1.5 30B** has an engine that is built for your card, and the wizard does that too. It

- checks the graphics card, NVIDIA's CUDA toolkit, the C++ compiler and Git. If one is missing that only an administrator can install, it shows the command to copy where it knows one, or a link to NVIDIA's page;
- fetches the engine and its Python packages, and builds it on your computer, which takes a while;
- downloads the model and a small second model that makes it faster, and checks every file.

That is about 23 GB in all. This part of the wizard is new: it has been tested step by step with stand-ins, but not yet with a whole real install.

When it's done, press Start under the chats, or just send a message. LocalLM can stop the model again when it's idle.

In a terminal, `locallm setup` installs Qwen4 and `locallm setup glimmer` installs Glimmer.

### LocalLM in your app menu

Setting up Qwen4 also copies LocalLM to `~/local-llm/bin`, adds it to your app menu and links the command `locallm` into `~/.local/bin`. If you set up only Glimmer, or want the menu entry's icon, quit LocalLM and run this once in the folder you cloned:

```bash
packaging/linux/install-local.sh
```

### The coding agent

The Code screen uses [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness), which the wizard doesn't install yet. It needs Node.js 24.22.3 or a later 24, or 26.13.1 or newer:

```bash
sudo pacman -S --needed nodejs npm
mkdir -p ~/local-llm/dsh && cd ~/local-llm/dsh
npm install @deepseek-ai/dsh@0.3.0-rc.2
```

LocalLM is made for this version.

### Updating

Quit LocalLM, then in the folder you cloned:

```bash
git pull
cargo build --release -p locallm -p llm-panel-qt
packaging/linux/install-local.sh
```

`install-local.sh --dry-run` shows what it would change, and `--undo` puts back what was there. It leaves your chats, settings and models alone.

## Models

The [wizard](#first-start) sets up either local model, or both. One runs at a time: picking the other stops the first, and LocalLM asks before it does that to a model in use.

| | Qwen4 35B Unbound | Muse Glimmer 1.5 30B Uncensored |
|:--|:--|:--|
| Good for | Chat, Code, and programs made for either OpenAI or Anthropic | Chat and Code, with the long context preset |
| Context | 32K to 256K tokens; 128K is preset on a 16 GB card | 256K, or 32K in its Safe setting |
| Disk | about 34 GB | about 23 GB with its engine |
| Set up by | the wizard | the wizard |
| Needs | an RTX 50 card | an NVIDIA card with 16 GB, the CUDA toolkit and a C++ compiler; the wizard checks and helps with what's missing |
| Runs on | [Basalt](https://github.com/jesdga95/basalt) | [glimmer-exl3-cpp](https://github.com/snirjhar-colab/glimmer-exl3-cpp) |
| Other programs reach it by | OpenAI's and Anthropic's formats | OpenAI's chat format |
| Model page | [Qwen4-35B-A3B-Unbound](https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt) | [Muse-Glimmer-1.5-30B-Uncensored](https://huggingface.co/Honkware/Muse-Glimmer-1.5-30B-Uncensored-exl3-SC-3.0bpw) |

Both are uncensored versions: they refuse less than the originals, so what you ask for and do with the answers is up to you.

Both models have been run on an RTX 5070 Ti with 16 GB; other cards haven't been tried.

**Models from companies** are optional. With your own API key you can add DeepSeek, OpenAI, Anthropic, or any address that speaks OpenAI's format. This part has only been tested with stand-ins for the companies' servers so far.

## Chat

- Folders, pins, and a search through all chats (`Ctrl+K`).
- Files, PDFs and pictures, from a dialog, by drag and drop, or pasted with `Ctrl+V`.
- Edit a message or try again: the earlier versions stay, and you can switch between them.
- **Think** sets how long the model thinks first: Off, Low, High or Max.
- **Memory** is a plain text file, `~/local-llm/memory.md`. Only you add to it, with **Remember this** or by hand, and you can turn it off.
- Long chats are summed up when the context gets full, so they can go on.
- Formulas, tables and coloured code; temporary chats that are never saved; export as Markdown.

The model in Chat has no tools: it can't search the web or open files by itself. The agent on the Code screen can.

Six themes, three dark and three light, or whichever fits your desktop's setting:

![The same chat in two themes, Graphite (dark) and Chalk (light): a question about savings, answered with a formula, a few lines of Python and a table.](assets/readme/themes.webp)

## Artifacts

Ask for a page, a chart, a diagram, a document or a small tool, and it opens beside the chat.

- Some 60 libraries are built in and work offline, among them React, Tailwind, Chart.js, D3, Mermaid, Three.js and p5.js. [The whole list](qt/vendor/README.md).
- Each change is a new version. You can go back to an older one and see what changed.
- An artifact runs in a sandbox without network access. What it saves is kept for next time.
- Save it as one HTML file, or a drawing as PNG or SVG.
- **Install as app** puts it into your app menu with a window of its own. Its internet access is off until you turn it on for that app.

## Code

Open a project folder and say what you want. The agent reads, edits and runs commands there, and you see each step.

![The Code screen: on the left the agent's steps while it adds an option to a small Python program and runs the tests, on the right the changed files as a diff with Accept all and Reject all.](assets/readme/code.webp)

You choose how it works, and can change it at any time:

| Mode | What it does |
|:--|:--|
| Ask | Asks before each edit and command. |
| Review | Works without asking. Afterwards you accept or reject each changed file. |
| Turbo | Works without asking and without a review. |
| Plan | Only reads. It asks you questions and proposes a plan, and changes nothing until you approve it. |

In Review and Turbo, risky steps still ask, such as `sudo`, `git push` or deleting outside the project. That is a safety net and not a sandbox: the agent runs as you, so keep your work in git.

![A plan the agent proposes in Plan mode: what changes, what stays, and the choice to build it in Ask, Review or Turbo or to keep planning.](assets/readme/plan.webp)

- **Plan with one model, build with another**, for example a company's model for the plan and your local one for the work.
- **Running** lists what the agent started, such as a development server, each with a Stop button.
- **Terminal**: your own shell in the project folder, next to the conversation.
- **Web search** with a [Tavily](https://tavily.com) key, your own [SearXNG](https://docs.searxng.org) server, or DuckDuckGo. DuckDuckGo needs no setup but often blocks automatic searches.
- **MCP servers**: add your own, or take over those that other apps on your computer already use. A project's own servers start only after you allow them.
- **Pictures** in your messages, and screenshots the agent can take of your screen. In Ask mode it asks first.

**Tools**, at the foot of the sidebar, opens OpenCode, Aider, Hermes Agent or DeepSeek Harness in a terminal, set up for the model in use, if you have them installed.

## Use it from your other devices

Turn on **Use from my other devices** in Settings › Model, and programs on your other computers and phones can use the model over your own [Tailscale](https://tailscale.com) network.

![Settings, Model: "Use from my other devices" is on, with the address, the key, the model's name and its context size, each with a Copy button.](assets/readme/devices.webp)

- Copy the address, the key, the model's name and its context size into the other program. With Qwen it can be one made for OpenAI's or for Anthropic's format, with Glimmer only for OpenAI's chat format.
- It works while LocalLM is open, or `locallm daemon` runs. It is off until you turn it on.
- Only devices in your Tailscale network can connect, and only with the key.
- Glimmer gets large pictures made smaller, so that they fit on the graphics card beside it.
- A model that isn't running starts at the first request, if **Start the model when you send** is on. It isn't stopped for being idle while another device uses it.

## In the terminal

| Command | What it does |
|:--|:--|
| `locallm` | opens the window |
| `locallm tui` | the chats in a terminal, without the window |
| `locallm daemon` | runs LocalLM without a window, until you stop it |
| `locallm install-service` | sets that up to start at login, through systemd |
| `locallm status` | what LocalLM and the model are doing |
| `locallm stop` | stops that and the model (`--keep-model` leaves the model running) |

## Privacy

With a local model, your chats and your code stay on your computer. LocalLM has no account and sends no usage data, and the telemetry and uploads of DeepSeek Harness are turned off. These things do use the internet:

- setup, which downloads the programs and models;
- a company's model, if you add one: it gets the conversations you use it for;
- the Code agent: its web searches, the pages it opens and the commands it runs;
- MCP servers you add, and the catalogue of servers when you open it;
- installed artifacts whose internet access you turned on.

Everything LocalLM keeps is in `~/local-llm`: chats, settings, memory and models. API keys are in a folder there that only your user can read.

## Coming from LLM Panel

LLM Panel became LocalLM in December 2026. On Linux it has a new window, and your chats and settings stay where they are, in `~/local-llm`. Quit LLM Panel, get the packages, the code and the build as under [Install](#install), but instead of the last line run:

```bash
packaging/linux/install-local.sh
```

It puts LocalLM in LLM Panel's place. `--undo` brings LLM Panel back.

## Windows

LocalLM isn't available for Windows yet; it is planned for later. The older app, LLM Panel, can still be built from source for Windows 10 and 11, but it has only been tested under Wine and on GitHub's build machines. The scripts are in [`packaging/windows`](packaging/windows) and [`packaging/jcode`](packaging/jcode/README.md).

## Working on LocalLM

The engine is written in Rust and the window in Qt Quick. [`CLAUDE.md`](CLAUDE.md) describes how it is put together and how to run the tests, and [`design`](design/README.md) holds the design. Run tests only with `HOME` set to an empty folder, so they can't touch your own chats.

## Licence

LocalLM's own code is under the [MIT licence](LICENSE). What comes with it keeps its own licence:

- The libraries for artifacts are mostly under MIT, ISC, BSD or Apache 2.0. p5.js is under the LGPL 2.1, and Font Awesome's icons and fonts are under CC BY 4.0 and the OFL. They are listed in [`qt/vendor/README.md`](qt/vendor/README.md), with their texts in [`qt/vendor/licenses`](qt/vendor/licenses).
- The fonts Inter, Adwaita Mono, JetBrains Mono and Noto Emoji are under the SIL Open Font License 1.1, Phosphor's icons under MIT; their texts are in [`assets`](assets). Lucide's icons are [under ISC](design/src/icons/LICENSE-lucide.txt).

These are separate programs and files under their own terms. LocalLM uses, downloads or starts them:

| Name | Licence |
|:--|:--|
| [Qt 6](https://www.qt.io) | LGPL 3, from your distribution |
| [Basalt](https://github.com/jesdga95/basalt) | MIT |
| [DeepSeek Harness](https://github.com/deepseek-ai/deepseek-harness) | MIT |
| [glimmer-exl3-cpp](https://github.com/snirjhar-colab/glimmer-exl3-cpp) | AGPL 3 |
| Muse Glimmer 1.5 30B Uncensored | Apache 2.0 and Meta's usage policy for Muse Glimmer |
| Qwen4 35B Unbound | see [its page](https://huggingface.co/nokeepai/Qwen4-35B-A3B-Unbound-Basalt) |
| OpenCode, `uv`, cuBLAS, CUDA | see their own pages |

Thanks to everyone who makes them.
