# LocalLM's design

The look of LocalLM's Qt Quick window (LLM Panel until December 2026; some pictures still carry that name). Nothing here carries over the egui look.

- **Step 1** drew three directions (A Hearth, B Graphite, C Aurora). The owner picked **B · Graphite**.
- **Step 2**, this folder's main content, turns Graphite into the design system: the tokens as a `Theme.qml`
  singleton, every component with its states, every screen, and a QML kit that fits the Qt foundation
  (`claude/qt-foundation`).
- **Step 3** put Graphite into the Qt app (`qt/`, the program `locallm-app`): the kit moved into the app's QML
  module `qt/qml/`, and everything the app has today was restyled: the window, the sidebar, Chat, the composer,
  the artifact rows and the artifact pane. `qt/` shows it in the real app, next to the design's pictures.
- **The Running list** came after: the Code screen will run on DeepSeek Harness, and every server or command the
  harness leaves running is listed with its address, how long it has run and a Stop button. It is designed (one
  sheet, four screens) and built in QML, ready for the port step to mount (spec, sections 6, 7 and 9).
- **The themes** (22 December 2026): five beside Graphite, which stays as it is and stays the default. Umber (warm
  and dim) and Onyx (true black) are dark; Chalk (white, crisp), Vellum (paper and ink) and Fog (soft grey) are
  light. Settings › General picks one, or one for each side of the desktop's light and dark setting (spec, section 2).

## Where to look

Start with **[system/SPEC.md](system/SPEC.md)**: the rules, the screen list and how to build it in Qt.

| What | Where |
|---|---|
| The rules | `system/SPEC.md` |
| Every value (159 tokens) | `system/TOKENS.md`, generated from `system/tokens.toml` |
| The other themes, a file each | `system/themes/*.toml`: the colours only; what they leave out follows from what they set |
| Every component and state, 10 sheets | `components/`: `foundations`, `buttons`, `inputs`, `overlays`, `lists`, `messages`, `gates`, `chrome`, `running`, `settings` |
| Every screen, 53 pictures | `screens/`; all of them on one sheet in `screens/overview.png` |
| The QML (module `LlmPanel`) | `../qt/qml/`: `Theme.qml`, `Icons.qml`, the kit and the app's own files (spec, section 9) |
| The kit drawn by Qt itself | `system/gallery.png`, from `system/Gallery.qml` |
| The Running list drawn by Qt itself | `system/running.png`, `running-states.png`, from `system/RunningGallery.qml` |
| The coding agent's settings drawn by Qt itself | `system/settings.png`, `settings-states.png`, `settings-tab.png`, from `system/SettingsGallery.qml` |
| The real app beside the design | `qt/compare/` (design on the left, Qt on the right), `qt/shots/` (every state), `qt/README.md` |
| Code colours for syntect, a file a theme | `../qt/src/themes/*.tmTheme` |
| The mono font and its licence | `../assets/AdwaitaMono-Regular.ttf`, `AdwaitaMono-OFL.txt` |
| Step 1's three directions | `directions/` |

Screens are 1440×900 PNGs (`window-narrow` and `code-running-narrow` are 1000×700, `settings-code-limits` is
1440×1000). The sheets are 1440 wide and as
tall as they need.

## Rebuilding

```
python3 design/src/tokens.py       # tokens.toml, themes/*.toml -> qt/qml/Theme.qml, qt/src/themes.rs, qt/src/themes/*.tmTheme, TOKENS.md, the mockups' CSS
python3 design/src/tokens.py --check   # writes nothing; fails when a theme lacks a colour or a written file is old
python3 design/src/contrast.py    # every theme: is all of it readable, are red, green and amber apart (--table)
python3 design/src/icons_qml.py    # src/icons/*.svg -> qt/qml/Icons.qml
python3 design/src/build.py        # templates -> design/.build/*.html
design/src/render.sh screens/ components/    # -> design/screens/*.png, design/components/*.png
python3 design/src/contact.py      # -> design/screens/overview.png
python3 design/src/qt_gallery.py   # loads the kit (qt/qml) in Qt, checks it, -> system/gallery.png
python3 design/src/qt_running.py   # the same for the Running list -> system/running*.png (--display: see qt/README.md)
python3 design/src/qt_settings.py  # and for the coding agent's settings -> system/settings*.png (--display too)
python3 design/src/qt_compare.py   # design/screens + design/qt/shots -> design/qt/compare/*.png
```

The app's own screenshots (`qt/shots/`) come from the real program on a private display: see `qt/README.md`.

- Needs Python 3 with Jinja2, Pillow and PySide6 (Qt 6), and Firefox. Nothing is downloaded.
- `render.sh` takes name filters (`render.sh screens/code-`) and makes each picture at 1x and 2x; `SCALES=1` makes
  only the 1x. The `@2x` pictures of Step 2 are not in git (they triple its size): make them when needed.
