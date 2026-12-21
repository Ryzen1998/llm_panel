pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Chat | Code: the app's two screens. Across the top of the sidebar, or stacked on the rail.
Item {
    id: tabs

    // "chat" | "code"
    property string current: "chat"
    property bool vertical: false
    readonly property var screens: [
        {
            "key": "chat",
            "icon": "message-square",
            "label": qsTr("Chat"),
            "hint": "Ctrl 1"
        },
        {
            "key": "code",
            "icon": "code-xml",
            "label": qsTr("Code"),
            "hint": "Ctrl 2"
        }
    ]

    signal picked(string key)

    implicitWidth: vertical ? Theme.railWidth : Theme.sidebarWidth
    implicitHeight: vertical ? 2 * Theme.barHeight + Theme.space2 : Theme.barHeight

    Repeater {
        model: tabs.screens

        delegate: AbstractButton {
            id: tab

            required property int index
            required property var modelData
            readonly property bool on: modelData.key === tabs.current

            // two halves; the odd pixel goes to the first
            x: tabs.vertical ? 0 : index * Math.ceil(tabs.width / 2)
            y: tabs.vertical ? index * (Theme.barHeight + Theme.space2) : 0
            width: tabs.vertical ? tabs.width : index === 0 ? Math.ceil(tabs.width / 2) : Math.floor(tabs.width / 2)
            height: Theme.barHeight
            hoverEnabled: true
            focusPolicy: Qt.TabFocus
            Accessible.name: modelData.label
            onClicked: tabs.picked(modelData.key)

            background: Rectangle {
                color: tab.on ? Theme.bg1 : tab.hovered ? Theme.hoverTint : "transparent"

                // the bar that marks the screen you are on: along the top, or down the rail's edge
                Rectangle {
                    visible: tab.on
                    width: tabs.vertical ? 2 : parent.width
                    height: tabs.vertical ? parent.height : 2
                    color: Theme.accent
                }

                Rectangle {
                    visible: !tabs.vertical && tab.index > 0
                    width: 1
                    height: parent.height
                    color: Theme.line
                }

                Rectangle {
                    anchors.fill: parent
                    visible: tab.visualFocus
                    color: "transparent"
                    border.width: Theme.focusWidth
                    border.color: Theme.focusRing
                }
            }

            contentItem: Item {
                Row {
                    anchors.centerIn: parent
                    spacing: Math.round(7 * Theme.zoom)

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: tab.modelData.icon
                        size: tabs.vertical ? Theme.iconLg : Theme.icon
                        color: tab.on ? Theme.accent : tab.hovered ? Theme.textDim : Theme.textMuted
                    }

                    Text {
                        visible: !tabs.vertical
                        anchors.verticalCenter: parent.verticalCenter
                        text: tab.modelData.label
                        color: tab.on ? Theme.text : tab.hovered ? Theme.textDim : Theme.textMuted
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                        font.weight: tab.on ? Theme.weightStrong : Theme.weightRegular
                    }
                }
            }

            Loader {
                anchors.fill: parent
                active: tabs.vertical && tab.hovered

                sourceComponent: Tip {
                    text: tab.modelData.label
                    hint: tab.modelData.hint
                    visible: !tab.down
                }
            }
        }
    }

    Rectangle {
        visible: !tabs.vertical
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
