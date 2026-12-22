pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The sidebar on the Code screen: the project (a menu of the recent ones, and Open a folder…), New
// session, and the project's sessions, newest first (the one open marked; a dot while it works).
Item {
    id: side

    property var st: ({})
    readonly property alias projectMenu: projectMenu

    signal act(string name, var args)
    signal openFolder

    AbstractButton {
        id: picker

        objectName: "code-project"
        x: Theme.space8
        y: Theme.space8
        width: parent.width - 2 * Theme.space8
        height: Math.round(38 * Theme.zoom)
        hoverEnabled: true
        onClicked: projectMenu.openUnder(picker)

        background: Rectangle {
            radius: Theme.radiusSm
            color: picker.down ? Theme.bg4 : picker.hovered ? Theme.bg3 : Theme.bg2
            border.color: picker.hovered ? Theme.bg5 : Theme.lineStrong
        }

        contentItem: Item {
            Icon {
                id: folderIcon

                x: Theme.space10
                anchors.verticalCenter: parent.verticalCenter
                name: "folder"
            }

            Column {
                x: folderIcon.x + folderIcon.width + Theme.space8
                width: parent.width - x - Theme.space24
                anchors.verticalCenter: parent.verticalCenter

                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: side.st.project ? side.st.projectName : qsTr("No project open")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: side.st.project ? Theme.weightStrong : Theme.weightRegular
                }

                Text {
                    width: parent.width
                    elide: Text.ElideMiddle
                    text: side.st.project ? side.st.projectShort : qsTr("Open a folder to start")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }

            Icon {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                name: "chevrons-up-down"
                size: Theme.iconSm
            }
        }
    }

    AbstractButton {
        id: fresh

        visible: !!side.st.project
        x: Theme.space8
        y: picker.y + picker.height + Theme.space8
        width: parent.width - 2 * Theme.space8
        height: Theme.controlLg
        hoverEnabled: true
        Accessible.name: qsTr("New session")
        onClicked: side.act("newSession", {})

        background: Rectangle {
            radius: Theme.radiusSm
            color: fresh.down ? Theme.bg4 : fresh.hovered ? Theme.bg3 : Theme.bg2
            border.color: fresh.hovered || fresh.down ? Theme.bg5 : Theme.lineStrong
        }

        contentItem: Item {
            Icon {
                id: plus

                x: Theme.space8 + 1
                anchors.verticalCenter: parent.verticalCenter
                name: "plus"
            }

            Text {
                anchors.left: plus.right
                anchors.leftMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("New session")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
            }

            Kbd {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space6 + 1
                anchors.verticalCenter: parent.verticalCenter
                text: "Ctrl N"
            }
        }
    }

    Text {
        id: caption

        visible: (side.st.sessions || []).length > 0
        x: Theme.space12
        y: fresh.y + fresh.height + Theme.space12
        text: qsTr("Sessions")
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeCaps
        font.capitalization: Font.AllUppercase
        font.letterSpacing: Theme.capsTracking
    }

    ListView {
        id: list

        objectName: "code-sessions"
        visible: !!side.st.project
        y: caption.y + caption.height + Theme.space6
        width: parent.width
        height: parent.height - y
        clip: true
        model: side.st.sessions || []
        boundsBehavior: Flickable.StopAtBounds

        delegate: AbstractButton {
            id: s

            required property var modelData
            readonly property bool current: modelData.id === side.st.session

            width: list.width
            height: Math.round(28 * Theme.zoom)
            hoverEnabled: true
            onClicked: if (!current)
                side.act("resume", {"id": modelData.id})

            background: Rectangle {
                color: s.current ? Theme.selected : s.hovered ? Theme.hover : "transparent"

                Rectangle {
                    visible: s.current
                    width: 2
                    height: parent.height
                    color: Theme.accent
                }
            }

            contentItem: Item {
                Text {
                    objectName: "session-title"
                    x: Theme.space12
                    // up to its time or its dot, whichever shows, with a gap
                    width: (s.modelData.live ? dot.x : when.x) - x - Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    text: s.modelData.title
                    color: s.current ? Theme.text : Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                StatusDot {
                    id: dot

                    visible: s.modelData.live
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space12
                    anchors.verticalCenter: parent.verticalCenter
                    tone: "busy"
                }

                Text {
                    id: when

                    objectName: "session-when"
                    visible: !s.modelData.live
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space10
                    anchors.verticalCenter: parent.verticalCenter
                    text: s.modelData.when
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }
        }
    }

    PopupMenu {
        id: projectMenu

        minWidth: Math.round(260 * Theme.zoom)

        Repeater {
            model: side.st.projects || []

            MenuRow {
                required property var modelData

                iconName: "folder"
                text: modelData.name
                note: modelData.short
                ticked: modelData.dir === side.st.project
                onClicked: {
                    projectMenu.close();
                    side.act("openProject", {"dir": modelData.dir});
                }
            }
        }

        MenuRule {
            visible: (side.st.projects || []).length > 0
        }

        MenuRow {
            iconName: "folder-open"
            text: qsTr("Open a folder…")
            hint: "Ctrl O"
            onClicked: {
                projectMenu.close();
                side.openFolder();
            }
        }
    }
}