- Firefox runs headless with a profile of its own in `design/.render/` (not in git). Qt runs without a screen
  (`QT_QPA_PLATFORM=offscreen`). No window opens on the desktop.
- The mockups are Jinja2 templates: `src/screens/`, `src/components/`, with Graphite's parts and stylesheet in
  `src/g/` and the shared content (the conversation, the coding task, the diff) in `src/shared/`. Their CSS reads
  the same tokens as `Theme.qml`, so the pictures and the QML can't disagree about a value.
- Change a value in `system/tokens.toml` (Graphite) or `system/themes/`, never in `Theme.qml` or the CSS.
- Don't re-render `directions/` unless Step 1 is being changed: `render.sh a/ b/ c/`, then `overview.py`.

## What Step 2 decided

Graphite as the owner picked it, with B's own window buttons, Review pane, Settings page and search field. Beyond
that (details and reasons in the spec):

- **Fonts:** Inter 400 and 600 and Adwaita Mono 400, all bundled; no other weights and no italic. Nothing was
  downloaded, and nothing needs to be.
- **Icons:** Lucide (ISC), drawn from path data by `Icon.qml`, so they take any colour and size and need no
  image files. This replaces Phosphor.
- **Artifacts stay**, in the docked pane on the right (Qt WebEngine in the build).
- **New next to today's app:** Settings as a page, a search-and-commands field in the title bar (Ctrl+K), a status
  bar, the approval docked above the composer, starters on the empty chat, text size in four steps, and one new
  shortcut (Ctrl+\\ for the artifact pane). Each can be dropped without touching the rest.

## What is checked, and what isn't

- Every picture was looked at after its last change.
- **In the real app** (Step 3; private headless display, fake HOME, demo chats, the GPU wall on): every state the
  app has was photographed and set beside the design's picture; a real pointer and keyboard went through every
  control that is wired, the shortcuts, typing, selecting, the wheel, the scroll bar, maximise and resize; the
  four text sizes; windows from 1920 × 1080 down to the smallest, 760 × 520. No QML warning in any run.
- The workspace builds with no warnings and the whole test suite passes (`design/qt/suite.sh`).
- The kit alone loaded in Qt 6.12 without warnings, and a script checked with a real pointer and keyboard that
  a button's hover, pressed and focus colours are the tokens' (`qt_gallery.py`). The gallery's
  `Composer` takes the app's `MessageModel` and `BlockFrame` reads `Backend`, which only the app's binary has: the
  script adds stand-ins for both from `system/standin/` (as the Running list and the settings have theirs).
- **The Running list** isn't mounted in the app yet, so it was checked in a gallery of its own (`qt_running.py`), on
  the private display with OpenGL and with no screen: a pointer and keyboard over every piece (Stop, Stop all, the
  address, the cross, Tab, Space, Enter, the popover, the quit prompt), a project given as a folder, an exit code
  nobody has, the engine's own sentences and examples of a time, the clock, and no QML warning.
- **The coding agent's settings** (the Limits tab) aren't mounted either, and were checked the same way
  (`qt_settings.py`): typing numbers with their units, Enter, Esc and leaving a field, a number that doesn't fit,
  Reset, the model's menu by pointer and keyboard, the models list and its rules, a change on its way, refused,
  out of reach and changed elsewhere, the tab's states, Tab's order, Settings' search, 400 wide and the largest text
  size, and no QML warning. Its left column sits on the design's picture line for line.
- **Not checked:** Windows, a real GPU (the private display and the gallery draw in software, which leaves out
  shadows and glows in the gallery), a HiDPI screen. The screens the app doesn't have yet (Code, Review, Settings,
  MCP, setup, menus) exist only as design pictures. The Running list and the agent's settings have never run on a
  real engine: their rows come from stand-ins.

# Step 1: the three directions

Kept for the record. Three clearly different looks, each drawn on the same five screens with the same content.
`directions/overview.png` shows all fifteen pictures on one sheet; each screen is a 1440×900 PNG with a `@2x` copy
beside it, in `directions/<a|b|c>/`: `chat`, `code`, `review`, `sidebar`, `settings`.

I recommended A (Hearth) as the nearest to Claude Desktop and the cheapest to build well; the owner picked B.

## The three directions

### A · Hearth: warm and calm

The idea: a quiet room for long conversations. The model's answers are set like a page in a book, and the app steps
back.

- **Surfaces:** warm charcoal in a few close tones. Areas are told apart by tone, with almost no lines.
- **Type:** the model's prose in a serif (Noto Serif); the app's own words in Inter; code in JetBrains Mono.
- **Colour:** one pale brass accent, used for the main button and for "this needs you". Nothing else is coloured.
- **Layout:** a full-height sidebar; the title row is part of the window, with plain window buttons on the right. An
  artifact or the Review list opens as a rounded sheet on the right. Settings is a dialog with its sections on the
  left.
