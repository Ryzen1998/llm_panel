# Graphite tokens

GENERATED from design/system/tokens.toml by design/src/tokens.py. Change the tokens there, then run it again.

`Theme.qml` holds the same names. Sizes are in pixels at `Theme.zoom` 1.0.

## Surfaces

Six flat steps, darkest at the window's edge. A step up means nearer to you; nothing is lit from above.

| Token | Value | For |
|---|---|---|
| `bg0` | `#0c0d0f` | chrome: title bar, sidebar, tab strips, status bar |
| `bg1` | `#111214` | the canvas: the conversation, pages |
| `bg2` | `#17181b` | raised: composer, cards, menus, the approval |
| `bg3` | `#1d1f23` | a default button; a tile on bg2 |
| `bg4` | `#26282e` | tracks, key hints, tags, count pills |
| `bg5` | `#30333a` | the strongest neutral fill |
| `inset` | = `bg0` | wells: code, diffs, the terminal, text fields |
| `scrim` | `#06070a` at 62 % | over the window, behind a dialog or the palette |

## Lines

Structure is drawn with 1 px lines, not with shadows.

| Token | Value | For |
|---|---|---|
| `line` | `#1f2126` | hairlines between panes and between rows |
| `lineStrong` | `#2b2e35` | the outline of a control or a card |
| `lineHover` | `#353942` | that outline under the pointer or while pressed |
| `windowBorder` | = `bg5` | the window's own edge (none when maximised) |

## State tints

Laid over whatever is underneath, so one value works on every surface.

| Token | Value | For |
|---|---|---|
| `hoverTint` | `#c8d2eb` at 5.5 % | under the pointer |
| `selectTint` | `#c8d2eb` at 9 % | the selected row, a toggled icon button |
| `pressTint` | `#c8d2eb` at 12 % | while pressed |

## Text

| Token | Value | For |
|---|---|---|
| `text` | `#e8e9ec` | titles, labels, values |
| `textProse` | `#dcdde1` | the words of a message |
| `textCode` | `#d5d7dc` | code that has no colour of its own |
| `textDim` | `#a4a8b0` | secondary: unselected rows, descriptions' lead words |
| `textMuted` | `#8a8f99` | metadata, placeholders, descriptions, group headings (4.5:1 or better up to bg4) |
| `textFaint` | `#5c616b` | disabled text, line numbers, decoration: never words to read (3:1) |

## Accent

One blue. It marks where you are (selection, focus) and the one main action.

| Token | Value | For |
|---|---|---|
| `accent` | `#6e8bff` | the main button, the selection bar, links, focus |
| `accentHover` | `#8299ff` | the main button under the pointer |
| `accentPressed` | `#5d79ee` | the main button while pressed |
| `textOnAccent` | `#0a0e1f` | text and icons on the accent |
| `accentSoft` | `#6e8bff` at 13 % | a quiet accent fill: the model's avatar, a marked word |
| `accentSoftHover` | `#6e8bff` at 20 % | the quiet fill under the pointer |
| `accentLine` | `#6e8bff` at 55 % | an accent outline: an open artifact's card, a focused field |
| `accentDim` | `#47579a` | accentLine as a solid colour, where opacity can't be used |
| `focusRing` | `#6e8bff` at 45 % | the 2 px ring around whatever has keyboard focus |
| `selection` | `#6e8bff` at 32 % | selected text |

## Meaning

Green: done, added, running fine. Amber: needs you, or take care. Red: failed, removed, destructive.

| Token | Value | For |
|---|---|---|
| `ok` | `#3fcf8e` | ready, passed, lines added |
| `okSoft` | `#3fcf8e` at 10 % | the background of an added line |
| `textOnOk` | `#07140e` | the tick on a green dot: a finished step |
| `okLine` | `#3fcf8e` at 45 % | an outline in green |
| `warn` | `#f0b450` | needs your answer, loading, take care |
| `warnSoft` | `#f0b450` at 10 % | the background of an amber note or tag |
| `warnLine` | `#f0b450` at 50 % | the outline of the approval |
| `bad` | `#f06a62` | failed, lines removed, the destructive button |
| `badHover` | `#f58178` | the destructive button under the pointer |
| `badPressed` | `#d9584f` | the destructive button while pressed |
| `badSoft` | `#f06a62` at 11 % | the background of a removed line or an error |
| `badLine` | `#f06a62` at 50 % | the outline of an error |
| `textOnBad` | `#210a08` | text on the destructive button |
| `closeHover` | `#d9453d` | the window's close button under the pointer (white cross) |
| `closePressed` | `#b8372f` | the window's close button while pressed |
| `hunk` | `#6e8bff` at 7 % | a diff's @@ line |

