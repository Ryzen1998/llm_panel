pragma Singleton
import QtQuick

// LocalLM's design tokens: every colour, font and size the screens use, and every theme's colours.
// The values below are Graphite's; `apply` puts another theme's in their place.
// GENERATED from design/system/tokens.toml and themes/ by design/src/tokens.py. Change them there, then run it again.
QtObject {
    // The user's text size (Settings > General). Every size below follows it: 1.0 is the design size.
    property real zoom: 1.0

    // A colour at another opacity, for the rare one-off: Theme.tint(Theme.warn, 0.2).
    function tint(c: color, a: real): color {
        return Qt.rgba(c.r, c.g, c.b, a);
    }

    // The theme on show. It changes after the colours have, so whatever puts many of them together
    // (Prose's sheets) waits for it instead of being made again at each colour.
    property string key: "graphite"
    property bool dark: true

    // The themes there are, as Settings shows them.
    readonly property var list: [
        {"key": "graphite", "name": "Graphite", "dark": true, "about": "Cool and dense, like a code editor"},
        {"key": "umber", "name": "Umber", "dark": true, "about": "Warm and dim, for the evening"},
        {"key": "onyx", "name": "Onyx", "dark": true, "about": "True black, nothing glows that needn't"},
        {"key": "chalk", "name": "Chalk", "dark": false, "about": "White and crisp, for bright rooms"},
        {"key": "vellum", "name": "Vellum", "dark": false, "about": "Warm paper and ink, for long reading"},
        {"key": "fog", "name": "Fog", "dark": false, "about": "Soft grey, light without the glare"}
    ]

    // The theme the settings ask for: one's name, or "system", which goes with the desktop
    // (`dark`: whether it's dark now). A name nobody knows is Graphite.
    function asked(settings: var, dark: bool): string {
        const to = settings.theme !== "system" ? settings.theme : dark ? settings.theme_dark : settings.theme_light;
        return palettes[to] !== undefined ? to : "graphite";
    }

    function apply(to: string) {
        if (to === key || palettes[to] === undefined)
            return;
        const p = palettes[to];
        for (const name in p)
            this[name] = p[name];
        dark = list.find(t => t.key === to).dark;
        key = to;
    }

    // Surfaces: Six flat steps, darkest at the window's edge. A step up means nearer to you; nothing is lit from above.
    property color bg0: "#0c0d0f" // chrome: title bar, sidebar, tab strips, status bar
    property color bg1: "#111214" // the canvas: the conversation, pages
    property color bg2: "#17181b" // raised: composer, cards, menus, the approval
    property color bg3: "#1d1f23" // a default button; a tile on bg2
    property color bg4: "#26282e" // tracks, key hints, tags, count pills
    property color bg5: "#30333a" // the strongest neutral fill
    property color inset: bg0 // wells: code, diffs, the terminal, text fields
    property color field: inset // a text field
    property color toastFill: bg3 // a toast
    property color tipFill: bg4 // a tooltip
    property color scrim: "#9e06070a" // over the window, behind a dialog or the palette

    // Lines: Structure is drawn with 1 px lines, not with shadows.
    property color line: "#1f2126" // hairlines between panes and between rows
    property color lineStrong: "#2b2e35" // the outline of a control or a card
    property color lineHover: "#353942" // that outline under the pointer or while pressed
    property color windowBorder: bg5 // the window's own edge (none when maximised)

    // State tints: Laid over whatever is underneath, so one value works on every surface.
    property color hoverTint: "#0ec8d2eb" // under the pointer
    property color selectTint: "#17c8d2eb" // the selected row, a toggled icon button
    property color pressTint: "#1fc8d2eb" // while pressed
    property color keyTint: "#14ffffff" // a key hint inside a button that isn't filled

    // Text
    property color text: "#e8e9ec" // titles, labels, values
    property color textProse: "#dcdde1" // the words of a message
    property color textCode: "#d5d7dc" // code that has no colour of its own
    property color textDim: "#a4a8b0" // secondary: unselected rows, descriptions' lead words
    property color textMuted: "#8a8f99" // metadata, placeholders, descriptions, group headings (4.5:1 or better up to bg4)
    property color textFaint: "#5c616b" // disabled text, line numbers, decoration: never words to read (3:1)

    // Accent: One blue. It marks where you are (selection, focus) and the one main action.
    property color accent: "#6e8bff" // the main button, the selection bar, links, focus
    property color link: accent // a link in words, where the accent is no colour of its own
    property color accentHover: "#8299ff" // the main button under the pointer
    property color accentPressed: "#5d79ee" // the main button while pressed
    property color textOnAccent: "#0a0e1f" // text and icons on the accent
    property color accentSoft: "#216e8bff" // a quiet accent fill: the model's avatar, a marked word
    property color accentSoftHover: "#336e8bff" // the quiet fill under the pointer
    property color accentLine: "#8c6e8bff" // an accent outline: an open artifact's card, a focused field
    property color accentDim: "#47579a" // accentLine as a solid colour, where opacity can't be used
    property color focusRing: "#736e8bff" // the 2 px ring around whatever has keyboard focus
    property color selection: "#526e8bff" // selected text

    // Meaning: Green: done, added, running fine. Amber: needs you, or take care. Red: failed, removed, destructive.
    property color ok: "#3fcf8e" // ready, passed, lines added
    property color okSoft: "#1a3fcf8e" // the background of an added line
    property color textOnOk: "#07140e" // the tick on a green dot: a finished step
    property color okLine: "#733fcf8e" // an outline in green
    property color warn: "#f0b450" // needs your answer, loading, take care
    property color warnSoft: "#1af0b450" // the background of an amber note or tag
    property color warnLine: "#80f0b450" // the outline of the approval
    property color bad: "#f06a62" // failed, lines removed, the destructive button
    property color badHover: "#f58178" // the destructive button under the pointer
    property color badPressed: "#d9584f" // the destructive button while pressed
    property color badSoft: "#1cf06a62" // the background of a removed line or an error
    property color badLine: "#80f06a62" // the outline of an error
    property color warnWash: "#0df0b450" // a whole banner in amber
    property color badWash: "#0ff06a62" // a whole banner in red
    property color badRing: "#73f06a62" // the focus ring of the destructive button
    property color textOnBad: "#210a08" // text on the destructive button
    property color closeHover: "#d9453d" // the window's close button under the pointer (white cross)
    property color closePressed: "#b8372f" // the window's close button while pressed
    property color closeInk: "#ffffff" // the cross on it
    property color hunk: "#126e8bff" // a diff's @@ line

    // Switches and sliders
    property color knobOn: "#ffffff" // the knob of a switch that is on, on the accent
    property color handle: "#ffffff" // a slider's handle

    // App icons: The tiles of installed artifact apps. Written to disk once, so they are the same in every theme.
    readonly property color iconBlue: "#6e8bff"
    readonly property color iconCyan: "#5fd0d6"
    readonly property color iconGreen: "#3fcf8e"
    readonly property color iconYellow: "#f0b450"
    readonly property color iconRed: "#f06a62"
    readonly property color iconMagenta: "#c08cf5"
    readonly property color iconInk: "#0a0e1f" // the letters

    // Code modes: The colour of the mode's icon in the composer and the status bar.
    readonly property color modeAsk: textDim // Ask: every change asks
    property color modeReview: "#5fd0d6" // Review: nothing asks, you review at the end
    readonly property color modeTurbo: warn // Turbo: nothing asks
    readonly property color modePlan: accent // Plan: read-only

    // Code colours: Also written out as a .tmTheme for syntect.
    readonly property color synText: textCode // names, punctuation
    property color synKeyword: "#9aa9ff" // keywords, storage
    property color synFunction: "#7fd6c2" // function and method names
    property color synType: "#e0b673" // types, classes, constants
    property color synNumber: "#f0a26b" // numbers, booleans
    property color synString: "#9ad18b" // strings
    property color synComment: "#7a7f8a" // comments, 4.5:1 on inset (upright: no italic face is bundled)

    // Terminal colours: The 16 ANSI colours of the Code screen's terminal; its background is inset, its text textCode.
    property color termBlack: "#1d1f23" // 0
    property color termRed: "#f06a62" // 1
    property color termGreen: "#3fcf8e" // 2
    property color termYellow: "#f0b450" // 3
    property color termBlue: "#6e8bff" // 4
    property color termMagenta: "#c08cf5" // 5
    property color termCyan: "#5fd0d6" // 6
    property color termWhite: "#a4a8b0" // 7
    property color termBrightBlack: "#5c616b" // 8
    property color termBrightRed: "#ff8f88" // 9
    property color termBrightGreen: "#74e3ad" // 10
    property color termBrightYellow: "#ffcb7a" // 11
    property color termBrightBlue: "#97abff" // 12
    property color termBrightMagenta: "#d6b3ff" // 13
    property color termBrightCyan: "#8fe3e8" // 14
    property color termBrightWhite: "#e8e9ec" // 15

    // Pages: The pages LocalLM makes round a Markdown, Mermaid or SVG artifact use the colours above, and this one.
    property color pageFaint: "#7b808a" // a diagram's lines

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
    property color shadowPopupColor: "#80000000" // menus, popovers, tooltips, toasts
    property int shadowPopupBlur: 34
    property int shadowPopupY: 14
    property color shadowDialogColor: "#99000000" // dialogs and the command palette
    property int shadowDialogBlur: 60
    property int shadowDialogY: 24
    property color shadowDockColor: "#59000000" // the approval, docked over the conversation's end
    property int shadowDockBlur: 30
    property int shadowDockY: 10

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

    // Each theme's values of what differs between them
    readonly property var palettes: ({
            "graphite": {
                "bg0": "#0c0d0f",
                "bg1": "#111214",
                "bg2": "#17181b",
                "bg3": "#1d1f23",
                "bg4": "#26282e",
                "bg5": "#30333a",
                "inset": "#0c0d0f",
                "field": "#0c0d0f",
                "toastFill": "#1d1f23",
                "tipFill": "#26282e",
                "scrim": "#9e06070a",
                "line": "#1f2126",
                "lineStrong": "#2b2e35",
                "lineHover": "#353942",
                "windowBorder": "#30333a",
                "hoverTint": "#0ec8d2eb",
                "selectTint": "#17c8d2eb",
                "pressTint": "#1fc8d2eb",
                "keyTint": "#14ffffff",
                "text": "#e8e9ec",
                "textProse": "#dcdde1",
                "textCode": "#d5d7dc",
                "textDim": "#a4a8b0",
                "textMuted": "#8a8f99",
                "textFaint": "#5c616b",
                "accent": "#6e8bff",
                "link": "#6e8bff",
                "accentHover": "#8299ff",
                "accentPressed": "#5d79ee",
                "textOnAccent": "#0a0e1f",
                "accentSoft": "#216e8bff",
                "accentSoftHover": "#336e8bff",
                "accentLine": "#8c6e8bff",
                "accentDim": "#47579a",
                "focusRing": "#736e8bff",
                "selection": "#526e8bff",
                "ok": "#3fcf8e",
                "okSoft": "#1a3fcf8e",
                "textOnOk": "#07140e",
                "okLine": "#733fcf8e",
                "warn": "#f0b450",
                "warnSoft": "#1af0b450",
                "warnLine": "#80f0b450",
                "bad": "#f06a62",
                "badHover": "#f58178",
                "badPressed": "#d9584f",
                "badSoft": "#1cf06a62",
                "badLine": "#80f06a62",
                "warnWash": "#0df0b450",
                "badWash": "#0ff06a62",
                "badRing": "#73f06a62",
                "textOnBad": "#210a08",
                "closeHover": "#d9453d",
                "closePressed": "#b8372f",
                "closeInk": "#ffffff",
                "hunk": "#126e8bff",
                "knobOn": "#ffffff",
                "handle": "#ffffff",
                "modeReview": "#5fd0d6",
                "synKeyword": "#9aa9ff",
                "synFunction": "#7fd6c2",
                "synType": "#e0b673",
                "synNumber": "#f0a26b",
                "synString": "#9ad18b",
                "synComment": "#7a7f8a",
                "termBlack": "#1d1f23",
                "termRed": "#f06a62",
                "termGreen": "#3fcf8e",
                "termYellow": "#f0b450",
                "termBlue": "#6e8bff",
                "termMagenta": "#c08cf5",
                "termCyan": "#5fd0d6",
                "termWhite": "#a4a8b0",
                "termBrightBlack": "#5c616b",
                "termBrightRed": "#ff8f88",
                "termBrightGreen": "#74e3ad",
                "termBrightYellow": "#ffcb7a",
                "termBrightBlue": "#97abff",
                "termBrightMagenta": "#d6b3ff",
                "termBrightCyan": "#8fe3e8",
                "termBrightWhite": "#e8e9ec",
                "pageFaint": "#7b808a",
                "shadowPopupColor": "#80000000",
                "shadowPopupBlur": 34,
                "shadowPopupY": 14,
                "shadowDialogColor": "#99000000",
                "shadowDialogBlur": 60,
                "shadowDialogY": 24,
                "shadowDockColor": "#59000000",
                "shadowDockBlur": 30,
                "shadowDockY": 10
            },
            "umber": {
                "bg0": "#15110d",
                "bg1": "#1b1611",
                "bg2": "#231d17",
                "bg3": "#2b241c",
                "bg4": "#372e25",
                "bg5": "#463b2f",
                "inset": "#15110d",
                "field": "#15110d",
                "toastFill": "#2b241c",
                "tipFill": "#372e25",
                "scrim": "#9e0b0805",
                "line": "#2a231b",
                "lineStrong": "#3a3026",
                "lineHover": "#4a3e31",
                "windowBorder": "#463b2f",
                "hoverTint": "#0ef3dfc0",
                "selectTint": "#1af3dfc0",
                "pressTint": "#24f3dfc0",
                "keyTint": "#17f3dfc0",
                "text": "#ebe3d9",
                "textProse": "#dfd8ce",
                "textCode": "#dbd3c9",
                "textDim": "#b5aea4",
                "textMuted": "#9d968c",
                "textFaint": "#706960",
                "accent": "#dfc084",
                "link": "#dfc084",
                "accentHover": "#edcd8f",
                "accentPressed": "#ccad70",
                "textOnAccent": "#211707",
                "accentSoft": "#1fdfc084",
                "accentSoftHover": "#30dfc084",
                "accentLine": "#75dfc084",
                "accentDim": "#7b5f20",
                "focusRing": "#75dfc084",
                "selection": "#42dfc084",
                "ok": "#6ccb9b",
                "okSoft": "#1c6ccb9b",
                "textOnOk": "#15110d",
                "okLine": "#736ccb9b",
                "warn": "#f79643",
                "warnSoft": "#1cf79643",
                "warnLine": "#87f79643",
                "bad": "#ee665b",
                "badHover": "#fe786a",
                "badPressed": "#d95248",
                "badSoft": "#1fee665b",
                "badLine": "#80ee665b",
                "warnWash": "#0ff79643",
                "badWash": "#12ee665b",
                "badRing": "#abee665b",
                "textOnBad": "#1f0906",
                "closeHover": "#d9453d",
                "closePressed": "#b8372f",
                "closeInk": "#ffffff",
                "hunk": "#12dfc084",
                "knobOn": "#211707",
                "handle": "#f3eadb",
                "modeReview": "#7cc7c2",
                "synKeyword": "#e69875",
                "synFunction": "#cec691",
                "synType": "#deb775",
                "synNumber": "#db9eab",
                "synString": "#a8be82",
                "synComment": "#8f8476",
                "termBlack": "#2b241c",
                "termRed": "#ee6e63",
                "termGreen": "#76c788",
                "termYellow": "#edbb64",
                "termBlue": "#7cacdf",
                "termMagenta": "#d98bb8",
                "termCyan": "#7cc7c2",
                "termWhite": "#b5aea4",
                "termBrightBlack": "#706960",
                "termBrightRed": "#fc9287",
                "termBrightGreen": "#95dfa4",
                "termBrightYellow": "#f9d68c",
                "termBrightBlue": "#9ac5f3",
                "termBrightMagenta": "#f0a7d0",
                "termBrightCyan": "#9be0db",
                "termBrightWhite": "#ebe3d9",
                "pageFaint": "#9d968c",
                "shadowPopupColor": "#8c060402",
                "shadowPopupBlur": 34,
                "shadowPopupY": 14,
                "shadowDialogColor": "#a6060402",
                "shadowDialogBlur": 60,
                "shadowDialogY": 24,
                "shadowDockColor": "#66060402",
                "shadowDockBlur": 30,
                "shadowDockY": 10
            },
            "onyx": {
                "bg0": "#000000",
                "bg1": "#000000",
                "bg2": "#0c0c0d",
                "bg3": "#171718",
                "bg4": "#232325",
                "bg5": "#363639",
                "inset": "#000000",
                "field": "#000000",
                "toastFill": "#171718",
                "tipFill": "#232325",
                "scrim": "#b2000000",
                "line": "#1c1c1e",
                "lineStrong": "#2f2f32",
                "lineHover": "#434347",
                "windowBorder": "#363639",
                "hoverTint": "#0effffff",
                "selectTint": "#1affffff",
                "pressTint": "#24ffffff",
                "keyTint": "#17ffffff",
                "text": "#eeeef0",
                "textProse": "#dedee0",
                "textCode": "#d7d7d9",
                "textDim": "#aaaaad",
                "textMuted": "#8a8a8c",
                "textFaint": "#5f5f61",
                "accent": "#eeeef0",
                "link": "#7bb1f6",
                "accentHover": "#fcfbfb",
                "accentPressed": "#dbdada",
                "textOnAccent": "#000000",
                "accentSoft": "#1feeeef0",
                "accentSoftHover": "#30eeeef0",
                "accentLine": "#73eeeef0",
                "accentDim": "#898989",
                "focusRing": "#73eeeef0",
                "selection": "#42eeeef0",
                "ok": "#42d195",
                "okSoft": "#1c42d195",
                "textOnOk": "#000000",
                "okLine": "#7342d195",
                "warn": "#fbba52",
                "warnSoft": "#1cfbba52",
                "warnLine": "#80fbba52",
                "bad": "#f45a56",
                "badHover": "#ff726b",
                "badPressed": "#df4543",
                "badSoft": "#1ff45a56",
                "badLine": "#80f45a56",
                "warnWash": "#0ffbba52",
                "badWash": "#12f45a56",
                "badRing": "#a6f45a56",
                "textOnBad": "#1f0906",
                "closeHover": "#d9453d",
                "closePressed": "#b8372f",
                "closeInk": "#ffffff",
                "hunk": "#127bb1f6",
                "knobOn": "#000000",
                "handle": "#ffffff",
                "modeReview": "#75d2dd",
                "synKeyword": "#80b1f0",
                "synFunction": "#ebebed",
                "synType": "#dec48f",
                "synNumber": "#f0a276",
                "synString": "#8ed09c",
                "synComment": "#808083",
                "termBlack": "#171718",
                "termRed": "#f76560",
                "termGreen": "#4ad186",
                "termYellow": "#f3b94c",
                "termBlue": "#64a1ee",
                "termMagenta": "#cf8fde",
                "termCyan": "#75d2dd",
                "termWhite": "#aaaaad",
                "termBrightBlack": "#5f5f61",
                "termBrightRed": "#fe9088",
                "termBrightGreen": "#86eaab",
                "termBrightYellow": "#fcd583",
                "termBrightBlue": "#8fbefa",
                "termBrightMagenta": "#e5b2f0",
                "termBrightCyan": "#a0e5ed",
                "termBrightWhite": "#eeeef0",
                "pageFaint": "#8a8a8c",
                "shadowPopupColor": "#cc000000",
                "shadowPopupBlur": 34,
                "shadowPopupY": 14,
                "shadowDialogColor": "#e6000000",
                "shadowDialogBlur": 60,
                "shadowDialogY": 24,
                "shadowDockColor": "#b2000000",
                "shadowDockBlur": 30,
                "shadowDockY": 10
            },
            "chalk": {
                "bg0": "#f3f4f6",
                "bg1": "#ffffff",
                "bg2": "#ffffff",
                "bg3": "#f0f1f4",
                "bg4": "#e3e5ea",
                "bg5": "#c9cdd5",
                "inset": "#f7f8fa",
                "field": "#ffffff",
                "toastFill": "#ffffff",
                "tipFill": "#ffffff",
                "scrim": "#4220242c",
                "line": "#e4e6ea",
                "lineStrong": "#cfd3da",
                "lineHover": "#b3b9c4",
                "windowBorder": "#b7bcc6",
                "hoverTint": "#0d272e3a",
                "selectTint": "#1a272e3a",
                "pressTint": "#24272e3a",
                "keyTint": "#14272e3a",
                "text": "#13161c",
                "textProse": "#23272c",
                "textCode": "#2b2e34",
                "textDim": "#494d54",
                "textMuted": "#5f636a",
                "textFaint": "#888c94",
                "accent": "#1656d5",
                "link": "#1656d5",
                "accentHover": "#0346c3",
                "accentPressed": "#0039a9",
                "textOnAccent": "#ffffff",
                "accentSoft": "#1c296aea",
                "accentSoftHover": "#2e296aea",
                "accentLine": "#a61656d5",
                "accentDim": "#7aa4f2",
                "focusRing": "#ab1656d5",
                "selection": "#33296aea",
                "ok": "#007152",
                "okSoft": "#2418a873",
                "textOnOk": "#ffffff",
                "okLine": "#b218a873",
                "warn": "#965b01",
                "warnSoft": "#2ef2ad27",
                "warnLine": "#c68102",
                "bad": "#a00013",
                "badHover": "#88000d",
                "badPressed": "#710009",
                "badSoft": "#1fdc3a44",
                "badLine": "#99dc3a44",
                "warnWash": "#1ff2ad27",
                "badWash": "#14dc3a44",
                "badRing": "#85a00013",
                "textOnBad": "#ffffff",
                "closeHover": "#d9453d",
                "closePressed": "#b8372f",
                "closeInk": "#ffffff",
                "hunk": "#12296aea",
                "knobOn": "#ffffff",
                "handle": "#1656d5",
                "modeReview": "#047781",
                "synKeyword": "#2d53ca",
                "synFunction": "#067272",
                "synType": "#8f5d04",
                "synNumber": "#b24b0a",
                "synString": "#2f7434",
                "synComment": "#6d7178",
                "termBlack": "#05070c",
                "termRed": "#c52c2a",
                "termGreen": "#1d7d3e",
                "termYellow": "#986603",
                "termBlue": "#285cc2",
                "termMagenta": "#9240a4",
                "termCyan": "#107c8b",
                "termWhite": "#6d7178",
                "termBrightBlack": "#8b8f97",
                "termBrightRed": "#b00c15",
                "termBrightGreen": "#0f6a31",
                "termBrightYellow": "#845500",
                "termBrightBlue": "#1148b3",
                "termBrightMagenta": "#7f2c91",
                "termBrightCyan": "#056774",
                "termBrightWhite": "#6d7178",
                "pageFaint": "#5f636a",
                "shadowPopupColor": "#2e1b2333",
                "shadowPopupBlur": 22,
                "shadowPopupY": 6,
                "shadowDialogColor": "#421b2333",
                "shadowDialogBlur": 48,
                "shadowDialogY": 16,
                "shadowDockColor": "#1f1b2333",
                "shadowDockBlur": 20,
                "shadowDockY": 5
            },
            "vellum": {
                "bg0": "#ebe3d2",
                "bg1": "#f7f2e6",
                "bg2": "#fdfaf2",
                "bg3": "#f1e9d9",
                "bg4": "#e4dac5",
                "bg5": "#c9bb9f",
                "inset": "#f1eadb",
                "field": "#fdfaf2",
                "toastFill": "#fdfaf2",
                "tipFill": "#fdfaf2",
                "scrim": "#472e2417",
                "line": "#e2d8c3",
                "lineStrong": "#cfc2a7",
                "lineHover": "#b6a787",
                "windowBorder": "#b3a486",
                "hoverTint": "#0d3b2a17",
                "selectTint": "#1a3b2a17",
                "pressTint": "#243b2a17",
                "keyTint": "#143b2a17",
                "text": "#241b12",
                "textProse": "#352c22",
                "textCode": "#3d3429",
                "textDim": "#554b40",
                "textMuted": "#62584d",
                "textFaint": "#8a7f74",
                "accent": "#274a7d",
                "link": "#274a7d",
                "accentHover": "#1a3c6d",
                "accentPressed": "#0c2f5e",
                "textOnAccent": "#fdfaf2",
                "accentSoft": "#1c385b8f",
                "accentSoftHover": "#2e385b8f",
                "accentLine": "#9c274a7d",
                "accentDim": "#748bac",
                "focusRing": "#a1274a7d",
                "selection": "#33385b8f",
                "ok": "#006452",
                "okSoft": "#242f9a6c",
                "textOnOk": "#fdfaf2",
                "okLine": "#b22f9a6c",
                "warn": "#895100",
                "warnSoft": "#2ee39a2b",
                "warnLine": "#c27405",
                "bad": "#8b0106",
                "badHover": "#740003",
                "badPressed": "#5d0002",
                "badSoft": "#1fc8402f",
                "badLine": "#99c8402f",
                "warnWash": "#1fe39a2b",
                "badWash": "#14c8402f",
                "badRing": "#828b0106",
                "textOnBad": "#fdfaf2",
                "closeHover": "#d9453d",
                "closePressed": "#b8372f",
                "closeInk": "#ffffff",
                "hunk": "#12385b8f",
                "knobOn": "#fdfaf2",
                "handle": "#274a7d",
                "modeReview": "#13676f",
                "synKeyword": "#2a4a88",
                "synFunction": "#056662",
                "synType": "#7e5403",
                "synNumber": "#983e1b",
                "synString": "#496527",
                "synComment": "#736756",
                "termBlack": "#0c0602",
                "termRed": "#b0342e",
                "termGreen": "#27713d",
                "termYellow": "#89601b",
                "termBlue": "#2a56ab",
                "termMagenta": "#834092",
                "termCyan": "#23727e",
                "termWhite": "#72685c",
                "termBrightBlack": "#8f8478",
                "termBrightRed": "#9b1e1d",
                "termBrightGreen": "#1a5f30",
                "termBrightYellow": "#764f13",
                "termBrightBlue": "#16439b",
                "termBrightMagenta": "#712e80",
                "termBrightCyan": "#175d67",
                "termBrightWhite": "#72685c",
                "pageFaint": "#62584d",
                "shadowPopupColor": "#333b2c14",
                "shadowPopupBlur": 26,
                "shadowPopupY": 7,
                "shadowDialogColor": "#4c3b2c14",
                "shadowDialogBlur": 54,
                "shadowDialogY": 18,
                "shadowDockColor": "#243b2c14",
                "shadowDockBlur": 22,
                "shadowDockY": 6
            },
            "fog": {
                "bg0": "#d0d6da",
                "bg1": "#dde2e5",
                "bg2": "#e9edef",
                "bg3": "#d3dadd",
                "bg4": "#c8d0d4",
                "bg5": "#aab4ba",
                "inset": "#e6eaec",
                "field": "#eff2f3",
                "toastFill": "#edf0f2",
                "tipFill": "#edf0f2",
                "scrim": "#471c262b",
                "line": "#c9d0d5",
                "lineStrong": "#b2bbc1",
                "lineHover": "#95a0a7",
                "windowBorder": "#8e9aa1",
                "hoverTint": "#0d203138",
                "selectTint": "#1a203138",
                "pressTint": "#24203138",
                "keyTint": "#14203138",
                "text": "#121a1d",
                "textProse": "#20282b",
                "textCode": "#252d30",
                "textDim": "#394145",
                "textMuted": "#4a5357",
                "textFaint": "#6f787d",
                "accent": "#005860",
                "link": "#005860",
                "accentHover": "#00494f",
                "accentPressed": "#003b40",
                "textOnAccent": "#f4f7f7",
                "accentSoft": "#1c086a73",
                "accentSoftHover": "#2e086a73",
                "accentLine": "#a6005860",
                "accentDim": "#69959a",
                "focusRing": "#ad005860",
                "selection": "#3d086a73",
                "ok": "#025f46",
                "okSoft": "#2412906a",
                "textOnOk": "#f4f7f7",
                "okLine": "#b212906a",
                "warn": "#7c4800",
                "warnSoft": "#2ed98c1a",
                "warnLine": "#a56300",
                "bad": "#7c0008",
                "badHover": "#650004",
                "badPressed": "#4f0002",
                "badSoft": "#1fc33a3a",
                "badLine": "#99c33a3a",
                "warnWash": "#1fd98c1a",
                "badWash": "#14c33a3a",
                "badRing": "#827c0008",
                "textOnBad": "#f4f7f7",
                "closeHover": "#d9453d",
                "closePressed": "#b8372f",
                "closeInk": "#ffffff",
                "hunk": "#12086a73",
                "knobOn": "#f4f7f7",
                "handle": "#005860",
                "modeReview": "#204b7f",
                "synKeyword": "#224a8d",
                "synFunction": "#045c59",
                "synType": "#6f4a06",
                "synNumber": "#8e3b1c",
                "synString": "#2c5c2f",
                "synComment": "#556065",
                "termBlack": "#03080b",
                "termRed": "#ab2e2a",
                "termGreen": "#226d39",
                "termYellow": "#855b15",
                "termBlue": "#2651a6",
                "termMagenta": "#7f3b8e",
                "termCyan": "#1d6d7a",
                "termWhite": "#616a6e",
                "termBrightBlack": "#7d868b",
                "termBrightRed": "#961718",
                "termBrightGreen": "#155b2c",
                "termBrightYellow": "#724a0d",
                "termBrightBlue": "#123e97",
                "termBrightMagenta": "#6c297b",
                "termBrightCyan": "#105863",
                "termBrightWhite": "#616a6e",
                "pageFaint": "#4a5357",
                "shadowPopupColor": "#38142224",
                "shadowPopupBlur": 26,
                "shadowPopupY": 7,
                "shadowDialogColor": "#52142224",
                "shadowDialogBlur": 54,
                "shadowDialogY": 18,
                "shadowDockColor": "#26142224",
                "shadowDockBlur": 22,
                "shadowDockY": 6
            }
        })
}
