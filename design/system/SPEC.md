# LLM Panel design system: Graphite

The look of the Qt build of LLM Panel: dark, dense and exact, drawn with lines instead of shadows,
with one blue accent. This file is the rules. The values are in [TOKENS.md](TOKENS.md), the pictures in
[`../components/`](../components) (every component and state) and [`../screens/`](../screens) (every
screen), and the same thing in QML in [`LlmPanel/`](LlmPanel).

| What | Where |
|---|---|
| The values, one source | `system/tokens.toml` → `python3 src/tokens.py` → `LlmPanel/Theme.qml`, `TOKENS.md`, `graphite.tmTheme`, the mockups' CSS |
| Components and their states | `components/*.png`: foundations, buttons, inputs, overlays, lists, messages, gates, chrome |
| Screens | `screens/*.png` (43), all on `screens/overview.png` |
| The QML kit | `system/LlmPanel/` (module `LlmPanel`, 27 files), shown by `system/Gallery.qml` → `system/gallery.png` |
| Fonts | Inter 400 and 600 (already in `assets/`), Adwaita Mono 400 (`system/fonts/`) |
| Icons | Lucide, ISC licence (`src/icons/`), as path data in `LlmPanel/Icons.qml` |

## 1. Principles

1. **Lines, not shadows.** Panes, rows and controls are parted by 1 px lines. Only things that float over
   the window (menus, dialogs, tooltips, toasts, the approval) have a shadow.
2. **Six flat greys.** The darkest is the window's edge (title bar, sidebar, status bar), the next is
   the canvas, and each step up is nearer to you. Nothing has a gradient. Wells (code, diffs, the
   terminal, fields) go back down to the darkest.
3. **One accent, used sparingly.** Blue marks where you are (the selected row's bar, the current tab,
   focus) and the one main action of a place. Two accent-filled things on one screen means one is wrong.
4. **Colour never carries the meaning alone.** Green, amber and red always come with a word or an
   icon. Amber is also the colour of "the agent is waiting for you".
5. **Words in Inter, facts in mono.** Every number, time, path, command and small caps label is in the
   mono face, so facts line up and read as facts.
6. **Dense, but with one size of everything.** Controls are 22, 24 or 28 px high; rows 28; bars 36.
   Interface text is 12 or 13 px, a message 14. If a layout needs another size, the layout is wrong.

## 2. Colour

All values: [TOKENS.md](TOKENS.md). The rules:

- **Surfaces** `bg0`–`bg5`: `bg0` chrome, `bg1` canvas, `bg2` raised (composer, cards, menus, dialogs),
  `bg3` a default button, `bg4` tracks, tags and key hints, `bg5` the strongest neutral. `inset` (= `bg0`)
  is for wells.
- **Lines**: `line` between panes and rows, `lineStrong` around a control or card, `lineHover` for that
  outline under the pointer, `windowBorder` for the window's own edge.
- **State tints** `hoverTint`, `selectTint`, `pressTint` are one cool white at 5.5, 9 and 12 %, laid
  over whatever is underneath, so a row behaves the same on every surface. Filled controls (buttons)
  step through the solid greys instead: `bg3` → `bg4` → `bg5`.
- **Text** has six levels, each with one job. Contrast on the canvas (`bg1`):

  | Token | Use | Contrast |
  |---|---|---|
  | `text` | titles, labels, values | 15.4 : 1 |
  | `textProse` | the words of a message | 13.8 : 1 |
  | `textCode` | code with no colour of its own | 13.0 : 1 |
  | `textDim` | secondary: unselected rows, a button's icon | 7.9 : 1 |
  | `textMuted` | metadata, placeholders, descriptions | 4.7 : 1 |
  | `textFaint` | disabled text, line numbers, group headers | 3.0 : 1 |

  Nothing a person must read is below `textMuted`.
- **Accent** `accent` (`accentHover`, `accentPressed`, `textOnAccent` on it). `accentSoft` is its quiet
  fill (the model's avatar, a marked word), `accentLine` its outline (an open artifact's row, the
  focused composer), `focusRing` the keyboard ring, `selection` selected text.
- **Meaning**: `ok` done, added, running; `warn` needs you, loading, take care; `bad` failed, removed,
  destructive. Each has a `…Soft` background and a `…Line` outline.