## Code modes

The colour of the mode's icon in the composer and the status bar.

| Token | Value | For |
|---|---|---|
| `modeAsk` | = `textDim` | Ask: every change asks |
| `modeReview` | `#5fd0d6` | Review: nothing asks, you review at the end |
| `modeTurbo` | = `warn` | Turbo: nothing asks |
| `modePlan` | = `accent` | Plan: read-only |

## Code colours

Also written out as graphite.tmTheme for syntect.

| Token | Value | For |
|---|---|---|
| `synText` | = `textCode` | names, punctuation |
| `synKeyword` | `#9aa9ff` | keywords, storage |
| `synFunction` | `#7fd6c2` | function and method names |
| `synType` | `#e0b673` | types, classes, constants |
| `synNumber` | `#f0a26b` | numbers, booleans |
| `synString` | `#9ad18b` | strings |
| `synComment` | `#7a7f8a` | comments, 4.5:1 on inset (upright: no italic face is bundled) |

## Terminal colours

The 16 ANSI colours of the Code screen's terminal; its background is inset, its text textCode.

| Token | Value | For |
|---|---|---|
| `termBlack` | `#1d1f23` | 0 |
| `termRed` | `#f06a62` | 1 |
| `termGreen` | `#3fcf8e` | 2 |
| `termYellow` | `#f0b450` | 3 |
| `termBlue` | `#6e8bff` | 4 |
| `termMagenta` | `#c08cf5` | 5 |
| `termCyan` | `#5fd0d6` | 6 |
| `termWhite` | `#a4a8b0` | 7 |
| `termBrightBlack` | `#5c616b` | 8 |
| `termBrightRed` | `#ff8f88` | 9 |
| `termBrightGreen` | `#74e3ad` | 10 |
| `termBrightYellow` | `#ffcb7a` | 11 |
| `termBrightBlue` | `#97abff` | 12 |
| `termBrightMagenta` | `#d6b3ff` | 13 |
| `termBrightCyan` | `#8fe3e8` | 14 |
| `termBrightWhite` | `#e8e9ec` | 15 |

## Type: families and weights

Two weights of Inter and one of Adwaita Mono, all bundled, so Linux and Windows draw the same text.

| Token | Value | For |
|---|---|---|
| `fontFamily` | `Inter` | every word of the interface and of a message |
| `monoFamily` | `Adwaita Mono` | code, and every number, time, path and small caps label |
| `weightRegular` | 400 | Inter-Regular.ttf |
| `weightStrong` | 600 | Inter-SemiBold.ttf: titles, names, the main button. There is no 500 |
| `iconStroke` | 1.75 | the icons' stroke, in their own 24-unit box |

## Type: sizes

