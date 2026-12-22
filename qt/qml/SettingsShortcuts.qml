pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// Settings › Shortcuts (design/screens/settings-shortcuts.png): every key LLM Panel answers to, in
// two columns of groups (one where there is less room). The terminal's are what TermView keeps for itself (qt/cpp/terminal.cpp).
SettingsSheet {
    id: pg

    readonly property bool enterSends: pg.s.enter_sends !== false
    readonly property var leftGroups: [
        {
            group: qsTr("Everywhere"),
            rows: [[qsTr("Search chats or run a command"), ["Ctrl", "K"]], [qsTr("Go to Chat"), ["Ctrl", "1"]], [qsTr("Go to Code"), ["Ctrl", "2"]], [qsTr("New chat or session"), ["Ctrl", "N"]], [qsTr("Show or hide the sidebar"), ["Ctrl", "B"]], [qsTr("Settings"), ["Ctrl", ","]], [qsTr("Larger or smaller text"), ["Ctrl", "+", "−"]], [qsTr("Text at its normal size"), ["Ctrl", "0"]], [qsTr("The model server's log"), ["Ctrl", "L"]], [qsTr("Close a menu, a dialog or the pane"), ["Esc"]]]
        },
        {
            group: qsTr("Writing a message"),
            rows: [[qsTr("Send"), enterSends ? ["Enter"] : ["Ctrl", "Enter"]], [qsTr("New line"), enterSends ? ["Shift", "Enter"] : ["Enter"]], [qsTr("Stop the reply or the task"), ["Esc"]], [qsTr("Paste a picture or files"), ["Ctrl", "V"]], [qsTr("Edit the last message, with nothing typed"), ["↑"]]]
        },
        {
            group: qsTr("Chat"),
            rows: [[qsTr("Find in this chat"), ["Ctrl", "F"]], [qsTr("Temporary chat"), ["Ctrl", "Shift", "N"]], [qsTr("Copy the last reply"), ["Ctrl", "Shift", "C"]], [qsTr("Show or hide the artifact pane"), ["Ctrl", "\\"]], [qsTr("With the keyboard in the pane: its page larger or smaller"), ["Ctrl", "+", "−"]], [qsTr("Its page at 100 %"), ["Ctrl", "0"]], [qsTr("All of a diagram or a picture"), ["Ctrl", "9"]]]
        }
    ]
    readonly property var rightGroups: [
        {
            group: qsTr("Code"),
            rows: [[qsTr("Open a folder"), ["Ctrl", "O"]], [qsTr("Plan mode on or off"), ["Shift", "Tab"]], [qsTr("Show or hide the terminal"), ["Ctrl", "`"]], [qsTr("Steer the agent while it works"), ["Enter"]]]
        },
        {
            group: qsTr("When the agent asks"),
            rows: [[qsTr("Allow"), ["Y"]], [qsTr("Always allow"), ["A"]], [qsTr("Deny"), ["N"]], [qsTr("Pick an answer"), ["1", "…", "9"]], [qsTr("Build in Ask, Review or Turbo"), ["1", "2", "3"]], [qsTr("Build it"), ["Y"]], [qsTr("Keep planning"), ["N"]]]
        },
        {
            group: qsTr("In the terminal"),
            rows: [[qsTr("Copy the selection"), ["Ctrl", "Shift", "C"]], [qsTr("Paste"), ["Ctrl", "Shift", "V"]], [qsTr("Paste, the other way"), ["Shift", "Insert"]], [qsTr("Scroll a page back or forward"), ["Shift", "PgUp", "PgDn"]], [qsTr("Open a link"), ["Ctrl", "Click"]], [qsTr("Select text, a word, a line"), ["Drag", "2 clicks", "3 clicks"]], [qsTr("Paste the last selection"), ["Middle click"]], [qsTr("Still the app's"), ["Ctrl", "1", "2", "`"]], [qsTr("Every other key goes to the shell"), []]]
        }
    ]

    // a group: its caps label and its rows; hidden while the search finds none of them
    component Group: Column {
        id: group

        required property var modelData
        readonly property bool hit: SettingsSearch.anyHit(group, 1)

        visible: !SettingsSearch.active || hit
        width: parent ? parent.width : 0

        Text {
            topPadding: Math.round(14 * Theme.zoom)
            bottomPadding: Theme.space8
            text: group.modelData.group
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
            font.wordSpacing: Theme.monoWordSpacing
        }

        Rectangle {
            width: parent.width
            height: 1
            color: Theme.line
        }

        Repeater {
            model: group.modelData.rows

            Item {
                id: key

                required property var modelData
                readonly property bool hit: SettingsSearch.shows(key, [modelData[0], modelData[1].join(" ")])

                visible: hit
                width: parent ? parent.width : 0
                height: Math.round(29 * Theme.zoom) + 1

                Text {
                    width: keys.x - Theme.space8
                    height: parent.height - 1
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    text: key.modelData[0]
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                Row {
                    id: keys

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.verticalCenterOffset: -1
                    spacing: Theme.space4

                    Repeater {
                        model: key.modelData[1]

                        Kbd {
                            required property string modelData

                            text: modelData
                            ink: Theme.textMuted
                            fill: Theme.bg4
                        }
                    }
                }

                Rectangle {
                    anchors.bottom: parent.bottom
                    width: parent.width
                    height: 1
                    color: Theme.line
                }
            }
        }
    }

    key: "shortcuts"

    SettingSection {
        title: qsTr("Shortcuts")
        caption: qsTr("every key LocalLM answers to")
        first: true

        Grid {
            id: both

            readonly property int cell: (width - (columns - 1) * columnSpacing) / columns

            width: parent ? parent.width : 0
            columns: width < Math.round(560 * Theme.zoom) ? 1 : 2
            columnSpacing: Math.round(40 * Theme.zoom)

            Column {
                width: both.cell

                Repeater {
                    model: pg.leftGroups

                    Group {}
                }
            }

            Column {
                width: both.cell

                Repeater {
                    model: pg.rightGroups

                    Group {}
                }
            }
        }
    }
}
