pragma Singleton
import QtQuick

// LLM Panel's design tokens: Graphite (dark). Every colour, font and size the screens use.
// GENERATED from design/system/tokens.toml by design/src/tokens.py. Change the tokens there, then run it again.
QtObject {
    // The user's text size (Settings > General). Every size below follows it: 1.0 is the design size.
    property real zoom: 1.0

    // A colour at another opacity, for the rare one-off: Theme.tint(Theme.warn, 0.2).
    function tint(c: color, a: real): color {
        return Qt.rgba(c.r, c.g, c.b, a);
    }

    // Surfaces: Six flat steps, darkest at the window's edge. A step up means nearer to you; nothing is lit from above.
    readonly property color bg0: "#0c0d0f" // chrome: title bar, sidebar, tab strips, status bar
    readonly property color bg1: "#111214" // the canvas: the conversation, pages
    readonly property color bg2: "#17181b" // raised: composer, cards, menus, the approval
    readonly property color bg3: "#1d1f23" // a default button; a tile on bg2
    readonly property color bg4: "#26282e" // tracks, key hints, tags, count pills
    readonly property color bg5: "#30333a" // the strongest neutral fill
    readonly property color inset: bg0 // wells: code, diffs, the terminal, text fields
    readonly property color scrim: "#9e06070a" // over the window, behind a dialog or the palette

    // Lines: Structure is drawn with 1 px lines, not with shadows.
    readonly property color line: "#1f2126" // hairlines between panes and between rows
    readonly property color lineStrong: "#2b2e35" // the outline of a control or a card
    readonly property color lineHover: "#353942" // that outline under the pointer or while pressed
    readonly property color windowBorder: bg5 // the window's own edge (none when maximised)

    // State tints: Laid over whatever is underneath, so one value works on every surface.
    readonly property color hoverTint: "#0ec8d2eb" // under the pointer
    readonly property color selectTint: "#17c8d2eb" // the selected row, a toggled icon button
    readonly property color pressTint: "#1fc8d2eb" // while pressed

    // Text
    readonly property color text: "#e8e9ec" // titles, labels, values
    readonly property color textProse: "#dcdde1" // the words of a message
    readonly property color textCode: "#d5d7dc" // code that has no colour of its own
    readonly property color textDim: "#a4a8b0" // secondary: unselected rows, descriptions' lead words
    readonly property color textMuted: "#8a8f99" // metadata, placeholders, descriptions, group headings (4.5:1 or better up to bg4)
    readonly property color textFaint: "#5c616b" // disabled text, line numbers, decoration: never words to read (3:1)

    // Accent: One blue. It marks where you are (selection, focus) and the one main action.
    readonly property color accent: "#6e8bff" // the main button, the selection bar, links, focus
    readonly property color accentHover: "#8299ff" // the main button under the pointer
    readonly property color accentPressed: "#5d79ee" // the main button while pressed
    readonly property color textOnAccent: "#0a0e1f" // text and icons on the accent
    readonly property color accentSoft: "#216e8bff" // a quiet accent fill: the model's avatar, a marked word
    readonly property color accentSoftHover: "#336e8bff" // the quiet fill under the pointer
    readonly property color accentLine: "#8c6e8bff" // an accent outline: an open artifact's card, a focused field
    readonly property color accentDim: "#47579a" // accentLine as a solid colour, where opacity can't be used
    readonly property color focusRing: "#736e8bff" // the 2 px ring around whatever has keyboard focus
    readonly property color selection: "#526e8bff" // selected text

    // Meaning: Green: done, added, running fine. Amber: needs you, or take care. Red: failed, removed, destructive.
    readonly property color ok: "#3fcf8e" // ready, passed, lines added
    readonly property color okSoft: "#1a3fcf8e" // the background of an added line
    readonly property color textOnOk: "#07140e" // the tick on a green dot: a finished step
    readonly property color okLine: "#733fcf8e" // an outline in green
    readonly property color warn: "#f0b450" // needs your answer, loading, take care
    readonly property color warnSoft: "#1af0b450" // the background of an amber note or tag
    readonly property color warnLine: "#80f0b450" // the outline of the approval
    readonly property color bad: "#f06a62" // failed, lines removed, the destructive button
    readonly property color badHover: "#f58178" // the destructive button under the pointer
    readonly property color badPressed: "#d9584f" // the destructive button while pressed
    readonly property color badSoft: "#1cf06a62" // the background of a removed line or an error
    readonly property color badLine: "#80f06a62" // the outline of an error
    readonly property color textOnBad: "#210a08" // text on the destructive button
    readonly property color closeHover: "#d9453d" // the window's close button under the pointer (white cross)
    readonly property color closePressed: "#b8372f" // the window's close button while pressed
    readonly property color hunk: "#126e8bff" // a diff's @@ line

    // Code modes: The colour of the mode's icon in the composer and the status bar.
    readonly property color modeAsk: textDim // Ask: every change asks
    readonly property color modeReview: "#5fd0d6" // Review: nothing asks, you review at the end
    readonly property color modeTurbo: warn // Turbo: nothing asks
    readonly property color modePlan: accent // Plan: read-only

    // Code colours: Also written out as graphite.tmTheme for syntect.
    readonly property color synText: textCode // names, punctuation
    readonly property color synKeyword: "#9aa9ff" // keywords, storage
    readonly property color synFunction: "#7fd6c2" // function and method names
    readonly property color synType: "#e0b673" // types, classes, constants
    readonly property color synNumber: "#f0a26b" // numbers, booleans
    readonly property color synString: "#9ad18b" // strings
    readonly property color synComment: "#7a7f8a" // comments, 4.5:1 on inset (upright: no italic face is bundled)

    // Terminal colours: The 16 ANSI colours of the Code screen's terminal; its background is inset, its text textCode.
    readonly property color termBlack: "#1d1f23" // 0
    readonly property color termRed: "#f06a62" // 1
    readonly property color termGreen: "#3fcf8e" // 2
    readonly property color termYellow: "#f0b450" // 3
    readonly property color termBlue: "#6e8bff" // 4
    readonly property color termMagenta: "#c08cf5" // 5
    readonly property color termCyan: "#5fd0d6" // 6
    readonly property color termWhite: "#a4a8b0" // 7
    readonly property color termBrightBlack: "#5c616b" // 8
    readonly property color termBrightRed: "#ff8f88" // 9
    readonly property color termBrightGreen: "#74e3ad" // 10
    readonly property color termBrightYellow: "#ffcb7a" // 11
    readonly property color termBrightBlue: "#97abff" // 12
    readonly property color termBrightMagenta: "#d6b3ff" // 13
    readonly property color termBrightCyan: "#8fe3e8" // 14
    readonly property color termBrightWhite: "#e8e9ec" // 15

    // Type: families and weights: Two weights of Inter and one of Adwaita Mono, all bundled, so Linux and Windows draw the same text.
    readonly property string fontFamily: "Inter" // every word of the interface and of a message
    readonly property string monoFamily: "Adwaita Mono" // code, and every number, time, path and small caps label
    readonly property int weightRegular: 400 // Inter-Regular.ttf
    readonly property int weightStrong: 600 // Inter-SemiBold.ttf: titles, names, the main button. There is no 500
    readonly property real iconStroke: 1.75 // the icons' stroke, in their own 24-unit box

    // Type: sizes: Whole pixels only (QML's font.pixelSize is an integer).
    readonly property int fontSize: Math.round(13 * zoom) // the interface: rows, labels, menus
    readonly property int fontSizeSmall: Math.round(12 * zoom) // buttons, chips, descriptions, tabs' counts
    readonly property int fontSizeProse: Math.round(14 * zoom) // the words of a message
    readonly property int fontSizeTitle: Math.round(15 * zoom) // a section's heading
    readonly property int fontSizeDisplay: Math.round(20 * zoom) // the one big line of an empty screen or the setup
    readonly property int monoSize: Math.round(12 * zoom) // code, diffs, the terminal, paths
    readonly property int monoSizeSmall: Math.round(12 * zoom) // metadata: times, counts, speeds, the status bar
    readonly property int monoSizeCaps: Math.round(11 * zoom) // small caps labels: PINNED, READ, APPROVAL NEEDED
    readonly property int lineHeightProse: Math.round(22 * zoom) // a message's line
    readonly property int lineHeightCode: Math.round(19 * zoom) // a line of code or of a diff
    readonly property real capsTracking: 0.9 * zoom // letter spacing of small caps labels (font.letterSpacing)
    readonly property real monoWordSpacing: -2.4 * zoom // word spacing of mono metadata, so a space isn't a whole cell (font.wordSpacing)

    // Sizes
    readonly property int titleBarHeight: Math.round(36 * zoom) // the window's title bar
    readonly property int barHeight: Math.round(36 * zoom) // tab strips and pane headers
    readonly property int subBarHeight: Math.round(28 * zoom) // a code block's or a diff's header
    readonly property int statusBarHeight: Math.round(24 * zoom) // the status bar
    readonly property int rowHeight: Math.round(28 * zoom) // a row in a list or a menu section
    readonly property int controlSm: Math.round(22 * zoom) // a small control: in headers and rows
    readonly property int control: Math.round(24 * zoom) // a control: button, chip, field, icon button
    readonly property int controlLg: Math.round(28 * zoom) // a prominent control: the approval's buttons, New chat
    readonly property int windowButtonWidth: Math.round(46 * zoom) // minimise, maximise and close; as tall as the title bar
    readonly property int resizeBorder: Math.round(6 * zoom) // the invisible edge that resizes the window
    readonly property int sidebarWidth: Math.round(252 * zoom) // the sidebar
    readonly property int railWidth: Math.round(44 * zoom) // the sidebar, collapsed
    readonly property int dockWidth: Math.round(620 * zoom) // the docked pane on the right when it opens
    readonly property int dockMinWidth: Math.round(380 * zoom) // the docked pane at its narrowest
    readonly property int contentWidth: Math.round(800 * zoom) // the widest a conversation's column gets
    readonly property int pagePadding: Math.round(20 * zoom) // the least room left and right of that column
    readonly property int settingsNavWidth: Math.round(200 * zoom) // the sections list of Settings
    readonly property int iconSm: Math.round(12 * zoom) // an icon inside a row or beside small text
    readonly property int icon: Math.round(14 * zoom) // an icon in a button or a tab
    readonly property int iconLg: Math.round(16 * zoom) // an icon standing alone: the rail, an empty state
    readonly property int avatar: Math.round(22 * zoom) // the square beside a message
    readonly property int blockGap: Math.round(10 * zoom) // between two blocks of one message
    readonly property int verbWidth: Math.round(58 * zoom) // a step's verb column on the Code screen (the longest is CREATE)
    readonly property int messageGap: Math.round(13 * zoom) // above and below a message; a hairline sits between two
    readonly property int focusWidth: Math.round(2 * zoom) // the focus ring

    // Spacing: Gaps and paddings come from this scale only.
    readonly property int space2: Math.round(2 * zoom)
    readonly property int space4: Math.round(4 * zoom)
    readonly property int space6: Math.round(6 * zoom) // between an icon and its label
    readonly property int space8: Math.round(8 * zoom) // inside a control, left and right
    readonly property int space10: Math.round(10 * zoom)
    readonly property int space12: Math.round(12 * zoom) // a pane's inner margin
    readonly property int space16: Math.round(16 * zoom)
    readonly property int space20: Math.round(20 * zoom)
    readonly property int space24: Math.round(24 * zoom)
    readonly property int space32: Math.round(32 * zoom)

    // Corners
    readonly property int radiusXs: Math.round(3 * zoom) // key hints, tags, checkboxes
    readonly property int radiusSm: Math.round(5 * zoom) // controls: buttons, chips, fields, menu rows
    readonly property int radius: Math.round(6 * zoom) // blocks: code, the artifact's row, an avatar
    readonly property int radiusLg: Math.round(8 * zoom) // containers: composer, menus, dialogs, the approval

    // Shadows: Only things that float over the window have one (RectangularShadow: color, blur, offset.y).
    readonly property color shadowPopupColor: "#80000000" // menus, popovers, tooltips, toasts
    readonly property int shadowPopupBlur: 34
    readonly property int shadowPopupY: 14
    readonly property color shadowDialogColor: "#99000000" // dialogs and the command palette
    readonly property int shadowDialogBlur: 60
    readonly property int shadowDialogY: 24
    readonly property color shadowDockColor: "#59000000" // the approval, docked over the conversation's end
    readonly property int shadowDockBlur: 30
    readonly property int shadowDockY: 10

    // Motion: Short and plain. Colour changes are near-instant; only panes and dialogs move.
    readonly property int durFast: 80 // ms: hover, press, focus
    readonly property int dur: 140 // ms: a switch, a tab's bar, a menu or tooltip fading in
    readonly property int durSlow: 220 // ms: a pane or dialog opening, the sidebar collapsing
    readonly property int durSpin: 900 // ms: one turn of a spinner
    readonly property int durPulse: 1400 // ms: one breath of a 'working' dot
    readonly property int durBlink: 530 // ms: the caret, on and off
    readonly property int easeOut: Easing.OutCubic // something arriving
    readonly property int easeIn: Easing.InCubic // something leaving
    readonly property int easeMove: Easing.InOutQuad // something moving from one place to another

    // Names the foundation already uses: The Qt foundation's Theme.qml had these; they stay so its QML keeps working. New code uses the names above.
    readonly property color bg: bg1
    readonly property color sidebar: bg0
    readonly property color titleBar: bg0
    readonly property color surface: bg2
    readonly property color hover: bg3 // a solid stand-in for hoverTint
    readonly property color selected: bg4 // a solid stand-in for selectTint
    readonly property color border: line
    readonly property color userBubble: bg2 // Graphite has no bubble; kept for UserBlock.qml
    readonly property color codeBg: inset
    readonly property color inlineCode: text
    readonly property color danger: bad
    readonly property string syntaxTheme: "graphite" // falls back to base16-ocean.dark until graphite.tmTheme is loaded
}