Whole pixels only (QML's font.pixelSize is an integer).

| Token | Value | For |
|---|---|---|
| `fontSize` | 13 px | the interface: rows, labels, menus |
| `fontSizeSmall` | 12 px | buttons, chips, descriptions, tabs' counts |
| `fontSizeProse` | 14 px | the words of a message |
| `fontSizeTitle` | 15 px | a section's heading |
| `fontSizeDisplay` | 20 px | the one big line of an empty screen or the setup |
| `monoSize` | 12 px | code, diffs, the terminal, paths |
| `monoSizeSmall` | 12 px | metadata: times, counts, speeds, the status bar |
| `monoSizeCaps` | 11 px | small caps labels: PINNED, READ, APPROVAL NEEDED |
| `lineHeightProse` | 22 px | a message's line |
| `lineHeightCode` | 19 px | a line of code or of a diff |
| `capsTracking` | 0.9 px | letter spacing of small caps labels (font.letterSpacing) |
| `monoWordSpacing` | -2.4 px | word spacing of mono metadata, so a space isn't a whole cell (font.wordSpacing) |

## Sizes

| Token | Value | For |
|---|---|---|
| `titleBarHeight` | 36 px | the window's title bar |
| `barHeight` | 36 px | tab strips and pane headers |
| `subBarHeight` | 28 px | a code block's or a diff's header |
| `statusBarHeight` | 24 px | the status bar |
| `rowHeight` | 28 px | a row in a list or a menu section |
| `controlSm` | 22 px | a small control: in headers and rows |
| `control` | 24 px | a control: button, chip, field, icon button |
| `controlLg` | 28 px | a prominent control: the approval's buttons, New chat |
| `windowButtonWidth` | 46 px | minimise, maximise and close; as tall as the title bar |
| `resizeBorder` | 6 px | the invisible edge that resizes the window |
| `sidebarWidth` | 252 px | the sidebar |
| `railWidth` | 44 px | the sidebar, collapsed |
| `dockWidth` | 620 px | the docked pane on the right when it opens |
| `dockMinWidth` | 380 px | the docked pane at its narrowest |
| `contentWidth` | 800 px | the widest a conversation's column gets |
| `pagePadding` | 20 px | the least room left and right of that column |
| `settingsNavWidth` | 200 px | the sections list of Settings |
| `iconSm` | 12 px | an icon inside a row or beside small text |
| `icon` | 14 px | an icon in a button or a tab |
| `iconLg` | 16 px | an icon standing alone: the rail, an empty state |
| `avatar` | 22 px | the square beside a message |
| `blockGap` | 10 px | between two blocks of one message |
| `verbWidth` | 58 px | a step's verb column on the Code screen (the longest is CREATE) |
| `messageGap` | 13 px | above and below a message; a hairline sits between two |
| `focusWidth` | 2 px | the focus ring |

## Spacing

Gaps and paddings come from this scale only.

| Token | Value | For |
|---|---|---|
| `space2` | 2 px |  |
| `space4` | 4 px |  |
| `space6` | 6 px | between an icon and its label |
| `space8` | 8 px | inside a control, left and right |
| `space10` | 10 px |  |
| `space12` | 12 px | a pane's inner margin |
| `space16` | 16 px |  |
| `space20` | 20 px |  |
| `space24` | 24 px |  |
| `space32` | 32 px |  |

## Corners

| Token | Value | For |
|---|---|---|
| `radiusXs` | 3 px | key hints, tags, checkboxes |
| `radiusSm` | 5 px | controls: buttons, chips, fields, menu rows |
| `radius` | 6 px | blocks: code, the artifact's row, an avatar |
| `radiusLg` | 8 px | containers: composer, menus, dialogs, the approval |

## Shadows

Only things that float over the window have one (RectangularShadow: color, blur, offset.y).

| Token | Value | For |
|---|---|---|
| `shadowPopupColor` | `#000000` at 50 % | menus, popovers, tooltips, toasts |
| `shadowPopupBlur` | 34 |  |
| `shadowPopupY` | 14 |  |
| `shadowDialogColor` | `#000000` at 60 % | dialogs and the command palette |
| `shadowDialogBlur` | 60 |  |
| `shadowDialogY` | 24 |  |
| `shadowDockColor` | `#000000` at 35 % | the approval, docked over the conversation's end |
| `shadowDockBlur` | 30 |  |
| `shadowDockY` | 10 |  |

## Motion

Short and plain. Colour changes are near-instant; only panes and dialogs move.

| Token | Value | For |
|---|---|---|
| `durFast` | 80 | ms: hover, press, focus |
| `dur` | 140 | ms: a switch, a tab's bar, a menu or tooltip fading in |
| `durSlow` | 220 | ms: a pane or dialog opening, the sidebar collapsing |
| `durSpin` | 900 | ms: one turn of a spinner |
| `durPulse` | 1400 | ms: one breath of a 'working' dot |
| `durBlink` | 530 | ms: the caret, on and off |
| `easeOut` | `Easing.OutCubic` | something arriving |
| `easeIn` | `Easing.InCubic` | something leaving |
| `easeMove` | `Easing.InOutQuad` | something moving from one place to another |

## Names the foundation already uses

The Qt foundation's Theme.qml had these; they stay so its QML keeps working. New code uses the names above.

| Token | Value | For |
|---|---|---|
| `bg` | = `bg1` |  |
| `sidebar` | = `bg0` |  |
| `titleBar` | = `bg0` |  |
| `surface` | = `bg2` |  |
| `hover` | = `bg3` | a solid stand-in for hoverTint |
| `selected` | = `bg4` | a solid stand-in for selectTint |
| `border` | = `line` |  |
| `userBubble` | = `bg2` | Graphite has no bubble; kept for UserBlock.qml |
| `codeBg` | = `inset` |  |
| `inlineCode` | = `text` |  |
| `danger` | = `bad` |  |
| `syntaxTheme` | `graphite` | falls back to base16-ocean.dark until graphite.tmTheme is loaded |
