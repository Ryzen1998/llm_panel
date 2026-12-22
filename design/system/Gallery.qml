pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The kit in one window, drawn by Qt itself (design/src/qt_gallery.py takes its picture without a
// screen). Not part of the app: it shows that the tokens and the controls in LlmPanel/ load and look
// like the sheets in design/components/. States that need a pointer (hover, pressed) are in those
// sheets; qt_gallery.py checks them here by moving a pointer over `probe`.
Window {
    id: win

    component Caps: Text {
        color: Theme.textFaint
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
        font.wordSpacing: Theme.monoWordSpacing
    }
    component Line: Row {
        property string label

        spacing: Theme.space12

        Caps {
            width: Math.round(96 * Theme.zoom)
            anchors.verticalCenter: parent.verticalCenter
            text: parent.label
        }
    }
    // for qt_gallery.py, which compares what the controls report with the tokens
    readonly property QtObject tokens: Theme

    width: Math.round(1340 * Theme.zoom)
    height: page.implicitHeight + bar.height + Theme.space20 + Theme.space24
    color: Theme.bg1
    flags: Qt.Window | Qt.FramelessWindowHint
    visible: true

    TitleBar {
        id: bar

        width: win.width
        window: win
    }

    Row {
        id: page

        x: Theme.space24
        y: bar.height + Theme.space20
        spacing: Theme.space32

        Column {
            spacing: Theme.space12

            Line {
                label: "default"

                PushButton {
                    objectName: "probe"
                    text: "Cancel"
                }

                PushButton {
                    text: "Open the log"
                    iconName: "scroll-text"
                }

                PushButton {
                    text: "Deny"
                    hint: "N"
                }

                PushButton {
                    text: "Checking"
                    loading: true
                }

                PushButton {
                    text: "Check"
                    enabled: false
                }
            }

            Line {
                label: "primary"

                PushButton {
                    kind: "primary"
                    text: "Save"
                }

                PushButton {
                    kind: "primary"
                    text: "Install and set up"
                    iconName: "download"
                }

                PushButton {
                    kind: "primary"
                    text: "Allow"
                    hint: "Y"
                }

                PushButton {
                    kind: "primary"
                    text: "Installing"
                    loading: true
                }

                PushButton {
                    kind: "primary"
                    text: "Send"
                    enabled: false
                }
            }

            Line {
                label: "danger · ghost"

                PushButton {
                    kind: "danger"
                    text: "Reject anyway"
                }

                PushButton {
                    kind: "danger"
                    text: "Delete"
                    iconName: "trash-2"
                }

                PushButton {
                    kind: "ghost"
                    text: "Don't allow"
                }

                PushButton {
                    kind: "ghost"
                    text: "Undo"
                    iconName: "undo-2"
                }

                PushButton {
                    kind: "ghost"
                    text: "Undo"
                    enabled: false
                }
            }

            Line {
                label: "22 · 24 · 28"

                PushButton {
                    size: "sm"
                    text: "Check"
                }

                PushButton {
                    text: "Check"
                }

                PushButton {
                    size: "lg"
                    text: "Check"
                }

                PushButton {
                    size: "lg"
                    kind: "primary"
                    text: "Build it"
                    hint: "Y"
                }
            }

            Line {
                label: "icon buttons"

                IconButton {
                    size: "sm"
                    iconName: "copy"
                    text: "Copy"
                }

                IconButton {
                    iconName: "search"
                    text: "Search this chat"
                }

                IconButton {
                    iconName: "square-terminal"
                    text: "Terminal"
                    checkable: true
                    checked: true
                }

                IconButton {
                    iconName: "panel-right"
                    text: "Open"
                    accent: true
                }

                IconButton {
                    iconName: "rotate-cw"
                    text: "Reload"
                    enabled: false
                }

                IconButton {
                    size: "lg"
                    iconName: "settings"
                    text: "Settings"
                }
            }

            Line {
                label: "chips"

                Chip {
                    iconName: "lightbulb"
                    text: "Think"
                    value: "High"
                    menu: true
                }

                Chip {
                    text: "Memory"
                    lamp: true
                    on: true
                }

                Chip {
                    text: "Artifacts"
                    lamp: true
                }

                Chip {
                    iconName: "eye"
                    iconColor: Theme.modeReview
                    value: "Review"
                    menu: true
                    open: true
                }

                Chip {
                    iconName: "lightbulb"
                    text: "Think"
                    value: "High"
                    menu: true
                    enabled: false
                }
            }

            Line {
                label: "fields"

                Field {
                    placeholderText: "Name"
                }

                Field {
                    text: "qwen4-unbound"
                }

                Field {
                    iconName: "search"
                    placeholderText: "Search settings"
                }
            }

            Line {
                label: "focus · error"
                height: Theme.control + Math.round(22 * Theme.zoom)

                Field {
                    objectName: "focused"
                    text: "postgresql://localhost/tollbooth"
                    mono: true
                    implicitWidth: Math.round(270 * Theme.zoom)
                }

                Field {
                    text: "8o80"
                    mono: true
                    implicitWidth: Math.round(92 * Theme.zoom)
                    error: "A port is a number from 1 to 65535."
                }

                Field {
                    text: "~/local-llm"
                    mono: true
                    enabled: false
                }
            }

            Line {
                label: "switch · check"

                Toggle {
                    anchors.verticalCenter: parent.verticalCenter
                }

                Toggle {
                    objectName: "toggle"
                    anchors.verticalCenter: parent.verticalCenter
                    checked: true
                }

                Toggle {
                    anchors.verticalCenter: parent.verticalCenter
                    checked: true
                    enabled: false
                }

                Check {
                    text: "Install OpenCode"
                    checked: true
                }

                Check {
                    text: "All files"
                    mixed: true
                }

                Check {
                    text: "Off"
                }

                Radio {
                    text: "Command"
                    checked: true
                }

                Radio {
                    text: "URL"
                }
            }

            Line {
                label: "segmented"

                Segmented {
                    options: ["Preview", "Code"]
                    onPicked: index => current = index
                }

                Segmented {
                    size: "lg"
                    options: ["Small", "Default", "Large", "Larger"]
                    current: 1
                    onPicked: index => current = index
                }

                Segmented {
                    options: ["Ask", "Review", "Turbo"]
                    current: 2
                    enabled: false
                }
            }

            Line {
                label: "tags · keys"

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "14 tools"
                }

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: "ok"
                    text: "RTX 50-series"
                }

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: "warn"
                    text: "terminal"
                }

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: "bad"
                    text: "failed"
                }

                Tag {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: "accent"
                    text: "plan"
                }

                Repeater {
                    model: ["", "ok", "busy", "bad", "accent"]

                    delegate: StatusDot {
                        required property string modelData

                        anchors.verticalCenter: parent.verticalCenter
                        tone: modelData
                    }
                }

                Kbd {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Ctrl K"
                }

                Kbd {
                    anchors.verticalCenter: parent.verticalCenter
                    text: "Y"
                }

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                }

                Spinner {
                    anchors.verticalCenter: parent.verticalCenter
                    color: Theme.accent
                    track: Theme.accentSoftHover
                    size: Theme.iconLg
                }
            }

            Line {
                label: "meters"

                Meter {
                    anchors.verticalCenter: parent.verticalCenter
                    value: 13.5 / 31.2
                }

                Meter {
                    anchors.verticalCenter: parent.verticalCenter
                    value: 0.87
                    tone: "warn"
                }

                Meter {
                    anchors.verticalCenter: parent.verticalCenter
                    value: 0.98
                    tone: "bad"
                }

                Meter {
                    anchors.verticalCenter: parent.verticalCenter
                    cells: 10
                    value: 0.09
                }
            }

            Line {
                label: "type"

                Column {
                    spacing: Theme.space4

                    Text {
                        text: "Set up LLM Panel"
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeDisplay
                        font.weight: Theme.weightStrong
                    }

                    Text {
                        text: "Sampling"
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeTitle
                        font.weight: Theme.weightStrong
                    }

                    Text {
                        width: Math.round(560 * Theme.zoom)
                        wrapMode: Text.Wrap
                        lineHeight: Theme.lineHeightProse
                        lineHeightMode: Text.FixedHeight
                        text: "Done. Focus sessions now run 50 minutes, and the ring starts full and drains as the time runs out. The timekeeping didn't need to change."
                        color: Theme.textProse
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeProse
                    }

                    Text {
                        text: "Pomodoro timer for deep work · the interface, 13 px"
                        color: Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }

                    Text {
                        text: "Descriptions and buttons, 12 px: stops the model after 15 idle minutes."
                        color: Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }

                    Text {
                        text: "const left = Math.max(0, deadline - Date.now());"
                        color: Theme.textCode
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSize
                    }

                    Text {
                        text: "14:02 · 74 tok/s · 13.5 GB · +12 −6"
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }

                    Caps {
                        text: "Approval needed · pinned · read"
                    }
                }
            }
        }

        Column {
            spacing: Theme.space16

            Row {
                spacing: Theme.space16

                Column {
                    spacing: Theme.space6

                    Caps {
                        text: "menu"
                    }

                    Floating {
                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            text: "Off"
                            tickSpace: true
                        }

                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            text: "Low"
                            tickSpace: true
                        }

                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            text: "High"
                            ticked: true
                        }

                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            text: "Max"
                            tickSpace: true
                        }
                    }

                    Floating {
                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            iconName: "pencil"
                            text: "Rename"
                            hint: "F2"
                        }

                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            iconName: "pin"
                            text: "Pin"
                        }

                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            iconName: "download"
                            text: "Export Markdown"
                            enabled: false
                        }

                        MenuRow {
                            width: Math.round(224 * Theme.zoom)
                            iconName: "trash-2"
                            text: "Delete chat"
                            danger: true
                        }
                    }
                }

                Column {
                    spacing: Theme.space6

                    Caps {
                        text: "sidebar rows"
                    }

                    Rectangle {
                        width: Theme.sidebarWidth
                        height: rows.height + Theme.space8
                        color: Theme.bg0
                        border.color: Theme.line

                        Column {
                            id: rows

                            y: Theme.space4
                            width: parent.width

                            ListRow {
                                width: parent.width
                                text: "Pomodoro timer for deep work"
                                selected: true
                            }

                            ListRow {
                                width: parent.width
                                text: "Why Wayland clients can't position themselves"
                                meta: "2h"
                            }

                            ListRow {
                                width: parent.width
                                text: "Add try_take_n to the bucket"
                                live: "waiting"
                                meta: "now"
                            }

                            ListRow {
                                width: parent.width
                                iconName: "pin"
                                text: "Rust lifetimes cheat sheet"
                                meta: "6d"
                            }

                            ListRow {
                                width: parent.width
                                text: "No sessions yet"
                                enabled: false
                            }
                        }
                    }

                    Row {
                        spacing: Theme.space12

                        Mark {}

                        Mark {
                            size: Math.round(36 * Theme.zoom)
                        }

                        Mark {
                            dim: true
                        }
                    }
                }
            }

            Caps {
                text: "icons · 16 px, stroke " + Theme.iconStroke
            }

            Grid {
                columns: 20
                spacing: Theme.space8

                Repeater {
                    model: Object.keys(Icons.paths)

                    delegate: Icon {
                        required property string modelData

                        name: modelData
                        size: Theme.iconLg
                        color: Theme.textDim
                    }
                }
            }

            Caps {
                text: "messages and the composer · the foundation's files, restyled"
            }

            Rectangle {
                width: Math.round(500 * Theme.zoom)
                height: talk.height
                color: Theme.bg1
                border.color: Theme.line

                Column {
                    id: talk

                    width: parent.width

                    UserBlock {
                        width: parent.width
                        index: 0
                        msg: 0
                        first: true
                        last: true
                        streaming: false
                        speed: ""
                        stopped: false
                        error: ""
                        reasoning: ""
                        thinkSecs: 0
                        thinking: false
                        versions: 1
                        version: 0
                        files: ""
                        remembered: ""
                        compacted: false
                        who: "Qwen4"
                        html: "Make the focus sessions 50 minutes."
                    }

                    BlockFrame {
                        width: parent.width
                        index: 1
                        msg: 1
                        first: true
                        last: true
                        streaming: false
                        speed: "74.0 tok/s"
                        stopped: false
                        error: ""
                        reasoning: ""
                        thinkSecs: 0
                        thinking: false
                        versions: 1
                        version: 0
                        files: ""
                        remembered: ""
                        compacted: false
                        contentHeight: words.height

                        Text {
                            id: words

                            width: parent.width
                            wrapMode: Text.Wrap
                            lineHeight: Theme.lineHeightProse
                            lineHeightMode: Text.FixedHeight
                            text: "Done. Focus sessions now run 50 minutes, and the ring starts full and drains."
                            color: Theme.textProse
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeProse
                        }
                    }

                    Composer {
                        width: parent.width
                        model: MessageModel {}
                        text: "Add a soft chime when a session ends"
                    }

                    Composer {
                        width: parent.width
                        model: MessageModel {}
                        streaming: true
                        artifacts: false
                        placeholder: "Message Qwen4"
                    }
                }
            }

            Caps {
                text: "icons · 12 and 14 px"
            }

            Row {
                spacing: Theme.space8

                Repeater {
                    model: ["check", "x", "chevron-down", "search", "plus", "copy", "folder", "plug", "shield", "settings"]

                    delegate: Row {
                        id: pair

                        required property string modelData

                        spacing: Theme.space4

                        Icon {
                            name: pair.modelData
                            size: Theme.iconSm
                        }

                        Icon {
                            name: pair.modelData
                            size: Theme.icon
                        }
                    }
                }
            }
        }
    }
}
