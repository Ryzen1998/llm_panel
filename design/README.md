# LLM Panel redesign: three directions

Step 1 of the redesign for the Qt Quick version. Three clearly different looks, each drawn on the same five screens
with the same content, so they can be compared like for like. Nothing here carries over the egui look.

Pick one, or parts of several. Step 2 turns the pick into the design system: `Theme.qml`, every component with its
states, and every screen.

## Where to look

`directions/overview.png` shows all fifteen pictures on one sheet. Each screen is a 1440×900 PNG with a `@2x` copy
(2880×1800) beside it, in `directions/<a|b|c>/`:

| Screen | File |
|---|---|
| Chat: a reply with code blocks, and an artifact open inside the window | `chat.png` |
| Code, mid-task: the agent asks to run a command (Ask mode) | `code.png` |
| Code, after a task: the Review list of changed files, with a diff | `review.png` |
| Sidebar: Chat, Code, search, collapsed, and the model card's states | `sidebar.png` |
| Settings | `settings.png` |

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

## My recommendation

**A (Hearth).** It is the calmest and the most "finished" of the three, it is the nearest to the Claude Desktop feel
the owner asked for, and it is the cheapest to build well in Qt Quick: flat surfaces and text, no blur. If the lilac
and rose are missed, A's accent is one token and can carry them.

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

## Rebuilding the pictures

```
python3 design/src/build.py     # templates -> design/.build/*.html
design/src/render.sh            # -> design/directions/<a|b|c>/*.png, 1x and 2x
python3 design/src/overview.py  # -> design/directions/overview.png
```

- Needs Python 3 with Jinja2 and Pillow, and Firefox.
- The pages are Jinja2 templates in `src/<a|b|c>/`; the shared content (the conversation, the coding task, the diff)
  is in `src/shared/`.
- Firefox runs headless with a profile of its own in `design/.render/` (not in git).
