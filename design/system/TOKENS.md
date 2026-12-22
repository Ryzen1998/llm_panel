# Tokens

GENERATED from design/system/tokens.toml and themes/ by design/src/tokens.py. Change them there, then run it again.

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
| `field` | = `inset` | a text field |
| `toastFill` | = `bg3` | a toast |
| `tipFill` | = `bg4` | a tooltip |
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
| `keyTint` | `#ffffff` at 8 % | a key hint inside a button that isn't filled |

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
| `link` | = `accent` | a link in words, where the accent is no colour of its own |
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
| `warnWash` | `#f0b450` at 5 % | a whole banner in amber |
| `badWash` | `#f06a62` at 6 % | a whole banner in red |
| `badRing` | `#f06a62` at 45 % | the focus ring of the destructive button |
| `textOnBad` | `#210a08` | text on the destructive button |
| `closeHover` | `#d9453d` | the window's close button under the pointer (white cross) |
| `closePressed` | `#b8372f` | the window's close button while pressed |
| `closeInk` | `#ffffff` | the cross on it |
| `hunk` | `#6e8bff` at 7 % | a diff's @@ line |

## Switches and sliders

| Token | Value | For |
|---|---|---|
| `knobOn` | `#ffffff` | the knob of a switch that is on, on the accent |
| `handle` | `#ffffff` | a slider's handle |

## App icons

The tiles of installed artifact apps. Written to disk once, so they are the same in every theme.

| Token | Value | For |
|---|---|---|
| `iconBlue` | `#6e8bff` |  |
| `iconCyan` | `#5fd0d6` |  |
| `iconGreen` | `#3fcf8e` |  |
| `iconYellow` | `#f0b450` |  |
| `iconRed` | `#f06a62` |  |
| `iconMagenta` | `#c08cf5` |  |
| `iconInk` | `#0a0e1f` | the letters |

## Code modes

The colour of the mode's icon in the composer and the status bar.

| Token | Value | For |
|---|---|---|
| `modeAsk` | = `textDim` | Ask: every change asks |
| `modeReview` | `#5fd0d6` | Review: nothing asks, you review at the end |
| `modeTurbo` | = `warn` | Turbo: nothing asks |
| `modePlan` | = `accent` | Plan: read-only |

## Code colours

Also written out as a .tmTheme for syntect.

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

## Pages

The pages LocalLM makes round a Markdown, Mermaid or SVG artifact use the colours above, and this one.

| Token | Value | For |
|---|---|---|
| `pageFaint` | `#7b808a` | a diagram's lines |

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

## The themes

What each theme has in place of Graphite's values above.