- **Closest to:** Claude Desktop.

### B · Graphite: dense and exact

The idea: an instrument for people who live in it all day. Everything is in view and nothing is decoration.

- **Surfaces:** cool graphite, split by hairlines into panes that dock edge to edge. Small radii, tight rows.
- **Type:** Inter for words, a monospaced face (Adwaita Mono) for every number, time, path and label.
- **Colour:** one electric blue for selection and the main button; amber only for "needs your OK".
- **Layout:** a title bar across the window with a search-and-command field (Ctrl+K) and Windows-style window
  buttons. Chat and Code are tabs at the top of the sidebar, which collapses to an icon rail. The artifact, the
  agent's changes and the terminal are tabs in a docked pane on the right. A status bar at the bottom. The approval
  docks above the composer. Settings is a page with every value showing.
- **Closest to:** an editor such as Zed or VS Code.

### C · Aurora: soft and friendly

The idea: the app as a few frosted panels floating on a slow wash of colour. Round, light, a little playful.

- **Surfaces:** translucent "islands" (sidebar, composer, artifact panel, dialogs) over a dark canvas with soft violet,
  rose and teal light. Large radii; pills for every control.
- **Type:** Inter with its rounder letter shapes (single-storey "a"), Inter Display for titles, JetBrains Mono for code.
- **Colour:** a lilac-to-rose gradient marks what you can do next: Send, New chat, Allow, the switches. It keeps the
  lilac and rose of today's app.
- **Layout:** no title bar: the chat's title and round window buttons sit on the canvas. Tool steps are small pills.
  The approval is a card with a glowing edge. The Review list is a card in the conversation, each file opening in
  place. Settings is a frosted dialog with tabs and grouped rows.
- **Closest to:** GNOME's own apps, with more colour.

## The same in all three

Every feature of today's app has a place. Where things are:

- **Sidebar:** the collapse toggle, the Chat and Code switch, new chat, search, chats by date with pinned chats and
  folders (Code: the project picker and its sessions), the model card, Settings, Tools, the server log.
- **Model card:** a click on the name picks the model or profile, a click on the second line picks the context size,
  a small Start or Stop button sits beside the name, RAM and VRAM share one row.
- **Chat, top:** the title (its menu: rename, pin, export, chat instructions, temporary chat, compare, delete), the
  context meter (its menu: Compact), find, and "…".
- **A reply:** the thinking line, the artifact card (Code, Open), code blocks (Wrap, Copy), then Copy, Remember this,
  Retry and the speed.
- **Composer:** attach, the Think level, Memory, Artifacts, Send. In Code: attach, Think, the mode (Ask, Review, Turbo,
  Plan), and Stop while the agent works.
- **Code, top:** project and session, the context meter, the Always-allow rules (shield), MCP servers (plug), the
  terminal, and "…".
- **Approval:** Allow (Y), Always allow (A), Deny (N), with the command and the reason.
- **Review:** Accept and Reject for each file and for all, the "terminal" tag with its note, the diff.
- **Artifact panel:** the version menu, Preview and Code, reload, copy, open in browser, close.

## Mix and match

These parts are independent of the direction:

- **Window buttons:** plain glyphs (A), Windows-style (B), GNOME-style circles (C). All sit on the right.
- **Review:** a side panel (A, B) or a card in the conversation (C).
- **Settings:** a dialog with sections on the left (A), a page (B), or a dialog with tabs and groups (C).
- **Search:** in the sidebar (A, C) or a command field in the title bar (B).

## Built for Qt Quick

Everything is rectangles with radii, borders, gradients, shadows, text and SVG icons. Qt 6.12 on this machine has
`MultiEffect` and `RectangularShadow`.

- **A** needs no blur. Shadows only under the sheet, menus and dialogs.
- **B** needs no blur and almost no shadows. Hairlines are 1 px rectangles.
- **C** needs the most: the colour wash (a few radial gradients, or one image), translucent panels, and real blur in
  two places (behind the Settings dialog, and under the composer when text scrolls beneath it). That costs GPU time
  and needs a plainer fallback when Qt renders in software.

The artifact page inside the panel is web content (Qt WebEngine), so it keeps its own look in every direction.

## Fonts and icons

All are open-licensed and can be bundled, so Linux and Windows look the same.

- **Fonts** (SIL OFL 1.1, already installed here): Inter and Inter Display, JetBrains Mono, Noto Serif and Noto Serif
  Display (A), Adwaita Mono (B). Inter and JetBrains Mono are already in the app's `assets/`.
- **Icons:** Lucide (ISC). The ones the mockups use are in `src/icons/`, with the licence.
- **Not tried, because they need a download:** Source Serif 4 or Newsreader for A's prose, Geist Mono or IBM Plex Mono
  for B. Say so if you want them tried in Step 2.