- **Modes**: Ask `modeAsk` (neutral: the safe default), Review `modeReview` (teal), Turbo `modeTurbo`
  (amber), Plan `modePlan` (accent). The colour is on the mode's icon in the composer chip and the
  status bar, and on Plan's cards.
- **Code**: seven `syn…` colours on `inset`, also written out as `graphite.tmTheme` for syntect.
  Comments are upright and grey. The terminal has its own 16 `term…` colours from the same family.
- A one-off opacity is `Theme.tint(colour, alpha)`, never a new literal.

## 3. Type

Two families, both bundled, so Linux and Windows draw the same words: **Inter** (400 and 600) and
**Adwaita Mono** (400). There is no 500 or 700 and no italic: don't ask Qt for `Font.Medium` or
`Font.Bold` (it would pick 600 or fake one), and show emphasis in `text` colour, not slanted.

| Token | Size / line | Face | Use |
|---|---|---|---|
| `fontSizeDisplay` | 20 / 26 | Inter 600 | the one big line of an empty screen or of setup |
| `fontSizeTitle` | 15 / 20 | Inter 600 | a section's heading |
| `fontSizeProse` | 14 / 22 | Inter 400 | the words of a message, the composer |
| `fontSize` | 13 / 18 | Inter 400, 600 | the interface: rows, labels, menus, titles in bars |
| `fontSizeSmall` | 12 / 17 | Inter 400 (600 on a filled button) | buttons, chips, fields, descriptions |
| `monoSize` | 12 / 19 | Adwaita Mono | code, diffs, the terminal, paths, commands |
| `monoSizeSmall` | 11 / 14 | Adwaita Mono, word spacing −2.4 | metadata: times, counts, speeds, the status bar |
| `monoSizeCaps` | 10 / 14 | Adwaita Mono, caps, tracking 0.9 | small caps labels: PINNED, READ, APPROVAL NEEDED |

Sizes are whole pixels (QML's `font.pixelSize` is an integer). Names that can be long (a chat, a
file) are cut with "…" at the end and shown whole in a tooltip; paths are cut in the middle. Numbers
that change (speed, tokens, time) are in the mono face, so they don't jiggle.

## 4. Space, size, corners, shadows, motion

- **Space**: 2, 4, 6, 8, 10, 12, 16, 20, 24, 32 (`space2`…`space32`). 6 between an icon and its label,
  8 inside a control, 12 as a pane's margin, 16–24 between groups.
- **Heights**: title bar, tab strips and pane headers 36; a code block's or diff's header 28; the status
  bar 24; rows 28 (menu rows 26); controls 22 (`controlSm`, in headers and rows), 24 (`control`), 28
  (`controlLg`: approvals, dialogs, New chat).
- **Widths**: sidebar 252, its rail 44, the docked pane 620 (never under 380), the conversation's column
  800 with at least 20 beside it, the Settings section list 200, window buttons 46.
- **Icons**: 12 inside rows and fields, 14 in buttons and tabs, 16 standing alone. Stroke 1.75 in the
  icon's 24-unit box, round caps and joins.
- **Corners**: 3 key hints, tags, checkboxes; 5 controls and menu rows; 6 blocks (code, an artifact's
  row, an avatar); 8 containers (composer, menus, dialogs, the approval). The window itself is square.
- **Shadows** (blur, y, black at): popup 34 / 14 / 50 % for menus, popovers, tooltips, toasts; dialog
  60 / 24 / 60 % for dialogs and the palette; dock 30 / 10 / 35 % for the approval over the
  conversation's end. Nothing else has one.
- **Motion**: `durFast` 80 ms for hover, press and focus colours; `dur` 140 ms for a switch, a tab's
  bar, a menu or tooltip fading in; `durSlow` 220 ms for a pane or dialog opening and the sidebar
  folding. Things that arrive ease out, things that leave ease in, things that move ease in-out.
  Overlays fade where they are: nothing slides or scales. Spinner 900 ms a turn, a "working" dot
  breathes in 1,400 ms, the caret blinks every 530 ms. Text that streams in is never animated.

## 5. States

One table for every control. Sheets: `components/buttons.png`, `inputs.png`, `lists.png`.

