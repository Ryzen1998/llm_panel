# LLM Panel design system: Graphite

The look of the Qt build of LLM Panel: dark, dense and exact, drawn with lines instead of shadows,
with one blue accent. This file is the rules. The values are in [TOKENS.md](TOKENS.md), the pictures in
[`../components/`](../components) (every component and state) and [`../screens/`](../screens) (every
screen), and the same thing in QML in the app itself, [`qt/qml/`](../../qt/qml) (section 9).

| What | Where |
|---|---|
| The values, one source | `system/tokens.toml` (Graphite, and all sizes) and `system/themes/*.toml` → `python3 src/tokens.py` → `qt/qml/Theme.qml`, `qt/src/themes.rs`, `qt/src/themes/*.tmTheme`, `TOKENS.md`, the mockups' CSS |
| Components and their states | `components/*.png`: foundations, buttons, inputs, overlays, lists, messages, gates, chrome, running, settings |
| Screens | `screens/*.png` (53), all on `screens/overview.png` |
| The QML | `qt/qml/` (module `LlmPanel`: the kit and the app's files); the kit alone is shown by `system/Gallery.qml` → `system/gallery.png`, the Running list by `system/RunningGallery.qml` → `system/running.png`, the agent's settings by `system/SettingsGallery.qml` → `system/settings.png` |
| The app beside the design | `qt/compare/*.png`, `qt/shots/*.png` (the real program's screenshots) |
| Fonts | Inter 400 and 600 and Adwaita Mono 400, in `assets/` |
| Icons | Lucide, ISC licence (`src/icons/`), as path data in `qt/qml/Icons.qml` |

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
  | `textMuted` | metadata, placeholders, descriptions, group headers | 5.8 : 1 |
  | `textFaint` | disabled text, line numbers, decoration | 3.0 : 1 |

  Nothing a person must read is below `textMuted`.
- **Accent** `accent` (`accentHover`, `accentPressed`, `textOnAccent` on it). `accentSoft` is its quiet
  fill (the model's avatar, a marked word), `accentLine` its outline (an open artifact's row, the
  focused composer), `focusRing` the keyboard ring, `selection` selected text.
- **Meaning**: `ok` done, added, running; `warn` needs you, loading, take care; `bad` failed, removed,
  destructive. Each has a `…Soft` background and a `…Line` outline.
- **Modes**: Ask `modeAsk` (neutral: the safe default), Review `modeReview` (teal), Turbo `modeTurbo`
  (amber), Plan `modePlan` (accent). The colour is on the mode's icon in the composer chip and on
  Plan's cards.
- **Code**: seven `syn…` colours on `inset`, also written out as a `.tmTheme` for syntect.
  Comments are upright and grey. The terminal has its own 16 `term…` colours from the same family.
- A one-off opacity is `Theme.tint(colour, alpha)`, never a new literal.

**The other themes.** Graphite is the default and everything above is said of it. A theme changes colours only:
sizes, type, spacing and motion are the same in all. Each has one idea, and is not a tint of another:

| Theme | | Its idea | Depth | Accent |
|---|---|---|---|---|
| Umber | dark | a room lit by one lamp: brown-black, letters like old paper | lines | brass, dark letters on it; amber leans to orange |
| Onyx | dark | true black, for OLED screens | lines on #000000 | white; colour only where it says something |
| Chalk | light | white pages in a pale grey frame | lines, a small hard shadow under what floats | cobalt |
| Vellum | light | paper and ink, for long reading: the frame is a shade deeper than the page | a raised thing is a lighter sheet | blue-black ink |
| Fog | light | light that never glares: nothing is white, the page is a cool grey | what is raised, and code, is lighter than the page | deep teal |

- Each file says why its colours are as they are. A colour it leaves out follows from another (`tokens.toml`'s
  aliases); one that follows from nothing must be there, or `tokens.py` stops.
- `contrast.py` holds every theme to: words 4.5 : 1 on each surface they stand on (code, buttons, diff lines and the
  terminal's colours too), outlines that say something and focus rings 3 : 1, and red, green and amber as far apart
  for colour-blind eyes as Graphite has them. Graphite misses four of the 3 : 1 rows (faint numbers, two focus rings, the
  focused field's line) and stays as the owner chose it. A test of the Qt app runs both scripts.
- White, black and `dark` or `light` are never assumed: a picture's backdrop, a scrim, a toggle's knob and a
  selection have tokens of their own.
- An artifact is the user's page. The frame round it and the pages LocalLM makes (a Markdown document, a diagram)
  follow the theme; a page or picture the model wrote doesn't.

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
| `monoSizeSmall` | 12 / 15 | Adwaita Mono, word spacing −2.4 | metadata: times, counts, speeds, the status bar |
| `monoSizeCaps` | 11 / 14 | Adwaita Mono, caps, tracking 0.9 | small caps labels: PINNED, READ, APPROVAL NEEDED |

Sizes are whole pixels (QML's `font.pixelSize` is an integer). Names that can be long (a chat, a
file) are cut with "…" at the end and shown whole in a tooltip; paths are cut in the middle. Numbers
that change (speed, tokens, time) are in the mono face, so they don't jiggle.

**Contrast.** Words a person needs are `textMuted` or lighter: 4.5 : 1 or better on every background it
is used on (`bg0` to `bg3`). `textFaint` is about 3 : 1: only for what is disabled, decoration (a slash,
a chevron) and line numbers.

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

- **Menu**: `bg2`, radius 8, 4 px padding, popup shadow; 440 wide at most (a longer name ends in
  "…"), always inside the window, where it scrolls if it is taller; rows 26 high with radius 5, 13 px text; the
  row under the pointer or the arrow keys has the select tint; a tick marks the current choice; a key
  hint sits at the right; a destructive row is red and last, after a separator. A row may have a
  second line that explains it (the approval modes).
- **Tooltip**: `bg4`, 24 high, 12 px, 500 ms after the pointer rests; names the action and its key.
- **Dialog**: 440–540 wide, `bg2`, radius 8, dialog shadow, over a `scrim`. A 40 px header (title 600,
  close at the right), the body in `textDim`, then the buttons at the right with the main one last.
  When the main action destroys something, focus starts on the safe button ("Keep it").
- **Toast**: `bg3`, radius 8, 36 high at least, popup shadow; bottom centre, above the composer. Good
  news stays 4 s and gives its place to the next. An error is red-outlined with a × and stays 7 s, or
  longer when it is long (3 s and 70 ms a character, 30 s at most); one about the settings file stays
  until it is closed. The time runs only while the window is in front and drawn, and stops under the
  pointer. Up to three show, one over the other: a new one never replaces an error.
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
  the right. A value to copy stands in its place in the code font, on one line (short of room, its middle goes), with a plain remark under it if it needs one.
- **Meter**: cells, not a smooth bar (12 for RAM and video memory, 10 for context, more where a
  Settings page gives it the width), always beside its number. Grey while fine. Amber when it is
  getting tight: RAM from 85 %, context from 80 %. Red when it is about to fail: RAM and context from
  95 %, video memory from 96 %. Video memory has no amber: a loaded model fills most of the card.
- **Progress**: a 4 px bar with its number; an unknown wait is a piece sliding along the bar, or a
  spinner with words.
- **Scrollbar**: 6 px, over the content, only while scrolling or under the pointer. **Splitter**: the
  1 px line between panes; under the pointer it becomes a 3 px accent line.
- **Status bar**: 24 high on `bg0`, 12 px mono, only what shows nowhere else. Left: the model and its
  state while the sidebar is a rail (else its card says it); on the Code screen the git branch, and
  "agent stopped" in red. Right: how the last reply went (red if it failed), its speed ("last reply
  74 tok/s"), a composer switch that had no room ("artifacts on"), and what the agent left running.

### Messages (`components/messages.png`)

- **Message**: no bubbles. A 22 px avatar (you: grey; the model: `accentSoft` with a spark), then the
  head: who (600), the time in mono, and for a reply "Thought 6 s" (click to read it), the speed, and
  on hover Copy, Remember this, Try again. A hairline parts two messages; 13 px above and below.
- **Prose**: 14 / 22 in `textProse`, strong words in `text`, links accent and underlined, inline code
  12 px mono on a quiet `bg3` chip, lists with quiet markers. A table has a caps header row, a hairline
  under each row and none between columns, 6 px around the words; one wider than the column
  scrolls sideways, and words are never broken.
- **Your message**: the words as typed; only a fence that closes is a code block and `words` in
  backticks are code.
- **A thought**: in the head ("Thought 6 s") when it starts the turn, else at the right of the step
  after it; a click opens its words. One with no words that took under a second isn't shown.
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
  (READ, EDIT, RUN, ASK) in a column of `verbWidth`, wide enough for CREATE, what, and the result at the right (+12 −6, exit 0, 3.4 s). A failed step is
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
  return false"), so the record is complete. Several questions in one call are one row ("… and 1 more", the
  answers joined with "·"). A plan sent back is an answer too, in the same quiet colour ("PLAN … you sent it back:
  Call it --who"); only a real failure is red.
- Rejecting a file that may hold the user's own work asks first, in a dialog whose focus is on
  **Keep it**.

### The window (`components/chrome.png`)

- **Window**: our own title bar, a 1 px `windowBorder` (none when maximised), square corners, a 6 px
  invisible resize band. Smallest size 760 × 520, times the text size (950 × 650 at the largest).
- **Title bar**: 36 high on `bg0`: the mark and "LLM Panel", the search-and-commands field in the
  middle (400 wide), the window buttons at the right. An inactive window dims the mark, the name and
  the buttons.
- **Narrow**: nothing is ever drawn over anything else. What has no room gives up, in this order, its
  hint, its word (an icon is left), itself; the title of the chat or session, the mode and every
  button that answers stay.
- **Sidebar**: 252 wide on `bg0`: the Chat ⇄ Code tabs, New chat (or the project and New session), the
  list in groups with caps headers, the model card, and a foot row with Settings, Tools (the buttons
  that start OpenCode and the like) and the server's log. It folds to a 44 px rail of icons (Ctrl+B,
  or by itself under 1,000 px of width); the rail's status dot opens the model menu, with Start and
  Stop in it.
- **Model card**: status dot, the model's name (a menu when there are several profiles), Start or Stop
  beside it; under it the state in caps and the context size (a menu); then RAM and video memory as
  meters. The name has priority over the Start button's label.
- **Pane header**: 36 high: the title (600; it is cut with "…" before it can touch what follows), then
  at the right the context meter and the pane's icon buttons. In a narrow pane the meter shows only
  the amount used ("18.4K").
- **Docked pane** (an artifact; on the Code screen Changes or Review, and the Terminal): 620 wide,
  resizable, with its own tab strip and a 36 px tool row. In a narrow window it takes half of the room
  but never less than 380.

### The Running list (`components/running.png`)

Every server and command the coding agent starts and leaves running, each with Stop beside it.
Section 7 says where it shows and why.

- **Row**: 44 high, two lines, a hairline under it. Line 1: the status, then the command in the mono
  face. Line 2, in the metadata voice (mono 11, `textMuted`): the address it listens on, then what it
  is and its project. Right: how long it has run (mono 11, `textDim`, at least 50 wide), then Stop.
  The row is not a button: only the address, Stop and the cross take the pointer and the keyboard.
  Rows stand in the order they started and keep their place, so nothing moves under the pointer.
- **Giving way**: only the command gives way, in its middle ("python3 -m http.serve…directory
  target/doc"), and a tip under it has all of it. In the narrowest pane the last words of line 2 end
  in "…". The time and Stop never move.
- **Status**: the dot. Running is green, as the model's is. After Stop: a spinner, "stopping…", no
  address, and Stop can't be pressed again. Ended: a grey dot, the row dimmed, "exited 0", and a
  cross in Stop's place that takes the row off the list. An exit code other than 0, and "failed" (it
  never started), are red. When nobody has the exit code (a process the engine found rather than
  started, a terminal closed without one) the row says "exited" alone, and isn't red.
- **Kinds**, one word on line 2: `background` (a command the agent left running), `terminal` (a
  terminal session), `process` (anything else the engine started, such as an MCP server). The amber
  tag FROM LAST TIME marks one that was still alive when LLM Panel started again after a crash.
- **Address**: in the accent colour with the external-link icon (10 px). Under the pointer it is
  underlined and a tip says "Open http://localhost:5173 in your browser"; a click opens it in the
  default browser. Two addresses show, then "+2" with the rest in a tip. Only http and https
  addresses are links.
- **Stop**: 22 high: a 7 px grey square and "Stop". Under the pointer the square turns red, as the
  model card's Stop does. One click and no question: a server is cheap to start again.
- **How long**: a running clock, one tick a second: `8s`, `12m 04s`, `2h 03m`, `3d 04h`. An ended
  row shows how long it ran, standing still. The time's tip says when it started ("Started 15:34").
- **The pane's tool row** (36 high): "6 running" (everything Stop all would stop, so a stopping one
  counts) and "1 ended"; at the right "Clear ended" (when a row has ended) and "Stop all" (when two
  or more run). One line under the last row says what the list is.
- **After a crash**: an amber note above the rows, "LLM Panel didn't shut down cleanly last time, so
  2 processes it had started are still running.", with one button, "Stop them".
- **Empty**: the icon in a 36 px tile, "Nothing is running", and two lines on what will be listed.
- **Status-bar item**: the last item at the right of the status bar, on every screen: a green dot
  and "2 running"; "· 1 failed" in red while a failure is listed; a red dot and "1 failed" when
  nothing runs any more. Not there when nothing runs and nothing failed. It takes the hover tint,
  and the selected tint while its popover is open.
- **Popover**: 440 wide, opening upward from the item, right edges together: a title row ("Running",
  the count, Stop all), the same rows (six, then it scrolls), and one line. Esc or a click outside
  closes it.
- **Quit prompt** (`QuitPrompt`; `screens/quit-*.png`, `system/quit.png`): one dialog for the whole
  window, 460 wide. What quitting would end is listed in two wells, plain rows with nothing to
  press, each under a small-caps label:
  - **"Stops when LLM Panel quits"**: a reply on its way, one to another device of the user's
    ("Reply to laptop"), the coding agent's task, its processes
    (the Running list's rows, plain: address, kind, project, time; "From last time" on a row from
    last time) and one row for its MCP servers. Four processes are named, then "and 3 more".
  - **"Can keep running"**: the local model server and the tools LLM Panel launched. Four named,
    then "and 2 more".
  - Then **Cancel**, which has the keyboard; **"Leave them and quit"**; the red **"Stop them and
    quit"**. "it" for one thing: "Leave it and quit", "Stop it and quit".
  - **With one group only**, no labels: a sentence says it instead ("2 processes are running;
    quitting stops them.", "2 programs LLM Panel started are running: stop them, or leave them
    running?"). With nothing that can keep running, **"Leave them and quit" isn't there**: it would
    do what Stop does, and a third button that changes nothing would make the user wonder what it
    keeps.
  - A task or a reply has a spinner where a process has its green dot. A list longer than the window
    allows scrolls inside the prompt, 32 px from the window's edges; the buttons stay.

### The coding agent's settings (`components/settings.png`)

The limits the coding agent (DeepSeek Harness) works within: the Limits tab of Settings › Code
agent. The values are the engine's: the tab reads them from the running agent and saves them one at
a time. Section 7 says why they are a tab, section 8 has the words, section 9 what the engine gives.

- **A setting** is a row, at least 44 high, with a hairline under it. Left: its name (13/18), and
  under it what it does (12/17, `textMuted`), which wraps. Right: its control, level with the
  middle of the words. The column is 704 wide at most.
- **Changed**: a value that isn't the default has a 5 px accent dot in the left margin (13 px
  outside the column) and, before the control, the default ("default 60 s", mono 11, `textMuted`)
  and Reset (an icon button, 22 px; its tip: "Reset to 60 s"). Reset is one click and no question.
  A row at its default shows neither. "Changed" is the value set against the default, so a value
  typed back to the default is at its default again.
- **Saving** works as on the other settings pages: there is no Save button. A switch and a choice
  apply when pressed; a number on Enter or on leaving its field, and Esc puts back what was there.
  While a change is on its way to the agent, a 12 px spinner stands before the control and the
  control shows what was asked for. A change counts from the agent's next step; nothing restarts.
- **A number**: a field 72 × 24 (wider for a long value), mono, right-aligned, with its unit
  inside: "10", "60 s", "64 KB". A click or Tab selects all of it. A count is a whole number. A
  time is whole seconds: "90" and "90 s" both do. A size takes its unit ("2 MB", "640k"); a bare
  number keeps the unit shown. 1 KB is 1000 bytes. A size is written in MB from 1 MB up when that
  takes two decimals at most, otherwise in KB.
- **A number that doesn't fit** is not sent. The field's outline turns red and a red line under
  the hint says what fits ("Whole seconds, from 1 to 600."), until the number is put right or Esc
  is pressed. A limit nobody could guess is said from the start, after the hint ("At most 600 s.").
  The limits are the engine's.
- **A choice** (the subagents' model): a dropdown at the right. Its menu, 280 wide, has "Same as
  the agent" first, a line, then every model the agent offers, with its id at the right in mono. A
  chosen model that is no longer offered stays in the menu, marked "not offered now" in amber.
- **A switch**: the kit's toggle. One that can't be turned on yet is greyed, and a line under the
  hint, in `textDim`, says what it needs ("Choose at least one model below first.").
- **The models agents may choose**: the one row whose control stands under the words, as wide as
  the column: a bordered list (radius 6), one line of 32 per model: its name, its id in mono, a
  switch at the right. While agents choose, the last model that is on can't be switched off and
  says "at least one", and the list's Reset (to none) can't be pressed. A model that is on but no
  longer offered stays in the list under the engine's id, with "not offered now" in amber, until
  it is switched off.
- **Subagents off**: at depth 0, "subagents off" stands before the depth's field, and the four
  settings that only matter with subagents are drawn at half strength. They still work.
- **When a change doesn't land**, the control goes back to the value the agent has and a red line
  under the hint says why: "The agent refused this: " and the agent's own words, or "Not saved: the
  agent couldn't be reached (…).". The row's next change takes the line away.
- **Changed elsewhere**: when a save meets settings that changed since they were read, they are
  read again, and an amber note at the top of the tab says so. Its cross closes it, and so does
  the next change.
- **The tab's other states**: reading (a spinner and one line); couldn't be read (a red note with
  what went wrong in mono, and "Try again"); read-only (a blue note, every control greyed, the
  values still shown); a part the agent isn't running (the note under that section's heading; its
  controls greyed and empty).
- **Web** has no control. One line under the heading says how pages are fetched and who searches
  (the service is picked on the General tab, "Web search").
- **Narrow**: the hint wraps; the control keeps its place and size. Where the default and Reset
  would leave the words less than 160, the default isn't written out: the dot and Reset stay, and
  Reset's tip names it.
- **Keyboard**: Tab goes down the page, in a row Reset first, then the control; a control that
  can't be used is passed. Space presses. A menu takes Up, Down, Enter and Esc. When Reset, or a
  note's cross, goes away on being pressed, the keyboard moves to the control beside it.
- **Settings' search** finds these as it finds every setting: by a setting's name, its hint, or
  its section's heading (which brings the whole section). What is found shows under its heading,
  and works as ever. A page with nothing found takes no room.

## 7. Screens

All 53 are on `screens/overview.png`. 1440 × 900 unless said.

| File | What it shows |
|---|---|
| `chat` | a finished reply with code blocks, its artifact open in the docked pane |
| `chat-empty` | a new chat: the big line, the model's state, four starters (since 2026-12-22 the composer sits under the line until the first message, then glides to the foot; at once with less motion asked for) |
| `chat-thinking`, `chat-streaming` | the model thinking; the reply and an artifact being written |
| `chat-versions` | an older version of an artifact, with the way back to the latest |
| `chat-artifact-notices` | the artifact's page asks to open a link; a load it may not make was refused |
| `chat-attachments` | pictures and files in a message and in the composer |
| `chat-remember` | the Remember this dialog |
| `chat-think` | the Think menu over its chip |
| `chat-palette` | the command palette with a search |
| `chat-compare` | two models side by side, one composer (not built in the Qt app, by the user's choice, 2026-12-21; the egui app keeps it) |
| `chat-error` | a reply cut off, and a model that didn't start |
| `code-empty`, `code-install` | no project yet; the coding agent not installed yet |
| `code-mcp` | a new session in a project that has its own MCP servers |
| `code-ask` | Ask: the approval for a command, the changes so far in the pane |
| `code-mode-menu` | the four modes, explained |
| `code-review`, `code-review-reject` | Review: the changed files and a diff; rejecting your own work |
| `code-turbo`, `code-turbo-asks` | Turbo at work with the terminal open; what still asks |
| `code-plan-question`, `code-plan` | Plan: the agent's question; its plan with Build it |
| `code-error` | the loop guard's stop, and the agent stopped |
| `code-running` | the pane's Running tab: what the agent left running, with addresses, times and Stop |
| `code-running-narrow` | 1000 × 700, after a crash: what is still running from last time |
| `chat-running` | in Chat: the status bar's "2 running" and the same list as a popover |
| `quit-both` | the quit prompt: what stops either way, and what can keep running; three choices |
| `quit-agent` | only what can't be left (the model is on another computer): no "Leave them and quit" |
| `quit-many` | many rows: four named in each group, then "and N more" |
| `quit-reply` | in Chat: a reply on its way, and the model |
| `quit-last-time` | rows from last time, after a crash, stop with the rest |
| `quit-running` | the first quit prompt, two buttons (replaced by the five above; kept for the tools that compare with it) |
| `mcp`, `mcp-machine`, `mcp-catalog` | the MCP page's three tabs |
| `mcp-install`, `mcp-edit`, `mcp-paste` | installing from the catalog, the editor, Paste JSON |
| `settings-general`, `-chat`, `-model`, `-code`, `-memory`, `-shortcuts`, `-about` | Settings, a page in the main area |
| `settings-code-limits` | 1440 × 1000: the Code agent section's second tab, the limits the agent works within |
| `setup`, `setup-progress`, `setup-error`, `setup-nogpu`, `setup-done` | first run |
| `window-narrow` | 1000 × 700: the sidebar as a rail, the pane at half |

Choices made in these screens that the egui app doesn't have, for the owner to accept or drop:

- **Settings is a page**, not a dialog, with sections General, Chat, Model, Code agent, MCP servers,
  Memory, Shortcuts, About. The MCP page is its "MCP servers" section.
- **Search and commands share one field** in the title bar (Ctrl+K). Today Ctrl+K searches chats only.
- **A status bar**, which today's app doesn't have. (The pictures still show the server, Think, memory
  and the mode in it; since 2026-12-22 it says only what shows nowhere else, see "Status bar".)
- **The approval is docked above the composer** instead of sitting in the transcript; the transcript
  keeps a one-line record.
- **Starters** on the empty chat only put words in the composer. Leave them out if unwanted.
- **Text size** is four steps (Small, Default, Large, Larger) in place of today's slider from 12 to
  19 px; it scales text, rows and spacing together.
- **Ctrl+\\** shows and hides the artifact pane: the only new shortcut. Every other key on
  `settings-shortcuts` is one the app already has.
- **A Running tab** in the Code screen's pane, a "2 running" item in the status bar and a quit prompt
  that names what quitting would stop (next).
- **Settings › Code agent has two tabs**, General and Limits: the limits the coding agent works
  within are a page of our own (below).

**What the agent left running** (`code-running`, `code-running-narrow`, `chat-running`,
`quit-running`). The Code screen is our own, on DeepSeek Harness. Every process the harness starts
and leaves running is in one list, and three places show it:

- **In the Code screen it is the pane's third tab**: Changes · Terminal · Running. The pane already
  holds what the agent did (Changes) and where the user works (Terminal); what the agent left
  running belongs beside them. There it has room for a long command and can stay open next to the
  conversation. A strip above the composer would take the transcript's height for something that is
  often empty, and the header has no room for a command. The tab is always there. Its count is green
  while something runs, and red when nothing runs and something failed.
- **The tab never opens by itself.** A step that leaves something running says so where it happened:
  a green dot and "in background" on the step (a click goes to the tab), and when the process ends
  the step says how, and after how long.
- **On every screen the status bar counts them** ("2 running") and opens the same list as a popover:
  a server keeps running while the user is in Chat.
- **Quitting asks** when something is running, and only then. The prompt names what would end and
  says which of it can be left running (the model server, the tools) and which stops either way
  (everything of the coding agent's: it ends with LLM Panel). Cancel comes first and has the keyboard.
- **The list is the whole engine's**: every project's processes, oldest first. A process stopped
  from the list leaves it; one that ended by itself stays, dimmed, until it is taken off or the
  ended ones are cleared, so a server that died is seen.

**The agent's limits** (`settings-code`, `settings-code-limits`). DeepSeek Harness has settings of
its own for how the agent works: how many tool calls run at once, how far it may hand work to
subagents and with which models, how long it waits for a command and how much of its output it
keeps. They were on the harness's own pages, which the privacy layer hides and the Qt app doesn't
show at all. So Settings › Code agent has them:

- **They are a second tab, "Limits"**, beside "General" (what the section had: the engine,
  thinking effort, memory, screenshots, the projects, the terminal). Eight more rows under those
  would push the projects off the screen, and they are a different thing: the agent's own values,
  read from it and saved to it, where General's are LLM Panel's. A section of their own in the
  Settings list would split "Code agent" in two.
- **Five headings, the engine's**: Agent loop, Subagents, Subagent models, Commands, Web, and
  under them eight settings. The engine's other two (what fetches a page, what searches) have one
  possible value each here, so Web is a line of text. Search shows only as that line's second
  sentence: there is nothing to turn on.
- **The names and sentences are the engine's**, which are plain already ("Tool calls at once",
  "Command time limit"). None of the harness's own terms (volatile, namespace, provider, plugin) is
  on the page. A value shows in the unit a person would say: seconds and KB or MB, where the engine
  stores ms and bytes.
- **The tab strip's note**, at its right end, says when a change counts: "a change applies from
  the agent's next step". Nothing restarts, so nothing asks.
- **No "Reset all"**: each of the eight rows has its Reset, and one click that undoes all of them
  would have to ask first.
- **General's Engine row** names DeepSeek Harness, where it is, and that it runs behind the privacy
  layer. Its Reinstall button is gone: the harness is installed outside LLM Panel.
- **1440 × 1000** for the Limits picture: the tab is about 880 high with one model offered. In a
  shorter window it scrolls, as every settings page does. It has no narrow picture: the column
  keeps its width at 1000 × 700. The sheet shows a row at 520 and at 400.

The Code pictures drawn before these still name jcode in the status bar; the engine's name there is
data.

## 8. Words

- Sentence case everywhere ("Open the log", not "Open The Log"). Small caps only for the mono labels.
- A button says what it does, with a verb: "Start again", "Add 2 servers", "Reject anyway".
- An error says what happened, why if known, and what to do next. It never says only "Error".
- Numbers carry their unit, with a space: "13.5 GB", "74 tok/s", "41 %". Times are 24-hour.
- The app speaks about itself as "LLM Panel" and about the model by its name.
- A running clock is the one number written short, with no space before the unit: `8s`, `12m 04s`,
  `2h 03m`, `3d 04h`. Two units at most, the smaller one always two digits, so its width holds while
  it counts.
- The Running list calls what it holds "processes" in a sentence, and says what each one is in one
  lower-case word: background, terminal, process. Its states are "stopping…", "exited 1" ("exited"
  alone when the code isn't known), "failed" and "stopped". "2 running" counts everything quitting
  would stop.
- Its sentences:
  - quitting: the labels "Stops when LLM Panel quits" and "Can keep running"; with one group, "2
    processes are running; quitting stops them." (one: "1 process is running; quitting stops it."),
    "The coding agent is in the middle of a task; quitting stops it.", "A reply is on its way:
    quitting stops it and keeps what has come so far.", or "2 programs LLM Panel started are
    running: stop them, or leave them running?"; rows: "Reply in “Pomodoro timer for deep work”"
    with "being written · what has come so far is kept", the task's title with "task in progress ·
    tollbooth", "2 MCP servers" with their names; buttons "Cancel", "Leave them and quit", "Stop them
    and quit" ("it" for one; "Quit" when nothing is left by the time it opens);
  - after a crash: "LLM Panel didn't shut down cleanly last time, so 2 processes it had started are
    still running.", with "Stop them";
  - under the list: "Started by the coding agent, in this project or another. They keep running while
    you're in Chat; quitting LLM Panel stops them." (the popover: "They keep running while you're in
    Chat. Quitting LLM Panel stops them.");
  - empty: "Nothing is running", then "Servers and commands the agent starts in the background are
    listed here, with their address, how long they have run and a Stop button.";
  - tips: "Open http://localhost:5173 in your browser", "Started 15:34" (with the day when it wasn't
    today: "Started 20 Dec, 15:34"), "Take off the list".
- The agent's limits use the engine's names and sentences as they come. Two sentences are asked
  for differently (marked *; section 9):
  - Agent loop. "Tool calls at once": "How many of one step's tool calls may run at the same time,
    among those that are safe to run together (reading, searching, fetching)."
  - Subagents. "Subagent depth": "How many levels of subagents an agent may start. 0 turns
    subagents off; 1 lets only the main agent start them." "Subagents at once": "How many subagents
    may run at the same time under one main agent, all levels together. Starting one more is
    refused until one ends."
  - Subagent models. "Subagents' model": "The model a subagent gets when the agent doesn't choose
    one." * (The engine's goes on: "None: the same model as the agent that started it." The menu's
    first line, "Same as the agent", says that.) "Agents choose subagents' models": "Lets an agent
    choose a model for each subagent it starts, from the models below." "Models agents may choose":
    "The models an agent may give a subagent while the switch above is on. At least one."
  - Commands. "Command time limit": "How long a command may run before the agent stops waiting for
    it. The command isn't stopped: it moves to the background, where it shows in the Running
    list." * (The engine's ends "in the list of running processes".) "Output kept per stream":
    "How much of a command's output, and of its errors, is kept in memory. The rest goes to a
    temporary file, not lost."
  - Web, the page's own line: "Web pages are fetched directly from this computer. Web searches go
    through LocalLM, to the service set up under General."
- On that tab a number carries its unit in its field: "60 s", "64 KB", "2 MB"; a count has none.
  The page never shows ms or bytes.
- After "default" comes the value as its control writes it: "default 60 s", "default off",
  "default same as the agent", "default none".
- What a number that doesn't fit is told: "Whole seconds, from 1 to 600." · "Whole seconds, 2 or
  more." · "A size, like 64 KB or 2 MB." · "At most 1 MB." · "A whole number from 1 to 32." · "A
  whole number, 1 or more." · "A whole number." · "A whole number up to 32." And after a hint, for
  a limit nobody could guess: "At most 600 s."
- What a row says: "Choose at least one model below first." · "subagents off" · "at least one" ·
  "not offered now" · "The agent refused this: " and the agent's words · "Not saved: the agent
  couldn't be reached (…)." · "The agent has no models to offer now."
- What the tab says: "a change applies from the agent's next step" · "Reading the agent's
  settings…" · "The agent's settings couldn't be read.", with what went wrong and "Try again" ·
  "The agent's profile is read-only, so these can't be changed here." · "The agent isn't running
  this part, so these can't be changed." · "These settings changed elsewhere, so they were read
  again. Your last change wasn't saved: make it again if you still want it."

## 9. How it is built in Qt

Graphite is in the Qt app (`qt/`, the program `llm-panel-qt`). The kit that Step 2 kept in
`design/system/LlmPanel/` now lives in the app's own QML module: `qt/qml/`, module `LlmPanel`,
`QtQuick.Controls.Basic`, every file formatted with `qmlformat`.

**Where things are**

| What | Where | Note |
|---|---|---|
| Every value | `qt/qml/Theme.qml` | generated: change `design/system/tokens.toml` or `themes/*.toml`, run `python3 design/src/tokens.py` |
| Icons | `qt/qml/Icons.qml` | generated by `python3 design/src/icons_qml.py` from `design/src/icons/*.svg` |
| The colours for the Rust side | `qt/src/themes.rs`, `qt/src/themes/*.tmTheme` | generated by `tokens.py`; code (`markdown.rs`), the terminal and the artifact pages take the theme in use from `qt/src/theme.rs` |
| Fonts | `assets/`, listed in `qt/resources.qrc` | Inter Regular and SemiBold, Adwaita Mono Regular; `qt/cpp/app.cpp` loads them |
| The QML files | `qt/qml/*.qml` | each is named in `qt/build.rs`: a new file goes into that list (a singleton into the first one) |
| The look of a reply's text | `qt/qml/Prose.qml` | style sheets and stopgaps around the HTML the Rust side makes (list below) |

`Theme.zoom` scales every size together; it is what Settings › General › Text size will set: 0.9, 1,
1.1 or 1.25. Don't edit `Theme.qml` or `Icons.qml` by hand.

**The files**

| Files | What they are |
|---|---|
| `Theme`, `Icons`, `Prose` | the three singletons; `Theme.apply(name)` changes every colour at once |
| `ThemePicker`, `ThemeCard` | Settings › General: a row of small windows, each drawn in its own theme's colours; one Tab stop, arrows move and pick |
| `Icon` | an icon by name, any colour and size, drawn with `QtQuick.Shapes` |
| `PushButton`, `IconButton`, `Chip`, `Segmented` | the buttons |
| `Field`, `Toggle`, `Check`, `Radio` | the inputs |
| `Floating` | the surface of a menu, popover, toast, dialog or approval, with the right shadow |
| `MenuRow`, `ListRow`, `Tip`, `Kbd`, `Tag`, `StatusDot`, `Meter`, `Spinner`, `FocusRing`, `Mark`, `Scroller` | small parts |
| `Main`, `TitleBar`, `WindowButton`, `ResizeEdges` | the window: frame, title bar with the search field, the edges that resize |
| `Sidebar`, `SidebarTabs`, `ChatList`, `ModelCard` | the sidebar (252 px, or a 44 px rail), Chat ⇄ Code, the chats, the model |
| `StatusBar`, `Toast` | the line at the bottom, and the messages over the composer |
| `CompactingRow` | the row at a transcript's foot while its older messages are summed up (Chat, Code) |
| `ChatHeader`, `ChatView`, `EmptyChat` | a chat's bar, its messages, and a new chat's starters |
| `BlockFrame`, `UserBlock`, `TextBlock`, `CodeBlock`, `ArtifactCard` | a message's parts (one list row each, as the foundation built them) |
| `MessageBody`, `ProseText`, `CodeBox` | a whole message's words: text (with its tables and code chips) and code blocks, for the Code transcript, plans and summaries; the chat's blocks use the last two |
| `PageZoom` | an artifact page's size: − 87 % + , all of it, save as a picture; floats in the page's lower right corner |
| `PickButton` | a small button with the version picked on it, opening a menu: "v1 of 2 ⌄" |
| `DiffLine`, `CodeCompare` | one line of a diff; a diff of any length, as a list with the keyboard (`CodeDiff` stacks the same lines) |
| `Avatar`, `ThoughtPill`, `ThoughtText` | who speaks, "Thought 6 s", and the thought opened |
| `Composer` | the input with its chips, Send and Stop |
| `ArtifactPane` | the artifact beside the chat (only in a build with Qt WebEngine) |
| `RunningWatch`, `RunningRow`, `RunningList`, `RunningStop`, `CountPill` | the Running list's parts: its counts and clock, a row, the rows, Stop, a count on a tab |
| `RunningPane`, `RunningChip`, `RunningPopover` | where the list shows: the Code pane's tab, the status bar's item, its popover |
| `QuitPrompt` | the quit prompt, the window's only one: what stops either way, what can keep running, three choices (below) |
| `AgentSettings` | the coding agent's settings: the Limits tab of Settings › Code agent |
| `AgentSettingRow`, `AgentSettingNumber`, `AgentSettingChoice`, `AgentSettingModels`, `AgentSettingWords` | its parts: one setting's frame, a number with its unit, a dropdown, the list of models, how a value is written and read |
| `TestSteps` | the test hooks of `--steps` (the foundation's, with a few more steps) |

The backend's interface is as the foundation left it: no property, signal or invokable was added,
changed or removed. On the Rust side only two things changed: `qt/build.rs` names the new files, and
`markdown.rs` loads the code colours (`themes/*.tmTheme`) beside syntect's own themes.

**Text.** `cpp/app.cpp` asks for the system's own text rendering (FreeType on Linux, DirectWrite on
Windows) in greyscale: Qt Quick's default is softer at 11 to 14 px and colours the glyphs' edges.
Small mono text (times, counts, the status bar) has `font.wordSpacing: Theme.monoWordSpacing`.

**Stand-ins.** Every value the window showed that the backend didn't give yet was a read-only
property of the singleton `qt/qml/Placeholders.qml`, and nowhere else. The Chat port replaced each
with the real value and deleted the name:

> **Status (2026-12-22, parity with the egui app):** nothing is stood in for any more, no control
> shows the "not wired up" toast, and `Placeholders.qml` is deleted. What follows is the record.

> **Status (2026-12-21, the Chat port's Part B):** all of these are wired to `Backend` now, and the
> names are gone; `Placeholders.qml` keeps only `engine` ("Basalt 0.8.0": nothing reports the
> server's engine yet) and `todo(what)`. The table stays as the record of what was stood in for.

| Name, type | What it stands for | Value now | Where it is shown |
|---|---|---|---|
| `modelName`, string | the model's name | "Qwen4 35B Unbound" | the model card (`Sidebar` → `ModelCard`), the new chat's line (`Main` → `EmptyChat`) |
| `modelShort`, string | its short name | "Qwen4" | over each reply (`BlockFrame.who`), the composer's "Message Qwen4" (`Main`) |
| `modelId`, string | the id the server serves it as | "qwen4-unbound" | the status bar (`Main` → `StatusBar`) |
| `serverState`, string: `ready`, `loading`, `stopped` or `failed` | the model server's state | "ready" | the model card's dot and line, the rail's dot (`Sidebar`), the status bar's dot (`Main`) |
| `serverAddress`, string | the server's host and port | "127.0.0.1:8080" | the status bar |
| `engine`, string | the engine and its version | "Basalt 0.8.0" | the status bar |
| `contextSize`, string | the context window as it is written | "256K" | the model card, the meter in the chat's bar, the new chat's line |
| `contextTokens`, int | the context window in tokens | 262144 | the meter in the chat's bar (its full length) |
| `chatTokens`, int | the open chat's size in tokens | 5700 | the meter in the chat's bar (0 in a new chat) |
| `ramUsed`, `ramTotal`, real, GB | memory in use, and the machine's | 13.5, 31.1 | the model card's RAM meter |
| `vramUsed`, `vramTotal`, real, GB | GPU memory in use, and the card's | 14.9, 15.9 | the model card's VRAM meter |
| `thinkLevel`, string: Off, Low, High or Max | Chat's Think level | "High" | the composer's Think chip, the status bar |
| `memory`, bool | the memory switch | true | the composer's Memory chip, the status bar |
| `artifacts`, bool | the artifacts switch | true | the composer's Artifacts chip |
| `lastSpeed`, string | the last reply's speed, as it is written | "74 tok/s" | the status bar, when no reply is running |
| `liveSpeed`, string | the running reply's speed | "71 tok/s" | the status bar, while a reply is written |

`Placeholders` also has the signal `notWired(what)` and `todo(what)`, which is not data: it is how a
control that isn't wired says so (below).

Nothing else in `qt/qml` invents data. What the backend has no role for is left out, not faked: a
message's time, "Thought 6 s", pinned chats and folders, a chat's time in the list, an artifact's
versions.

**Drawn but not wired.** Each of these shows the toast "…: not wired up in this build yet."
(`Placeholders.todo`), so nothing looks as if it worked:

> **Status (Part B):** wired now: the search-and-commands field (Ctrl+K), search in this chat, the
> "…" menu, a reply's Copy, Remember this and Try again, the paperclip, the Think chip and its menu,
> the Memory and Artifacts switches, a new chat, a message held during a reply, Ctrl+V with a
> picture or files. Still the toast: the Code tab and Ctrl+2, the model's Start/Stop, its profile
> and context menus, Settings, Tools, the server's log, and the pane's Save as… and Open in the
> browser.
>
> **Status (Part C):** wired now: the model's Start/Stop, its profile and context menus, the
> engine's name, Settings (its Code agent and MCP servers pages were stand-ins then; both are wired since), Tools (a menu in
> the kit's style: the design has no picture of it), the server's log (the kit's dialog: no picture
> either), and a quit prompt for what LLM Panel started (egui's three choices, drawn as
> `quit-running`; the Running list's own prompt comes with the Code screen). Still the toast: the
> Code tab and Ctrl+2, the setup wizard, the MCP page, comparing two models, and the pane's Save as…
> and Open in the browser.
>
> **Status (artifact apps, phase 2):** wired now: the pane's Install as app / Open app / Update app,
> the install dialog, the update offer under an artifact's latest row (Update, Undo), Settings › Apps
> (Open, Update, the Internet switch, the "…" menu, Remove), and an installed app's own window
> (`llm-panel-qt --app <id>`, `AppMain`: its title bar, menu, About, the Internet switch, the banners,
> Remove). The pane's link and refused-load rows are `ArtifactBanner`s too (small fixes), as in an
> app's window: an address wraps rather than being cut, and what the page reported is shown escaped.
>
> **Status (MCP page and setup wizard):** wired now: Settings › MCP servers (the three tabs,
> Check, the editor, Paste JSON, Install from the catalog, the project's own servers and their
> answers) and the setup wizard (at the first run and from Settings › Setup wizard…, every state
> drawn: start, progress, error, no GPU, done). Still the toast then: the Code tab and Ctrl+2,
> comparing two models, and the pane's Save as… and Open in the browser.
>
> **Status (Code screen, and the small fixes after it):** wired now: the Code tab and Ctrl+2 (the
> Code screen on DeepSeek Harness), and Ctrl+K's "MCP servers", which opens Settings › MCP servers.
> Still the toast: comparing two models (the sidebar and Ctrl+K), and the pane's Save as… and Open
> in the browser.
>
> **Status (parity, 2026-12-22):** wired now: the pane's Save as… and Open in the browser. Comparing two
> models is not built, by the user's choice. New without a picture of their own, made from the kit's
> parts: a temporary chat (its mark in the chat's bar, Save, the new-chat lines), a chat's instructions
> and presets, the context meter's menu (Compact), a message's edit line in the composer, Get a reply,
> a picture or a file in full (`PictureView`, `TextView`), the compaction summary, a folder's menu.

The list as Part A drew it (each status above says what has left it since):

- title bar and rail: the search-and-commands field (Ctrl+K);
- sidebar: the Code tab, the model's Start/Stop, its profile menu and context menu, Settings, Tools,
  the server's log;
- a chat's bar: search in this chat, the "…" menu;
- a reply: Copy the whole reply, Remember this, Try again;
- composer: the paperclip, the Think chip, the Memory and Artifacts switches;
- artifact pane: Save as…, Open in the browser.

In Part A, Ctrl+2 (go to Code) showed the same toast. Sending from a new chat said "A new chat can't be sent from
this build yet: open a saved chat." (the backend had no call that made a chat), and two things were
not there at all: a message typed during a reply going by itself when it ends, and Ctrl+V with a
picture or files. Part B added all three.

**Stopgaps in QML, and the change on the Rust side that removes each.** (Part B removed the footer
stopgap and the speed under the last block: speed, stopped and error are roles, and the speed is in
the head. The others stand.) The Rust side (`qt/src/`,
`engine/`) and the artifact pages were not this work's to change, so where the design needs other
HTML or data than they give, QML works around it for now:

| Stopgap | Where | Goes when |
|---|---|---|
| The pane's code is recoloured and its font swapped | `Prose.paneCode` | `Backend::highlight` uses the look QML set (it uses the default look: base16-ocean colours, JetBrains Mono); then JetBrains Mono can leave `resources.qrc` |
| A table's tags are rewritten (caps head, no grid) and its lines are laid over the text | `Prose.table`, `Prose.rowEnds`, `TextBlock` | `markdown.rs` writes a table without `border`, with the head's cells in caps; Qt Quick still draws no line on one side of a cell, so the lines stay in QML |
| Every list item's words are wrapped in a span | `Prose.list` | `markdown.rs` gives an item's words the text colour itself (Qt paints the marker in the item's colour) |
| A heading's size and line are set by a style sheet | `Prose.sheet` | `markdown.rs` stops writing `font-size` on headings, or takes the sizes from the look (Qt offers 21, 17 and 14 px here) |
| The footer string is taken apart ("68.4 tok/s · Stopped · error") | `Prose.footer` | `MessageModel` gives speed, stopped and error as roles of their own |
| The speed sits under a reply's last block | `BlockFrame` | the reply's first row carries its speed too (the design shows it in the head) |

Other changes for the Rust side, listed, not made:

- `MessageModel`: a message's time and thinking time; `ChatListModel`: a chat's time, pinned,
  folders; a call that makes a new chat, and a draft per chat (today the composer keeps its text
  when another chat is opened).
- Model and server state, RAM and VRAM, the context size, the speeds (the stand-ins above).
- Artifacts: versions ("v2 of 2" on the row and a menu in the pane); the code of an artifact that is
  still being written, for the pane.
- The artifact pages still have the old viewer's Lilac & Rose look (`qt/src/pages.rs`,
  `qt/src/assets.rs`, `qt/src/artifacts.rs`): the table below says what to change.
- A task list's item shows a bullet and then a box character: `markdown.rs` should leave the bullet
  out.
- The composer's lines are 17 px apart (the font's own), the design's 22: a `TextArea` has no line
  height of its own, so only the room around the text was matched.

**The artifact pages in Graphite** (the change listed above, in full; made in Part B, as written
here):

| Where | Now | Graphite |
|---|---|---|
| `pages.rs`, `:root` in `BASE_CSS` | `--bg #1a1e26`, `--surface #222732`, `--raised #2a303e` | `bg1 #111214`, `bg2 #17181b`, `bg3 #1d1f23` |
| | `--border #2c3240`, `--border-strong #3a4254` | `line #1f2126`, `lineStrong #2b2e35` |
| | `--text #dadfea`, `--strong #eef1f8`, `--muted #9aa3b8`, `--faint #6a738a` | `textProse #dcdde1`, `text #e8e9ec`, `textDim #a4a8b0`, `textMuted #7b808a` |
| | `--rose #e58fbd` (links, checkboxes), `--lilac #b4a1db` (a quote's bar) | `accent #6e8bff`; the quote's bar `lineStrong #2b2e35` |
| | `--code #12151c`, `--err #e7707d` | `inset #0c0d0f`, `bad #f06a62` |
| `pages.rs`, the Mermaid theme | the same old colours, node borders in lilac, notes in rose | nodes `bg3` with `lineStrong` borders, clusters `bg2`, lines `textMuted`, text `text` and `textProse`, notes `bg4 #26282e` with an `accent` border; pie and git colours `#6e8bff`, `#7fd6c2`, `#3fcf8e`, `#f0b450`, `#9aa9ff`, `#f06a62` |
| `pages.rs`, `.lp-fail` | border `#5a3440`, fill `#2a1f26` | `bad` at 50 % and at 11 % (`badLine`, `badSoft`) on `bg1` |
| `pages.rs` (the `@font-face` and three `font` rules), `assets.rs` (the font list) | JetBrains Mono, `/fonts/JetBrainsMono.ttf` | Adwaita Mono, `/fonts/AdwaitaMono-Regular.ttf` |
| `artifacts.rs`, `BG` | `#18181b` | `bg1 #111214` (and the test beside it) |
| every artifact page | Chromium's own scroll bar, light on a page that names no colour scheme | a thin neutral one that suits light and dark pages: 10 px, thumb `rgba(128,134,148,.45)`, no track |

White behind a plain page, an app and a picture stays as it is: a page that leaves its background to
the browser expects white. A picture's page can also be dark or a checker (`data-lp-bg`), but
nothing sends that choice now: the pane could get a small switch for it, and `artifact-frame.html`
would pass it on.

**The Running list: mounted** (2026-12-21, `claude/qt-code-screen-59a7ac`): the Code pane's Running tab, the
status bar's chip and popover, and Chat's chip read `ProcessListModel` (`qt/src/running.rs`), the processes dsh
started; the stand-in moved out of the module to `design/system/RunningStandIn.qml`, for the gallery only. `design/system/RunningGallery.qml` shows every piece
(`python3 design/src/qt_running.py`).

All of them read one model, the engine's list of the processes it started, oldest first:

| Role, type | What it is |
|---|---|
| `key`, string | names the row in `stopRequested(key)` and `dismissRequested(key)` |
| `kind`, string | `background`, `terminal`, `process`, or `leftover` (still running from last time) |
| `label`, string | what it is: usually the command |
| `project`, string | the project's folder. A row shows the folder's name: `/home/you/code/tollbooth` is "tollbooth" |
| `status`, string | `running`, `stopping`, `exited`, `failed` (it never started) or `stopped` (ended by Stop) |
| `exitCode`, int | of an exited one; `-1`, or nothing at all, when it isn't known |
| `startedMs`, `endedMs`, real | when it started and when it ended, in ms since 1970; `endedMs` is 0 while it runs |
| `addresses`, string or list of strings | what it listens on: `localhost:5173`; in a string, several separated by a space |

Where the port step mounts each piece:

| Piece | Where |
|---|---|
| `RunningWatch { model: … }` | once, in `Main`. It has the counts (`running`, `stopping`, `alive`, `ended`, `failed`, `leftover`), the clock and how a time is written; every other piece takes it as `watch`. `failed` (red: never started, or a known exit code other than 0) is the engine's own count when the model has a `failed` property (`ProcessListModel`); a stand-in model without one is counted by the same rule |
| `RunningChip { watch }` | the last child of `StatusBar`'s right-hand `Row`, with `anchors.verticalCenter: parent.verticalCenter`. Its tint reaches 6 px past its own box, so the row's 16 px spacing holds |
| `RunningPopover { watch; parent: chip }` | with the chip: the chip's `onClicked` opens or closes it, and `chip.open: popover.visible` |
| `RunningPane { watch }` | the body of the Code pane's third tab, "Running" (icon `activity`), after Changes and Terminal. The tab's count: `CountPill { tone: "ok"; text: watch.alive }` while something is alive, else `CountPill { tone: "bad"; text: watch.failed }` while a failure is listed |
| `QuitPrompt { watch }` | in `Main`, already there (the foundation's). Below: "The quit prompt" |
| `RunningRow { plain: true }` | wherever a process is only named, as the quit prompt does |

What the pieces ask for, as signals:

| Signal | From | What the engine does |
|---|---|---|
| `stopRequested(key)` | a row's Stop | stops that process: its `status` becomes `stopping`, then the row leaves the list |
| `stopAllRequested` | Stop all, in the pane and the popover | stops every running one |
| `stopLeftoverRequested` | "Stop them" in the note after a crash | stops those of kind `leftover` |
| `dismissRequested(key)` | an ended row's cross | takes that row off the list |
| `clearEndedRequested` | Clear ended | takes every ended row off |
| `openRequested(url)` | an address | opens it with the app's own opener, without a shell. The row sends only `http://` and `https://` URLs |

- **The stand-in.** `RunningStandIn` is a `ListModel` with those roles (`rows`), scenes for the
  pictures (`scene`), and what the engine would do: `stop(key)`, `stopAll()`, `stopLeftover()`,
  `dismiss(key)`, `clearEnded()`. The port step can mount the pieces on it first; then it gives
  `RunningWatch` the engine's model, wires the signals to the engine, and deletes the file.
- **For the engine.** A process the user stopped should leave the list, or end as `stopped`. If it
  arrives as `exited` with the signal's code (143), the row turns red like a failure. An address
  may come after its row (a server listens a moment after it starts): the rows and the quit prompt
  follow the role.
- **The engine has this model** (`Row` in `src/dsh/procs.rs`, on `claude/dsh-engine`): the same
  kinds and statuses, with `Kind::word()` and `Status::word()` for the two roles' words; its
  `project` is a folder; its exit code is an `Option`, so `None` goes into the role as `-1` or as
  nothing; `addresses()` gives the list. Its sentences for the quit prompt and for the note after
  a crash, and its way of writing a time, are these pieces' own, and the gallery's script holds
  them to it. One count differs: the engine's `Counts.failed` has only the rows that never
  started, where `RunningWatch.failed` also has an exit code other than 0 (a build that exits 1
  is a failure to the person looking). The pieces count for themselves, so nothing shows the
  engine's number.
- **The quit prompt** is `QuitPrompt` now, one for the whole window, with the third choice (below,
  "The quit prompt"). `RunningQuitPrompt` is replaced.
- **Keys.** In these pieces Enter presses as well as Space (each button has the two `Keys`
  handlers). The kit's buttons elsewhere press on Space only, which is Qt's default; changing that
  is a kit-wide choice.
- **The clock** ticks once a second, and only while something is alive. `RunningWatch.ticking:
  false` holds it still, for pictures and tests.
- **Not there:** a third and later address is named in a tip but can't be opened; a process's
  output isn't shown (the row has no role for it).

**The quit prompt: one for the window.** `QuitPrompt` replaces the foundation's prompt (egui's three
choices over a list of names) and the Running list's (two buttons, the agent's processes). The owner
chose to keep "Leave them and quit": closing the window may leave the model server and other things
running. So the prompt says, for each thing it lists, whether it can be left, and promises nothing
the engine can't keep.

*What each choice does, thing by thing* (checked in the code at `47da992`):

| Listed | Cancel | Leave them and quit | Stop them and quit |
|---|---|---|---|
| The local model server | runs | **keeps running.** It was started detached; the next LLM Panel finds it running | stopped (`Core::shutdown(true)`), and waited for |
| Tools LLM Panel launched (OpenCode, Aider, Hermes, DeepSeek Harness from Tools) | run | **keep running**, each in its own terminal | stopped: their process groups get SIGTERM, Hermes's dashboard `--stop` (`tools::stop_all`) |
| A reply on its way | goes on | stops; what came so far is saved, marked stopped (`Core::shutdown`) | the same |
| The coding agent's task | goes on | **stops**: the agent is dsh, which ends with LLM Panel | the same |
| Its background commands and terminals | run | **stop**: dsh ends its commands' scopes and process groups when it stops, and the sandbox's bwrap (`--die-with-parent`) ends a command whose dsh is gone, even a killed one (the engine's tests) | the same |
| Its other processes (kind `process`: what a command left, out of its group; only under full access, Turbo) | run | **stopped** by `engine.quit` (below) | the same |
| Its MCP servers | run | **stop**: they are dsh's children, its plumbing | the same |
| Rows from last time (kind `leftover`) | run | **stopped** by `engine.quit` | the same |

So **"Leave" leaves the model server and the tools, nothing of the coding agent's.** Both quitting
choices run `engine.quit(20 s)`. Why not leave what could survive dsh (a `process` row, a row from last
time):

- whether one survives depends on things the prompt can't say plainly: the sandbox mode, and
  whether dsh runs commands in systemd scopes (a scope is ended whole) or in process groups (a
  `setsid` server leaves the group);
- one that survived would run with nothing to list or stop it; the next start would list it under
  "LLM Panel didn't shut down cleanly last time", which would be false;
- dsh itself can't be left: it is started with `PR_SET_PDEATHSIG` (Linux) or in a kill-on-close job
  (Windows), so it ends when LLM Panel does, whatever the prompt says. Keeping the agent's work
  alive after a quit would need the engine to detach dsh and hand it to the next run: not done, and
  not asked for.

*Not sure:* MCP servers were not seen ending in a test of their own: they end because dsh closes
them as it stops and because they are its children (and `engine.quit`'s sweep ends any that carry
LLM Panel's MCP mark). The engine's tests saw background commands, terminals and `process` rows
end, and a `setsid` server outlive a dsh killed with SIGKILL.

*When it opens*: the window's `onClosing` refuses and opens it while anything would be listed: a
process of the agent's alive (`watch.alive > 0`), a task running, a reply on its way, or something
that can keep running. MCP servers alone don't make it ask (they are part of the agent, as the
Running list's counts have it); listed, they are one row. With nothing listed the window closes
without asking (and if all of it ended while the prompt was open, it says "Nothing is running any
more." and its button says "Quit").

*Its inputs*, all plain values (a JS array or object, a string, a bool), read when it opens and
followed while it is open; `ask(r)` sets them all from one object, any key missing:

| Property | Type | What it is |
|---|---|---|
| `processes` | array of objects | the agent's alive rows (running or stopping), oldest first, rows from last time among them, with the Running list's roles (`key`, `kind`, `label`, `project`, `status`, `exitCode`, `startedMs`, `endedMs`, `addresses`). Not its MCP servers. All of them: the prompt names the first `named` (4) and counts the rest |
| `servers` | array of strings | the MCP servers dsh runs, by name (`Row::mcp_server()` of the live `mcp:` rows) |
| `task`, `taskTitle`, `taskProject` | bool, string, string | a Code session is working (`View::task_running`); its title ("" when it has none yet) and its project's folder |
| `generating`, `replyChat` | bool, string | a Chat reply is on its way; the chat's title ("" if not known) |
| `devices` | array of strings | the user's other devices with a reply on its way (Settings › Model, "Use from my other devices"), by name |
| `keeps` | array | what can keep running: the local model and the tools. A string each (`Backend.running()`'s `items` work as they are), or `{label, detail}`: `{label: "Qwen4 35B Unbound", detail: "local model · localhost:8080"}`, `{label: "OpenCode", detail: "tool · fieldnotes"}` |
| `watch` | `RunningWatch` | the window's, for the processes' clock. Without one the prompt keeps its own |
| `named` | int | how many rows each group names before "and N more"; 4 |

`ask({items, generating})`, the foundation's `Backend.running()`, still works: `items` are `keeps`.

*Its outputs*: `answered(choice)` with `"cancel"`, `"leave"` or `"stop"`, once, after the prompt has
closed. Esc, the cross and Cancel answer `"cancel"`, and so does any other close. For the window's
present wiring it also sends `leaveRequested` and `stopRequested`.

| Answer | What the window does |
|---|---|
| `cancel` | nothing: the window stays |
| `leave` | `engine.quit(20 s)`; the chat thread's `shutdown(false)` (the reply stops and is saved; the model and the tools are left); then closes |
| `stop` | `engine.quit(20 s)`; `Backend.stopAllOnQuit()` (the tools, then the model, waited for); then closes |

Run `engine.quit` off the UI thread, or with the window already hidden: it can take up to 20 s.

*Keys*: Cancel has the keyboard with its focus ring each time it opens; Enter and Space press the
button with the keyboard; Esc cancels; Tab goes from Cancel to Leave, then on.

*The gallery*: `design/system/QuitGallery.qml` puts the prompt over the design's picture of the
screen it opens on, scene by scene, and `python3 design/src/qt_quit.py [--display]` answers it and
takes the pictures (`screens/quit-both`, `-agent`, `-many`, `-reply`, `-last-time`, and every state
cut out in `system/quit.png`). Its checks: the two labels and the sentence for one group; the
buttons' words in each case, "Leave" hidden with nothing to leave; the rows' words, times,
addresses (not links) and "From last time"; "and 3 more" and "and 2 more"; scrolling in a 520 px
window; Cancel's keyboard and ring at every opening; Enter, Esc, the cross, Cancel, Leave and Stop
each answering once; Tab to Leave and Enter; the foundation's `{items, generating}`; nothing left.
No QML warning; `qmllint` finds nothing in the two files.

**The agent's settings: mounted** (2026-12-21): `SettingsCode.qml` is Settings › Code agent, General and Limits;
Limits' `AgentSettings` reads and saves the running dsh's settings through `AgentPrefs`
(`qt/src/agent_prefs.rs`). The stand-in moved to `design/system/AgentSettingsStandIn.qml`, for the gallery only; `design/system/SettingsGallery.qml` does
(`python3 design/src/qt_settings.py`). Its files all start with `AgentSetting`, so none shares a
name with the Settings page's own (`SettingRow`, `SettingHead`, `Settings…`).

Where the port step mounts it: the foundation's Settings page (`SettingsPage`, on
`claude/qt-foundation`) still has a stand-in for Code agent, `SettingsLater { key: "code" }`. The
Code agent sheet that replaces it gets the tab strip (General · Limits, with the note "a change
applies from the agent's next step" at its right end), General's sections, and for Limits:

```qml
AgentSettings {
    width: parent.width           // the page's column, 704 at most
    find: SettingsSearch.words    // Settings' search
    settings: …; choices: …; phase: …; failure: …; writable: …; conflict: …
}
```

It is one item of the sheet's column. As a `SettingSection` does, it says in `shown` whether
anything of it shows, which is what `SettingsSheet` reads of its children to know whether the
search found something on the sheet. While the search has words the sheet shows both tabs' finds,
one under the other, as every sheet does, so `AgentSettings` is visible then whichever tab is
picked; with nothing found it takes no room.

It reads two models. `settings` is the engine's ten settings in the engine's order, one row each
(`Settings.sections`, then each section's `settings`, in `src/dsh/settings.rs` on
`claude/dsh-engine`):

| Role, type | The engine's field | What it is |
|---|---|---|
| `section`, string | `Field.section` | the section's name. Rows next to each other with the same one stand under one heading |
| `title`, string | `Section::title()` | that heading: "Agent loop" |
| `key`, string | `Field.key` | names the setting in the signals: `maxParallelToolCalls` |
| `label`, `hint`, string | `Field.label`, `Field.hint` | its name, and what it does |
| `kind`, string | `Field.kind` | `Whole`, `Flag`, `Model`, `Models` or `Provider(…)`. Read without regard to case, and by its start, so the engine's own spelling needs no mapping |
| `unit`, string | `Field.unit` | of a number: `""`, `ms` or `bytes` |
| `value`, `standard`, string | `Setting.value`, `Setting.default` | the value now and the default, as JSON text: `10`, `true`, `null`, `{"provider":"llamacpp","model":"qwen4-unbound"}`, a list of those, `"http"`. (`default` can't be a role's name in QML.) |
| `min`, `max`, string | `Setting.min`, `Setting.max` | a number's limits, in what the engine stores, as text; `""` for none |
| `served`, bool | `SectionState.served` | the agent runs this section's part. When it doesn't, the rows can't be changed |
| `busy`, bool | the port's | a change of this setting is on its way to the agent |
| `problem`, string | the port's | why its last change didn't land; `""` when nothing is wrong |

`choices` is the models the agent offers (`ModelChoice::read`), with the roles `provider`, `model`
and `name`. Every role of both models is required: without one of them no rows show.

Beside the models the page takes five properties: `phase` (`"reading"`, `"ready"` or `"failed"`),
`failure` (why reading failed, shown as it is), `writable` (`Settings.writable`), `conflict` (the
settings changed elsewhere and were read again) and `find` (the search's words, `""` for none). It
gives one: `shown`.

What it asks for, as signals:

| Signal | When | What the port does |
|---|---|---|
| `saveRequested(section, key, value)` | a control was used. `value` is JSON text: a number in what the engine stores, `true`, `null` (no model), a model, a list of models | `settings::save` with the section's state as it was read |
| `resetRequested(section, key)` | Reset, or a value put back to the default by hand | `settings::reset` |
| `retryRequested` | "Try again", after the settings couldn't be read | reads them again (`Settings::read`, `ModelChoice::read`) |
| `conflictSeen` | the note about a change made elsewhere was closed, or another change was made | sets `conflict` to false |

- **A save or reset, step by step.** The engine's calls block on the agent's HTTP API, so they run
  off the UI thread. The port empties the row's `problem` and sets its `busy`; when the answer
  comes it clears `busy` and gives the rows of that section their new `value`, or gives the row its
  `problem`. The page keeps no value of its own: a control shows what was asked for until the
  row's `busy` falls, its `value` changes or its `problem` does, and then what the row has.
- **What goes into `problem`**, from the engine's `SaveError`: `Invalid(m)`: `m`. `Refused(m)`:
  "The agent refused this: " and `m`. `Failed(e)`: "Not saved: the agent couldn't be reached
  (" `e` ").". `Conflict` puts nothing in the row: the port reads the settings again and sets
  `conflict` to true.
- **Rows change in place** (the model's `dataChanged` for the row). A model that is reset
  rebuilds every row, and the control in use loses the keyboard.
- **What the page works out itself**, so the port gives only the rows: whether a value is the
  default (the value against `standard`; the engine's `changed` isn't needed), the words after
  "default", a number in its unit and the sentences for its limits, "subagents off" and what is
  dimmed, the lock on the last model, and the Web line. For those it knows seven settings by
  their key: `maxDepth`, `maxActiveSubagents`, `defaultModel`, `enabled`, `allowedModels`,
  `fetchProvider` and `searchProvider`. A setting it doesn't know still gets its row, by its kind;
  a `Provider` row never gets a control.
- **What it never asks for:** a number outside `min` and `max`, or not a whole number of its unit;
  the value a row already has; agents choosing while no model is chosen; the last chosen model
  switched off, or the list reset, while agents choose. A value equal to the default is asked for
  as a reset, so the user's layer holds nothing that only repeats a default.
- **One setting at a time.** The three model settings go through `save` and `reset` like the
  rest, in an order the engine accepts (the rules above), so `save_models` isn't needed.
- **The stand-in.** `AgentSettingsStandIn` has `rows` and `choices` with those roles, scenes for
  the pictures (`scene`), the four properties, and what the engine does: `save`, `reset`, `retry`
  and `seen`, with the engine's own check of a number. It can also answer late (`takes`), meet a
  change made elsewhere (`stale`), refuse a setting (`refuses`) and be out of reach (`down`). The
  port step can mount the page on it first; then it gives the page the engine's two models, wires
  the four signals, and deletes the file.
- **Asked of the engine.** The page shows the engine's hints as they come, so two rewordings are
  the engine's to make (section 8 has them): `defaultModel`'s hint without "None: the same model
  as the agent that started it.", and `timeoutMs`'s ending "where it shows in the Running list."
  And a model's `name` should be the model's own ("Qwen4 35B Unbound"): with one provider,
  "<provider>: <model>" says the same thing twice in a list that also shows the id.
- **Not there:** "Reset all"; a control for what fetches or searches (one possible value each);
  a way to add a model (they are LLM Panel's profiles).
- The kit's `Field` shows a red outline only together with its own error text, which hangs under
  the field. Here the sentence stands under the hint, so `AgentSettingNumber` repeats `Field`'s
  background to get the outline. A `bad` flag on `Field` would remove that.
- **Beside the Settings page's own rows.** `AgentSettingRow` is a row of its own, because it has
  what `SettingRow` doesn't: the dot, the default and Reset, the spinner, and the lines for what a
  switch needs and why a change didn't land. Its headings sit as `SettingHead`'s do (51 from a
  row's line to the next heading's; measured). Its rows follow the sheet: a hint's lines are 17
  apart. `SettingRow` sets a hint at the font's own line height, about 15, so with the same words
  its rows are 51, 66 and 81 high for a hint of one, two and three lines, where the sheet's and
  these are 51, 68 and 85. One of the two has to move for General and Limits to match line for
  line. And `NumberField` pulls a number that is out of range to the nearest that fits, where
  this page says what fits and sends nothing: the engine's limits aren't ones a person would know.

**Notes for whoever builds on it**

- Icons need no image provider: `Icon { name: "search" }`. To add one, put its Lucide SVG in
  `design/src/icons/` and run `python3 design/src/icons_qml.py`.
- Shadows are `RectangularShadow` (QtQuick.Effects) with the three `shadow…` token sets; `Floating`
  does it for you (`level: "popup" | "dialog" | "dock"`). Don't use layer effects on whole panes.
- Hover, press and focus colours animate over `durFast`; give `Behavior on color` to backgrounds only.
- Every icon-only control needs `text` (tooltip and `Accessible.name`); the test step `rect:TEXT`
  finds a button by it.
- Buttons take the keyboard only by Tab (`focusPolicy: Qt.TabFocus`), so a click on one never takes
  the keyboard from the composer. Tab leaves the composer; it doesn't type a tab.
- A scroll bar at the window's edge sets `atEdge: true`: the 6 px band that resizes the window lies
  over its thumb, so it takes the pointer over a wider strip.
- In a list, Qt paints a marker in its item's colour, and Qt Quick's text draws no border on one
  side of a table's cell: see `Prose.qml` before changing either.
- The kit uses `QtQuick.Shapes` and `QtQuick.Effects`: the Windows bundle must carry those two QML
  modules.

**How it was checked.** In the real app, built with `cargo build --release -p llm-panel-qt`, on a
private headless display with a fake HOME, `--demo-data` and the foundation's GPU wall
(`design/qt/README.md` says how to run it again):

- every state the app has was photographed (`design/qt/shots/`) and set beside the design's picture
  (`design/qt/compare/`, made by `python3 design/src/qt_compare.py`): a new chat, a long chat,
  streaming, stopped, an error, artifact rows, each kind of artifact open, its code, the link row and
  the problem line, maximised, 1000 × 700 and the smallest window, 760 × 520;
- a real pointer and keyboard were driven through it (`design/qt/pointer.txt`): what lights up under
  the pointer, clicks on every wired control, the shortcuts, typing, Enter, Esc, Tab, selecting text,
  the wheel, the scroll bar, maximise, restore and resizing by the edge;
- no QML warning in any run, and the foundation's GPU check found none of the app's processes on
  the GPU;
- the kit alone loaded and drew in `python3 design/src/qt_gallery.py` (`system/gallery.png`).
  The gallery's `Composer` takes the app's `MessageModel` and `BlockFrame` reads `Backend`, which
  only the app's binary registers: the script adds stand-ins for both from `system/standin/`, as
  the Running list and the settings have theirs;
- the four text sizes were set in the running app (`design/qt/zoom.txt`): everything scales
  together, and the smallest window grows with the text (950 × 650 at 1.25);
- the workspace builds with no warnings and the whole suite passes under a fake HOME
  (`design/qt/suite.sh`).

The Running list was checked on its own, since nothing mounts it yet
(`python3 design/src/qt_running.py --display`: the private display, OpenGL in software, inside the
GPU wall; without `--display` it runs with no screen at all). A real pointer and keyboard went over
a gallery of every piece:

- Stop turns a row to "stopping…" and the row leaves; Stop all; "Stop them"; the cross; Clear ended;
- an address asks for `http://localhost:…` (one on every interface, `0.0.0.0`, as `localhost`), and
  in the quit prompt it is not a link;
- Tab goes address, Stop, next row; Space and Enter press;
- the status bar's item opens and closes its popover, which sits 4 px over the bar and scrolls
  after six rows;
- the quit prompt (the first one, `RunningQuitPrompt`, since replaced by `QuitPrompt`) gives "Keep running" the keyboard, Enter and Esc keep everything running, and the
  red button asks to quit;
- every length of time is written as section 8 says, and the clock ticks;
- no QML warning, and `qmllint` finds nothing in the new files.

Its pictures are `system/running.png` (every piece) and `running-states.png` (pointer and
keyboard; `running-quit.png` went with `RunningQuitPrompt`). They were set beside the design's
pictures by eye. In the app they are mounted since (the Code screen's compare sheets).

The agent's settings were checked the same way (`python3 design/src/qt_settings.py --display`), on
a gallery with the tab at 704 and at 520, both on the stand-in. A real pointer and keyboard went
over it:

- how a value is written and read: ms as seconds, bytes as KB or MB, what typing gives ("2 mb",
  "90s", "1,5 MB"), each sentence for a number that doesn't fit and for a limit;
- the tab at rest: five headings, eight rows in the engine's order, their values, which rows are
  changed and what they say the default is, the switch that can't be turned on yet, the Web line;
- a number: a click selects it; Enter asks for it, and so does leaving the field; the same number
  asks for nothing; the default, typed, asks for a reset; Esc puts back what was there; 900 s
  turns the field red and isn't sent; a size takes its unit;
- the model's menu by pointer and by keyboard; "Same as the agent" asks for a reset;
- the models: the list is asked for whole; the last one on is locked while agents choose; Reset
  empties the list; a model no longer offered stays until it is switched off;
- depth 0 dims the four settings for subagents, and they still work;
- a change on its way (the spinner; the field takes no typing meanwhile), one refused, the agent
  out of reach, a change made elsewhere (the note, its cross, the next change);
- reading; couldn't be read, and Try again; read-only; a part the agent isn't running; no models;
- Tab's way down the page; Space on Reset, after which the field has the keyboard; the note's
  cross by keyboard;
- the search: a word in two sections' headings, one in three hints, one setting's name, the Web
  line's own words, nothing found (no room taken), and a found setting changed;
- 400 wide: the default goes to Reset's tip. The largest text size: everything grows, and the
  words keep their room;
- no QML warning, `qmllint` finds nothing in the new files, and two runs give the same pictures.

Its pictures are `system/settings.png` (at rest, both widths), `settings-states.png` (pointer and
keyboard, top to bottom) and `settings-tab.png` (the tab's own states). The left column was laid
over the design's `settings-code-limits.png`: every heading's rule and every row's line is on the
same pixel. Text sits up to 1 px apart, and one hint wraps a word earlier in Qt.

Not checked: Windows, a real GPU (the private display draws in software) and a HiDPI screen.

## 10. Fonts: what to bundle

No font was downloaded. Inter Regular and SemiBold are already in `assets/`. **Adwaita Mono** Regular
was copied from this machine's system fonts (SIL OFL 1.1; the font and its licence are in `assets/`); it
replaces JetBrains Mono because at 11 and 12 px its figures are clearer and it sits closer to Inter.
It is 1.4 MB, where JetBrains Mono is 0.2 MB.

A downloaded font is not needed. The one thing worth adding later is **Inter Italic** (also OFL, also
already on this machine), for emphasis in the model's replies; until then emphasis is shown in a
brighter colour.