| Token | Graphite | Umber | Onyx | Chalk | Vellum | Fog |
|---|---|---|---|---|---|---|
| `bg0` | `#0c0d0f` | `#15110d` | `#000000` | `#f3f4f6` | `#ebe3d2` | `#d0d6da` |
| `bg1` | `#111214` | `#1b1611` | `#000000` | `#ffffff` | `#f7f2e6` | `#dde2e5` |
| `bg2` | `#17181b` | `#231d17` | `#0c0c0d` | `#ffffff` | `#fdfaf2` | `#e9edef` |
| `bg3` | `#1d1f23` | `#2b241c` | `#171718` | `#f0f1f4` | `#f1e9d9` | `#d3dadd` |
| `bg4` | `#26282e` | `#372e25` | `#232325` | `#e3e5ea` | `#e4dac5` | `#c8d0d4` |
| `bg5` | `#30333a` | `#463b2f` | `#363639` | `#c9cdd5` | `#c9bb9f` | `#aab4ba` |
| `inset` | `#0c0d0f` | `#15110d` | `#000000` | `#f7f8fa` | `#f1eadb` | `#e6eaec` |
| `field` | `#0c0d0f` | `#15110d` | `#000000` | `#ffffff` | `#fdfaf2` | `#eff2f3` |
| `toastFill` | `#1d1f23` | `#2b241c` | `#171718` | `#ffffff` | `#fdfaf2` | `#edf0f2` |
| `tipFill` | `#26282e` | `#372e25` | `#232325` | `#ffffff` | `#fdfaf2` | `#edf0f2` |
| `scrim` | `#06070a` 62 % | `#0b0805` 62 % | `#000000` 70 % | `#20242c` 26 % | `#2e2417` 28 % | `#1c262b` 28 % |
| `line` | `#1f2126` | `#2a231b` | `#1c1c1e` | `#e4e6ea` | `#e2d8c3` | `#c9d0d5` |
| `lineStrong` | `#2b2e35` | `#3a3026` | `#2f2f32` | `#cfd3da` | `#cfc2a7` | `#b2bbc1` |
| `lineHover` | `#353942` | `#4a3e31` | `#434347` | `#b3b9c4` | `#b6a787` | `#95a0a7` |
| `windowBorder` | `#30333a` | `#463b2f` | `#363639` | `#b7bcc6` | `#b3a486` | `#8e9aa1` |
| `hoverTint` | `#c8d2eb` 6 % | `#f3dfc0` 6 % | `#ffffff` 6 % | `#272e3a` 5 % | `#3b2a17` 5 % | `#203138` 5 % |
| `selectTint` | `#c8d2eb` 9 % | `#f3dfc0` 10 % | `#ffffff` 10 % | `#272e3a` 10 % | `#3b2a17` 10 % | `#203138` 10 % |
| `pressTint` | `#c8d2eb` 12 % | `#f3dfc0` 14 % | `#ffffff` 14 % | `#272e3a` 14 % | `#3b2a17` 14 % | `#203138` 14 % |
| `keyTint` | `#ffffff` 8 % | `#f3dfc0` 9 % | `#ffffff` 9 % | `#272e3a` 8 % | `#3b2a17` 8 % | `#203138` 8 % |
| `text` | `#e8e9ec` | `#ebe3d9` | `#eeeef0` | `#13161c` | `#241b12` | `#121a1d` |
| `textProse` | `#dcdde1` | `#dfd8ce` | `#dedee0` | `#23272c` | `#352c22` | `#20282b` |
| `textCode` | `#d5d7dc` | `#dbd3c9` | `#d7d7d9` | `#2b2e34` | `#3d3429` | `#252d30` |
| `textDim` | `#a4a8b0` | `#b5aea4` | `#aaaaad` | `#494d54` | `#554b40` | `#394145` |
| `textMuted` | `#8a8f99` | `#9d968c` | `#8a8a8c` | `#5f636a` | `#62584d` | `#4a5357` |
| `textFaint` | `#5c616b` | `#706960` | `#5f5f61` | `#888c94` | `#8a7f74` | `#6f787d` |
| `accent` | `#6e8bff` | `#dfc084` | `#eeeef0` | `#1656d5` | `#274a7d` | `#005860` |
| `link` | `#6e8bff` | `#dfc084` | `#7bb1f6` | `#1656d5` | `#274a7d` | `#005860` |
| `accentHover` | `#8299ff` | `#edcd8f` | `#fcfbfb` | `#0346c3` | `#1a3c6d` | `#00494f` |
| `accentPressed` | `#5d79ee` | `#ccad70` | `#dbdada` | `#0039a9` | `#0c2f5e` | `#003b40` |
| `textOnAccent` | `#0a0e1f` | `#211707` | `#000000` | `#ffffff` | `#fdfaf2` | `#f4f7f7` |
| `accentSoft` | `#6e8bff` 13 % | `#dfc084` 12 % | `#eeeef0` 12 % | `#296aea` 11 % | `#385b8f` 11 % | `#086a73` 11 % |
| `accentSoftHover` | `#6e8bff` 20 % | `#dfc084` 19 % | `#eeeef0` 19 % | `#296aea` 18 % | `#385b8f` 18 % | `#086a73` 18 % |
| `accentLine` | `#6e8bff` 55 % | `#dfc084` 46 % | `#eeeef0` 45 % | `#1656d5` 65 % | `#274a7d` 61 % | `#005860` 65 % |
| `accentDim` | `#47579a` | `#7b5f20` | `#898989` | `#7aa4f2` | `#748bac` | `#69959a` |
| `focusRing` | `#6e8bff` 45 % | `#dfc084` 46 % | `#eeeef0` 45 % | `#1656d5` 67 % | `#274a7d` 63 % | `#005860` 68 % |
| `selection` | `#6e8bff` 32 % | `#dfc084` 26 % | `#eeeef0` 26 % | `#296aea` 20 % | `#385b8f` 20 % | `#086a73` 24 % |
| `ok` | `#3fcf8e` | `#6ccb9b` | `#42d195` | `#007152` | `#006452` | `#025f46` |
| `okSoft` | `#3fcf8e` 10 % | `#6ccb9b` 11 % | `#42d195` 11 % | `#18a873` 14 % | `#2f9a6c` 14 % | `#12906a` 14 % |
| `textOnOk` | `#07140e` | `#15110d` | `#000000` | `#ffffff` | `#fdfaf2` | `#f4f7f7` |
| `okLine` | `#3fcf8e` 45 % | `#6ccb9b` 45 % | `#42d195` 45 % | `#18a873` 70 % | `#2f9a6c` 70 % | `#12906a` 70 % |
| `warn` | `#f0b450` | `#f79643` | `#fbba52` | `#965b01` | `#895100` | `#7c4800` |
| `warnSoft` | `#f0b450` 10 % | `#f79643` 11 % | `#fbba52` 11 % | `#f2ad27` 18 % | `#e39a2b` 18 % | `#d98c1a` 18 % |
| `warnLine` | `#f0b450` 50 % | `#f79643` 53 % | `#fbba52` 50 % | `#c68102` | `#c27405` | `#a56300` |
| `bad` | `#f06a62` | `#ee665b` | `#f45a56` | `#a00013` | `#8b0106` | `#7c0008` |
| `badHover` | `#f58178` | `#fe786a` | `#ff726b` | `#88000d` | `#740003` | `#650004` |
| `badPressed` | `#d9584f` | `#d95248` | `#df4543` | `#710009` | `#5d0002` | `#4f0002` |
| `badSoft` | `#f06a62` 11 % | `#ee665b` 12 % | `#f45a56` 12 % | `#dc3a44` 12 % | `#c8402f` 12 % | `#c33a3a` 12 % |
| `badLine` | `#f06a62` 50 % | `#ee665b` 50 % | `#f45a56` 50 % | `#dc3a44` 60 % | `#c8402f` 60 % | `#c33a3a` 60 % |
| `warnWash` | `#f0b450` 5 % | `#f79643` 6 % | `#fbba52` 6 % | `#f2ad27` 12 % | `#e39a2b` 12 % | `#d98c1a` 12 % |
| `badWash` | `#f06a62` 6 % | `#ee665b` 7 % | `#f45a56` 7 % | `#dc3a44` 8 % | `#c8402f` 8 % | `#c33a3a` 8 % |
| `badRing` | `#f06a62` 45 % | `#ee665b` 67 % | `#f45a56` 65 % | `#a00013` 52 % | `#8b0106` 51 % | `#7c0008` 51 % |
| `textOnBad` | `#210a08` | `#1f0906` | `#1f0906` | `#ffffff` | `#fdfaf2` | `#f4f7f7` |
| `closeHover` | `#d9453d` | `#d9453d` | `#d9453d` | `#d9453d` | `#d9453d` | `#d9453d` |
| `closePressed` | `#b8372f` | `#b8372f` | `#b8372f` | `#b8372f` | `#b8372f` | `#b8372f` |
| `closeInk` | `#ffffff` | `#ffffff` | `#ffffff` | `#ffffff` | `#ffffff` | `#ffffff` |
| `hunk` | `#6e8bff` 7 % | `#dfc084` 7 % | `#7bb1f6` 7 % | `#296aea` 7 % | `#385b8f` 7 % | `#086a73` 7 % |
| `knobOn` | `#ffffff` | `#211707` | `#000000` | `#ffffff` | `#fdfaf2` | `#f4f7f7` |
| `handle` | `#ffffff` | `#f3eadb` | `#ffffff` | `#1656d5` | `#274a7d` | `#005860` |
| `modeReview` | `#5fd0d6` | `#7cc7c2` | `#75d2dd` | `#047781` | `#13676f` | `#204b7f` |
| `synKeyword` | `#9aa9ff` | `#e69875` | `#80b1f0` | `#2d53ca` | `#2a4a88` | `#224a8d` |
| `synFunction` | `#7fd6c2` | `#cec691` | `#ebebed` | `#067272` | `#056662` | `#045c59` |
| `synType` | `#e0b673` | `#deb775` | `#dec48f` | `#8f5d04` | `#7e5403` | `#6f4a06` |
| `synNumber` | `#f0a26b` | `#db9eab` | `#f0a276` | `#b24b0a` | `#983e1b` | `#8e3b1c` |
| `synString` | `#9ad18b` | `#a8be82` | `#8ed09c` | `#2f7434` | `#496527` | `#2c5c2f` |
| `synComment` | `#7a7f8a` | `#8f8476` | `#808083` | `#6d7178` | `#736756` | `#556065` |
| `termBlack` | `#1d1f23` | `#2b241c` | `#171718` | `#05070c` | `#0c0602` | `#03080b` |
| `termRed` | `#f06a62` | `#ee6e63` | `#f76560` | `#c52c2a` | `#b0342e` | `#ab2e2a` |
| `termGreen` | `#3fcf8e` | `#76c788` | `#4ad186` | `#1d7d3e` | `#27713d` | `#226d39` |
| `termYellow` | `#f0b450` | `#edbb64` | `#f3b94c` | `#986603` | `#89601b` | `#855b15` |
| `termBlue` | `#6e8bff` | `#7cacdf` | `#64a1ee` | `#285cc2` | `#2a56ab` | `#2651a6` |
| `termMagenta` | `#c08cf5` | `#d98bb8` | `#cf8fde` | `#9240a4` | `#834092` | `#7f3b8e` |
| `termCyan` | `#5fd0d6` | `#7cc7c2` | `#75d2dd` | `#107c8b` | `#23727e` | `#1d6d7a` |
| `termWhite` | `#a4a8b0` | `#b5aea4` | `#aaaaad` | `#6d7178` | `#72685c` | `#616a6e` |
| `termBrightBlack` | `#5c616b` | `#706960` | `#5f5f61` | `#8b8f97` | `#8f8478` | `#7d868b` |
| `termBrightRed` | `#ff8f88` | `#fc9287` | `#fe9088` | `#b00c15` | `#9b1e1d` | `#961718` |
| `termBrightGreen` | `#74e3ad` | `#95dfa4` | `#86eaab` | `#0f6a31` | `#1a5f30` | `#155b2c` |
| `termBrightYellow` | `#ffcb7a` | `#f9d68c` | `#fcd583` | `#845500` | `#764f13` | `#724a0d` |
| `termBrightBlue` | `#97abff` | `#9ac5f3` | `#8fbefa` | `#1148b3` | `#16439b` | `#123e97` |
| `termBrightMagenta` | `#d6b3ff` | `#f0a7d0` | `#e5b2f0` | `#7f2c91` | `#712e80` | `#6c297b` |
| `termBrightCyan` | `#8fe3e8` | `#9be0db` | `#a0e5ed` | `#056774` | `#175d67` | `#105863` |
| `termBrightWhite` | `#e8e9ec` | `#ebe3d9` | `#eeeef0` | `#6d7178` | `#72685c` | `#616a6e` |
| `pageFaint` | `#7b808a` | `#9d968c` | `#8a8a8c` | `#5f636a` | `#62584d` | `#4a5357` |
| `shadowPopupColor` | `#000000` 50 % | `#060402` 55 % | `#000000` 80 % | `#1b2333` 18 % | `#3b2c14` 20 % | `#142224` 22 % |
| `shadowPopupBlur` | 34 px | 34 px | 34 px | 22 px | 26 px | 26 px |
| `shadowPopupY` | 14 px | 14 px | 14 px | 6 px | 7 px | 7 px |
| `shadowDialogColor` | `#000000` 60 % | `#060402` 65 % | `#000000` 90 % | `#1b2333` 26 % | `#3b2c14` 30 % | `#142224` 32 % |
| `shadowDialogBlur` | 60 px | 60 px | 60 px | 48 px | 54 px | 54 px |
| `shadowDialogY` | 24 px | 24 px | 24 px | 16 px | 18 px | 18 px |
| `shadowDockColor` | `#000000` 35 % | `#060402` 40 % | `#000000` 70 % | `#1b2333` 12 % | `#3b2c14` 14 % | `#142224` 15 % |
| `shadowDockBlur` | 30 px | 30 px | 30 px | 20 px | 22 px | 22 px |
| `shadowDockY` | 10 px | 10 px | 10 px | 5 px | 6 px | 6 px |