| State | What changes |
|---|---|
| Hover | Outlined controls: fill one grey up (`bg3` → `bg4`), outline `lineHover`. Rows, icon buttons, chips, ghost buttons: `hoverTint`, text to `text`. Filled accent: `accentHover`. After 500 ms an icon button shows its tooltip. |
| Pressed | One more step: `bg5`, `pressTint`, `accentPressed`, `badPressed`. No movement, no scale. |
| Keyboard focus | The outline turns `accent` and a 2 px `focusRing` goes around it. Filled controls and the switch keep a 1 px gap of the background inside the ring. Rows that touch each other draw the ring inside. It shows only when focus came from the keyboard, except text fields, which always show it. The composer shows focus as an `accentLine` outline with no ring. |
| Selected, on | A row: `selectTint` and a 2 px accent bar at its left edge. A tab: a 2 px accent bar (on top of pane tabs and the Chat ⇄ Code tabs, under page tabs). A toggled icon button or an open chip: `selectTint`. Switch: accent track, white knob. |
| Disabled | Text `textFaint`, outline `line`, fill sinks to `bg2` (a field: `bg1`); no hover. Switch, checkbox, radio: 45 % opacity. A setting that doesn't apply right now stays in its place, faint, and says why. |
| Loading | A 12 px spinner takes the icon's place, the label says what is happening ("Checking"), clicks do nothing. A filled button stays in its pressed colour. |
| Error | The outline turns `bad`, and the reason is written under the control in `bad` with an icon: what is wrong and what would be right ("A port is a number from 1 to 65535."). Red alone is never the message. |

## 6. Components

Sizes are in pixels at `Theme.zoom` 1. Each is drawn with all its states on the sheet named.

### Buttons, chips and friends (`components/buttons.png`)

- **Push button**: 24 high (22, 28), radius 5, 10 px side padding (8, 12), 12 px label, icon 13 in
  `textDim`. *Default*: `bg3` with a `lineStrong` outline. *Primary*: `accent`, label 600 in
  `textOnAccent`; one per place. *Danger*: `bad`; only for what can't be undone. *Ghost*: no outline
  until hovered, label `textDim`. A key hint can sit after the label ("Allow Y").
- **Icon button**: 24 square (22 in headers and rows, 28 on the rail), radius 5, icon 14 (16 on the
  rail) in `textMuted` → `text` on hover. Every one has a tooltip and an accessible name.
