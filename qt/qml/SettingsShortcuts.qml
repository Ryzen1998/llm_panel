pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// Settings › Shortcuts (design/screens/settings-shortcuts.png): every key LLM Panel answers to, in
// two columns of groups. Keys of what this build doesn't have yet (the Code screen, temporary chats)
// are faint, and the note under them says so.
SettingsSheet {
    id: pg

    readonly property bool enterSends: pg.s.enter_sends !== false
    readonly property var leftGroups: [
        {
            group: qsTr("Everywhere"),
            rows: [[qsTr("Search chats or run a command"), ["Ctrl", "K"]], [qsTr("Go to Chat"), ["Ctrl", "1"]], [qsTr("Go to Code"), ["Ctrl", "2"], true], [qsTr("New chat or session"), ["Ctrl", "N"]], [qsTr("Show or hide the sidebar"), ["Ctrl", "B"]], [qsTr("Settings"), ["Ctrl", ","]], [qsTr("The model server's log"), ["Ctrl", "L"]], [qsTr("Close a menu, a dialog or the pane"), ["Esc"]]]
        },
        {
            group: qsTr("Writing a message"),
            rows: [[qsTr("Send"), enterSends ? ["Enter"] : ["Ctrl", "Enter"]], [qsTr("New line"), enterSends ? ["Shift", "Enter"] : ["Enter"]], [qsTr("Stop the reply or the task"), ["Esc"]], [qsTr("Paste a picture or files"), ["Ctrl", "V"]]]
        },
        {
            group: qsTr("Chat"),
            rows: [[qsTr("Find in this chat"), ["Ctrl", "F"]], [qsTr("Temporary chat"), ["Ctrl", "Shift", "N"], true], [qsTr("Copy the last reply"), ["Ctrl", "Shift", "C"], true], [qsTr("Show or hide the artifact pane"), ["Ctrl", "\\"]]]
        }
    ]
    readonly property var rightGroups: [
        {
            group: qsTr("Code"),
            rows: [[qsTr("Open a folder"), ["Ctrl", "O"], true], [qsTr("Plan mode on or off"), ["Shift", "Tab"], true], [qsTr("Show or hide the terminal"), ["Ctrl", "`"], true], [qsTr("Steer the agent while it works"), ["Enter"], true]]
        },
        {
            group: qsTr("When the agent asks"),
            rows: [[qsTr("Allow"), ["Y"], true], [qsTr("Always allow"), ["A"], true], [qsTr("Deny"), ["N"], true], [qsTr("Pick an answer"), ["1", "…", "9"], true], [qsTr("Build in Ask, Review or Turbo"), ["1", "2", "3"], true], [qsTr("Build it"), ["Y"], true], [qsTr("Keep planning"), ["N"], true]]
        },
        {
            group: qsTr("In the terminal"),
            rows: [[qsTr("Copy"), ["Ctrl", "Shift", "C"], true], [qsTr("Paste"), ["Ctrl", "Shift", "V"], true], [qsTr("Every other key goes to the shell"), [], true]]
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
            color: Theme.textFaint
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
                readonly property bool soon: modelData.length > 2 && modelData[2] === true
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
                    color: key.soon ? Theme.textFaint : Theme.text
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
                            ink: key.soon ? Theme.textFaint : Theme.textMuted
                            fill: key.soon ? Theme.bg3 : Theme.bg4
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
        caption: qsTr("every key LLM Panel answers to")
        first: true

        Row {
            id: columns

            readonly property int cell: (width - spacing) / 2

            width: parent ? parent.width : 0
            spacing: Math.round(40 * Theme.zoom)

            Column {
                width: columns.cell

                Repeater {
                    model: pg.leftGroups

                    Group {}
                }
            }

            Column {
                width: columns.cell

                Repeater {
                    model: pg.rightGroups

                    Group {}
                }
            }
        }

        Text {
            readonly property bool hit: !SettingsSearch.active

            visible: hit
            width: parent ? parent.width : 0
            topPadding: Theme.space16
            wrapMode: Text.Wrap
            text: qsTr("Faint keys belong to what comes later in this build: the Code screen and temporary chats.")
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
