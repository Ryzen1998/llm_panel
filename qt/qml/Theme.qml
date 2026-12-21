pragma Singleton
import QtQuick

// Every colour, font and size the screens use, in one place. Neutral for now: the redesign
// (branch claude/qt-redesign) brings its tokens here.
QtObject {
    // surfaces
    readonly property color bg: "#18181b"
    readonly property color sidebar: "#1d1d21"
    readonly property color titleBar: "#1d1d21"
    readonly property color surface: "#25252a"
    readonly property color hover: "#2a2a30"
    readonly property color selected: "#33333a"
    readonly property color border: "#2e2e34"
    readonly property color windowBorder: "#3a3a42"
    readonly property color userBubble: "#2c2c33"
    readonly property color codeBg: "#202025"
    // text
    readonly property color text: "#e6e6ea"
    readonly property color textDim: "#9b9ba4"
    readonly property color inlineCode: "#e9c2d6"
    readonly property color selection: "#5a3a4c"
    // accent (CLAUDE.md, Design)
    readonly property color accent: "#e58fbd"
    readonly property color accentDim: "#a8678a"
    readonly property color accentSoft: "#3a2733"
    readonly property color textOnAccent: "#1d1d22"
    readonly property color danger: "#e5534b"
    // code colours (a syntect theme)
    readonly property string syntaxTheme: "base16-ocean.dark"

    // type
    readonly property string fontFamily: "Inter"
    readonly property string monoFamily: "JetBrains Mono"
    readonly property int fontSize: 14
    readonly property int fontSizeSmall: 12
    readonly property int monoSize: 13

    // sizes
    readonly property int titleBarHeight: 38
    readonly property int windowButtonWidth: 46
    readonly property int resizeBorder: 6
    readonly property int radius: 8
    readonly property int sidebarWidth: 260
    readonly property int contentWidth: 780
    readonly property int pagePadding: 24
    readonly property int blockGap: 10
    readonly property int messageGap: 22
}