- **Chip** (the composer's controls): 24 high, outline only. A menu chip is "label + value + chevron"
  ("Think High ▾") and holds the select tint while its menu is open; a switch chip has a 5 px light
  that is accent when on ("● Memory").
- **Segmented control**: 22 high (24), 2–4 choices, the current one on `bg4`.
- **Window buttons**: 46 wide, as tall as the title bar, flush with the corner; 10 px glyphs with 1 px
  lines. Hover `hoverTint`; close turns `closeHover` with a white cross. Minimise, maximise, close, in
  that order, on the right, on both systems.
- **Start and Stop** (the model): Start is a small accent button, "▷ Start", and shrinks to "▷" when the
  model's name needs the room; Stop is a quiet square with a grey block that turns red on hover.
- **Key hint** 16 high on `bg4`, **tag** 15 high in small caps on a soft tint, **count pill** rounded.

### Inputs (`components/inputs.png`)

- **Text field**: 24 high (28), on `inset`, radius 5, 12 px text, placeholder `textMuted`, accent caret.
  Numbers, paths and commands are typed in the mono face.
- **Text area**: the same on radius 6, 12 / 19 mono or 13 / 20 Inter.
- **Dropdown**: looks like a default button with a chevron at its right edge; opens a menu.
- **Switch** 26 × 14, takes effect at once. **Checkbox** 14, radius 3, can be "mixed". **Radio** 14.
- **Slider**: a 2 px track, a 4 × 12 white handle, always beside a number field that can be typed in.
- **Composer**: radius 8 on `bg2`; the text (14 / 22) over one row of controls: attach, chips, then
  Send at the right. Send is the primary button with ↵, disabled until there is something to send;
  while a reply or task runs it becomes **Stop** (a default button with a red block and "Esc"). With
  the model stopped it sinks to `bg1` and its placeholder says why.
- **Rename in place**: F2 or a double click turns the row's name into a field with the focus ring;
  Enter keeps it, Esc puts the old name back.

### Menus and overlays (`components/overlays.png`)

- **Menu**: `bg2`, radius 8, 4 px padding, popup shadow; rows 26 high with radius 5, 13 px text; the
  row under the pointer or the arrow keys has the select tint; a tick marks the current choice; a key
  hint sits at the right; a destructive row is red and last, after a separator. A row may have a
  second line that explains it (the approval modes).
- **Tooltip**: `bg4`, 24 high, 12 px, 500 ms after the pointer rests; names the action and its key.
- **Dialog**: 440–540 wide, `bg2`, radius 8, dialog shadow, over a `scrim`. A 40 px header (title 600,
  close at the right), the body in `textDim`, then the buttons at the right with the main one last.
  When the main action destroys something, focus starts on the safe button ("Keep it").
- **Toast**: `bg3`, radius 8, 36 high, popup shadow; bottom centre, above the composer, 4 s, at most
  one action ("Undo"). Never the only place an error is said.
- **Banner** (under a pane's header): one line in amber or red about the whole pane.
- **Popover**: a small panel hanging from the control that opened it (the rules under the shield).
- **Command palette**: 560 wide, from the title bar's field or Ctrl+K. Type to search chats (matching
  words are marked) and to run commands; arrows move, Enter opens, Esc closes.

### Lists, tabs, meters (`components/lists.png`)

- **Sidebar row**: 28 high, 13 px in `textDim`, the time at the right in mono; a row whose task waits
  for you has an amber dot, a working one an accent dot.
- **Tabs**: the Chat ⇄ Code tabs and pane tabs carry a 2 px accent bar on top and sit on `bg0` with the
  current one on the canvas colour; page tabs (Installed / On this machine / Catalog) are underlined.
- **File row** (Review): state letter (M amber, A green, D red), folder in `textMuted`, name in `text`,
  the counts, then Reject and Accept; once answered the row dims and says so. A file the user may
  have changed from the terminal has a "terminal" tag.
- **Setting row**: 44 high at least; label 13 px, one line of description in `textMuted`, the control at
  the right.
- **Meter**: cells, not a smooth bar (12 for RAM and video memory, 10 for context, more where a
  Settings page gives it the width), always beside its number. Grey while fine. Amber when it is
  getting tight: RAM from 85 %, context from 80 %. Red when it is about to fail: RAM and context from
  95 %, video memory from 96 %. Video memory has no amber: a loaded model fills most of the card.
- **Progress**: a 4 px bar with its number; an unknown wait is a piece sliding along the bar, or a
  spinner with words.
- **Scrollbar**: 6 px, over the content, only while scrolling or under the pointer. **Splitter**: the
  1 px line between panes; under the pointer it becomes a 3 px accent line.
- **Status bar**: 24 high on `bg0`, 11 px mono: at the left the model and server, at the right what is
  happening ("generating 71 tok/s", "thinking 4 s", then "last reply 74 tok/s") and the state of
  Think, memory, and on the Code screen the branch, the mode and the agent ("agent stopped" in red).

### Messages (`components/messages.png`)

- **Message**: no bubbles. A 22 px avatar (you: grey; the model: `accentSoft` with a spark), then the
  head: who (600), the time in mono, and for a reply "Thought 6 s" (click to read it), the speed, and
  on hover Copy, Remember this, Try again. A hairline parts two messages; 13 px above and below.
- **Prose**: 14 / 22 in `textProse`, strong words in `text`, links accent and underlined, inline code
  12 px mono on `bg3`, lists with faint markers, tables with a caps header row.
- **While it answers**: "Thinking 4 s" with a breathing dot, then the text with the accent caret at its
  end. Nothing fades or types itself out.
- **Code block**: radius 6 on `inset`; a 28 px header on `bg2` with the language in caps, then Wrap and
  Copy (Copy answers "Copied" in green for 1.5 s); line numbers in `textFaint`.
- **Artifact row**: 38 high, radius 6: icon, title, kind and version, then Open and Code. The one that
  is open in the pane has an `accentLine` outline and a 3 px accent bar; an older version is flat.
  While it is written: "app · writing · 41 lines", a spinner, and a thin bar on its bottom edge.
- **Pictures and files**: pictures are 120 high thumbnails above the message; files are chips with
  name and size; in the composer they are 48 px chips with a cross.
- **Errors**: a red-outlined row under what failed, with what happened, why, and the way out as a
  button ("The model didn't start. … Open the log · Start again").
- **The agent's steps** (Code): one 25 px row per tool call beside a thin rail: the verb in small caps
  (READ, EDIT, RUN, ASK), what, and the result at the right (+12 −6, exit 0, 3.4 s). A failed step is
  red; the plan is a checklist under the steps. The turn ends with one line: what was done, in how long.

### Approvals and cards (`components/gates.png`)

- **Approval**: docked above the composer, radius 8 on `bg2`, an amber outline and a 3 px amber bar, the
  dock shadow. A 28 px header says "APPROVAL NEEDED" and what kind; the body shows exactly what will
  run (the command in mono, or a small diff); then **Allow** (Y, primary), **Always allow** (A) and
  **Deny** (N), 28 high, with one line at the right saying what Always allow would cover.
- **What asks in every mode** (sudo, git push, deletes outside the project, LLM Panel's own folder):
  the same card with its reason in amber and no Always allow.
- **A question** (Plan mode): the same frame in accent. One button per option, numbered 1–9, and the
  composer says "Or type your own answer".
- **A plan**: the plan as a document, then "Build in" Ask / Review / Turbo (1–3), **Keep planning** (N)
  and **Build it** (Y, primary).
- **A project's own MCP servers**: an amber card listing each server and the command it runs, with
  **Allow it** and **Don't allow**.
- After the answer the card leaves and a step row stays in the transcript ("ASK … you: Take none and
  return false"), so the record is complete.
- Rejecting a file that may hold the user's own work asks first, in a dialog whose focus is on
  **Keep it**.

### The window (`components/chrome.png`)

- **Window**: our own title bar, a 1 px `windowBorder` (none when maximised), square corners, a 6 px
  invisible resize band. Smallest size 760 × 520.
- **Title bar**: 36 high on `bg0`: the mark and "LLM Panel", the search-and-commands field in the
  middle (400 wide), the window buttons at the right. An inactive window dims the mark, the name and
  the buttons.
- **Sidebar**: 252 wide on `bg0`: the Chat ⇄ Code tabs, New chat (or the project and New session), the
  list in groups with caps headers, the model card, and a foot row with Settings, Tools (the buttons
  that start OpenCode and the like) and the server's log. It folds to a 44 px rail of icons (Ctrl+B,
  or by itself under 1,000 px of width).
- **Model card**: status dot, the model's name (a menu when there are several profiles), Start or Stop
  beside it; under it the state in caps and the context size (a menu); then RAM and video memory as
  meters. The name has priority over the Start button's label.
- **Pane header**: 36 high: the title (600; it is cut with "…" before it can touch what follows), then
  at the right the context meter and the pane's icon buttons. In a narrow pane the meter shows only
  the amount used ("18.4K").
- **Docked pane** (an artifact; on the Code screen Changes or Review, and the Terminal): 620 wide,
  resizable, with its own tab strip and a 36 px tool row. In a narrow window it takes half of the room
  but never less than 380.

## 7. Screens

All 43 are on `screens/overview.png`. 1440 × 900 unless said.

| File | What it shows |
|---|---|
| `chat` | a finished reply with code blocks, its artifact open in the docked pane |
| `chat-empty` | a new chat: the big line, the model's state, four starters |
| `chat-thinking`, `chat-streaming` | the model thinking; the reply and an artifact being written |
| `chat-versions` | an older version of an artifact, with the way back to the latest |
| `chat-artifact-notices` | the artifact's page asks to open a link; a load it may not make was refused |
| `chat-attachments` | pictures and files in a message and in the composer |
| `chat-remember` | the Remember this dialog |
| `chat-think` | the Think menu over its chip |
| `chat-palette` | the command palette with a search |
| `chat-compare` | two models side by side, one composer |
| `chat-error` | a reply cut off, and a model that didn't start |
| `code-empty`, `code-install` | no project yet; the coding agent not installed yet |
| `code-mcp` | a new session in a project that has its own MCP servers |
| `code-ask` | Ask: the approval for a command, the changes so far in the pane |
| `code-mode-menu` | the four modes, explained |
| `code-review`, `code-review-reject` | Review: the changed files and a diff; rejecting your own work |
| `code-turbo`, `code-turbo-asks` | Turbo at work with the terminal open; what still asks |
| `code-plan-question`, `code-plan` | Plan: the agent's question; its plan with Build it |
| `code-error` | the loop guard's stop, and the agent stopped |
| `mcp`, `mcp-machine`, `mcp-catalog` | the MCP page's three tabs |
| `mcp-install`, `mcp-edit`, `mcp-paste` | installing from the catalog, the editor, Paste JSON |
| `settings-general`, `-chat`, `-model`, `-code`, `-memory`, `-shortcuts`, `-about` | Settings, a page in the main area |
| `setup`, `setup-progress`, `setup-error`, `setup-nogpu`, `setup-done` | first run |
| `window-narrow` | 1000 × 700: the sidebar as a rail, the pane at half |

Choices made in these screens that the egui app doesn't have, for the owner to accept or drop:

- **Settings is a page**, not a dialog, with sections General, Chat, Model, Code agent, MCP servers,
  Memory, Shortcuts, About. The MCP page is its "MCP servers" section.
- **Search and commands share one field** in the title bar (Ctrl+K). Today Ctrl+K searches chats only.
- **A status bar**, which today's app doesn't have: the server, the speed, and the state of Think,
  memory and the mode.
- **The approval is docked above the composer** instead of sitting in the transcript; the transcript
  keeps a one-line record.
- **Starters** on the empty chat only put words in the composer. Leave them out if unwanted.
- **Text size** is four steps (Small, Default, Large, Larger) in place of today's slider from 12 to
  19 px; it scales text, rows and spacing together.
- **Ctrl+\\** shows and hides the artifact pane: the only new shortcut. Every other key on
  `settings-shortcuts` is one the app already has.

## 8. Words

- Sentence case everywhere ("Open the log", not "Open The Log"). Small caps only for the mono labels.
- A button says what it does, with a verb: "Start again", "Add 2 servers", "Reject anyway".
- An error says what happened, why if known, and what to do next. It never says only "Error".
- Numbers carry their unit, with a space: "13.5 GB", "74 tok/s", "41 %". Times are 24-hour.
- The app speaks about itself as "LLM Panel" and about the model by its name.

## 9. Building it in Qt

The kit in [`LlmPanel/`](LlmPanel) is written for the foundation on `claude/qt-foundation`: the same
module name, `QtQuick.Controls.Basic`, the same conventions, formatted with `qmlformat`.

**Theme.** `LlmPanel/Theme.qml` replaces `qt/qml/Theme.qml`. Every name the foundation's file has is
still there (a script compared the two: none is missing), so its QML keeps compiling:

| Foundation's name | Now | Note |
|---|---|---|
| `bg`, `sidebar`, `titleBar`, `surface` | `bg1`, `bg0`, `bg0`, `bg2` | |
| `hover`, `selected` | `bg3`, `bg4` | solid stand-ins; new code uses `hoverTint`, `selectTint` |
| `border`, `windowBorder` | `line`; `windowBorder` keeps its name | controls use `lineStrong` |
| `userBubble`, `codeBg`, `inlineCode` | `bg2`, `inset`, `text` | no bubble in Graphite; inline code sits on `bg3` |
| `accent`, `accentDim`, `accentSoft`, `textOnAccent`, `danger` | same names; `danger` = `bad` | |
| `fontSize` | 13 (was 14) | it is the interface's size now; messages use `fontSizeProse` (14) |
| `monoFamily`, `monoSize` | Adwaita Mono, 12 | |
| `radius` | 6 (was 8) | containers use `radiusLg` (8), controls `radiusSm` (5) |
| `titleBarHeight`, `sidebarWidth`, `contentWidth`, `pagePadding`, `messageGap` | 36, 252, 800, 20, 13 | |

`Theme.zoom` scales every size together; it is what Settings › General › Text size sets: 0.9, 1, 1.1
or 1.25 for its four steps. Change values in `tokens.toml` and run `python3 design/src/tokens.py`;
don't edit `Theme.qml` by hand.

**Kit files** (each loads and is drawn in `gallery.png`):

| File | What it is |
|---|---|
| `Theme.qml`, `Icons.qml` | the two singletons (generated) |
| `Icon.qml` | an icon by name, any colour and size, drawn with `QtQuick.Shapes` |
| `PushButton`, `IconButton`, `Chip`, `Segmented` | the buttons |
| `Field`, `Toggle`, `Check`, `Radio` | the inputs |
| `Floating` | the surface of a menu, popover, toast, dialog or approval, with the right shadow |
| `MenuRow`, `ListRow`, `Tip`, `Kbd`, `Tag`, `StatusDot`, `Meter`, `Spinner`, `FocusRing`, `Mark` | small parts |
| `WindowButton.qml`, `TitleBar.qml` | replace the foundation's files of the same name (same properties) |
| `Composer.qml`, `BlockFrame.qml`, `UserBlock.qml` | replace the foundation's (same properties and signals, a few more) |

**What changes in the foundation's other files:**

- `Main.qml`: the 1 px line under the title bar goes (the title bar draws it). `setLook`: `text` →
  `Theme.textProse`, `codeBg` → `Theme.bg3` (inline code), plus the prose line height. The palette,
  which only stock controls read: `button` → `Theme.bg3`, `mid` → `Theme.lineStrong`,
  `placeholderText` → `Theme.textMuted`, `toolTipBase` → `Theme.bg4`. `minimumHeight` 480 → 520.
- `TextBlock.qml`: `color: Theme.textProse`, `font.pixelSize: Theme.fontSizeProse`; 22 px lines come
  from the HTML the Rust side makes (`line-height: 22px` on block elements; a `TextEdit` has no line
  height of its own); emphasis as a `text`-coloured span, not `<i>`.
- `CodeBlock.qml`: radius `Theme.radius`, outline `Theme.lineStrong`, header 28 px on `bg2` with the
  language in caps (`monoSizeCaps`), Copy as an `IconButton` (icon `copy`, then `check` in `ok` for
  1.5 s), code in `monoSize` with 19 px lines.
- `ArtifactCard.qml`: the 38 px row described above instead of the 64 px card: icon by kind, title
  600, "app · v2 of 2" in mono, then Open (a ghost button) and Code (an icon button).
- `ChatList.qml`: rows are `ListRow` (28 px, selection bar), section headers are small caps in
  `textFaint`.
- `ChatView.qml`: `topMargin` and `bottomMargin` 0; the frame carries the gaps.
- `ArtifactPane.qml`: the tab strip (36), then a tool row (36): version dropdown, Preview | Code
  (`Segmented`), reload, copy, download, open outside. "This page wants to open …" becomes an amber
  banner under the tool row with Open in browser and Dismiss; `problem` becomes a red banner
  (`screens/chat-artifact-notices.png`).
- `resources.qrc`: add `fonts/AdwaitaMono-Regular.ttf` and its licence; JetBrains Mono can go.
- `messages.rs`: give a reply's first row its speed too, so the head can show it; until then
  `BlockFrame` shows the footer under the last block.
- Syntax colours: load `graphite.tmTheme` into syntect's theme set under the name `graphite`
  (`Theme.syntaxTheme`); until then the look-up falls back to `base16-ocean.dark`.

**Notes for whoever builds it:**

- Icons need no image provider: `Icon { name: "search" }`. To add one, put its Lucide SVG in
  `design/src/icons/` and run `python3 design/src/icons_qml.py`.
- Shadows are `RectangularShadow` (QtQuick.Effects) with the three `shadow…` token sets; `Floating`
  does it for you (`level: "popup" | "dialog" | "dock"`). Don't use layer effects on whole panes.
- Hover, press and focus colours animate over `durFast`; give `Behavior on color` to backgrounds only.
- Every icon-only control needs `text` (tooltip and `Accessible.name`). Tab order follows reading
  order; Esc closes the topmost overlay and gives focus back to what opened it.
- The kit uses `QtQuick.Shapes` and `QtQuick.Effects`, which the foundation doesn't import yet: the
  Windows bundle must carry those two QML modules.

**What was checked, and what was not.** `python3 design/src/qt_gallery.py` loads the whole kit in Qt
6.12 (PySide6) with no screen, fails on any QML warning (an icon name that doesn't exist is one), and
checks with a real pointer and keyboard that a button's colours under the pointer, pressed and
focused are the tokens', that a switch flips, and that both fonts are found. `qmllint` passes on
every file except for one known note on the two singletons. The foundation's `Theme.qml` and the five
files replaced here were compared by script at its commit `9f02ce1`: no name, property or signal it
has is missing. Not checked: the kit inside the real app (the foundation worktree is read-only for
this work), anything on a GPU (the gallery is drawn by Qt's software renderer, which doesn't draw
`RectangularShadow`), and Windows.

## 10. Fonts: what to bundle

No font was downloaded. Inter Regular and SemiBold are already in `assets/`. **Adwaita Mono** Regular
was copied from this machine's system fonts (SIL OFL 1.1, licence beside it in `system/fonts/`); it
replaces JetBrains Mono because at 11 and 12 px its figures are clearer and it sits closer to Inter.
It is 1.4 MB, where JetBrains Mono is 0.2 MB.

A downloaded font is not needed. The one thing worth adding later is **Inter Italic** (also OFL, also
already on this machine), for emphasis in the model's replies; until then emphasis is shown in a
brighter colour.
