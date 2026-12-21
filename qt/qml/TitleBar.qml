import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Our title bar: the mark and the app's name, the search-and-commands field in the middle, the window
// buttons on the right. Dragging its empty part moves the window and a double click maximises it;
// both go through the compositor (startSystemMove), so they behave like the system's own. Its last
// pixel row is the line under it.
Rectangle {
    id: bar

    required property Window window
    // the foundation's property; Graphite shows the chat's title in the pane header, not here
    property string title
    // setup has nothing to search
    property bool search: true
    readonly property bool active: window.active

    signal searchRequested

    function toggleMaximized() {
        if (window.visibility === Window.Maximized)
            window.showNormal();
        else
            window.showMaximized();
    }

    implicitHeight: Theme.titleBarHeight
    color: Theme.titleBar

    DragHandler {
        target: null
        onActiveChanged: if (active)
            bar.window.startSystemMove()
    }

    TapHandler {
        acceptedButtons: Qt.LeftButton
        onDoubleTapped: bar.toggleMaximized()
    }

    Row {
        x: Theme.space12
        height: bar.height - 1
        spacing: Math.round(9 * Theme.zoom)

        Mark {
            anchors.verticalCenter: parent.verticalCenter
            dim: !bar.active
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: "LLM Panel"
            color: bar.active ? Theme.textDim : Theme.textFaint
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }
    }

    AbstractButton {
        id: field

        visible: bar.search
        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.round((bar.height - 1 - height) / 2)
        width: Math.min(Math.round(400 * Theme.zoom), bar.width - 2 * Math.round(190 * Theme.zoom))
        height: Theme.control
        hoverEnabled: true
        focusPolicy: Qt.NoFocus
        Accessible.name: qsTr("Search chats or run a command")
        onClicked: bar.searchRequested()

        background: Rectangle {
            radius: Theme.radiusSm
            color: Theme.bg2
            border.color: field.hovered ? Theme.bg5 : Theme.lineStrong
        }

        contentItem: Item {
            Icon {
                id: glass

                x: Math.round(9 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                name: "search"
                size: Theme.iconSm
                color: label.color
            }

            Text {
                id: label

                anchors.left: glass.right
                anchors.leftMargin: Theme.space8
                anchors.right: key.left
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Search chats or run a command")
                elide: Text.ElideRight
                color: !bar.active ? Theme.textFaint : field.hovered ? Theme.textDim : Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Kbd {
                id: key

                anchors.right: parent.right
                anchors.rightMargin: Theme.space4
                anchors.verticalCenter: parent.verticalCenter
                text: "Ctrl K"
            }
        }
    }

    Row {
        anchors.right: parent.right
        height: bar.height - 1

        WindowButton {
            kind: "min"
            height: parent.height
            onClicked: bar.window.showMinimized()
        }

        WindowButton {
            kind: bar.window.visibility === Window.Maximized ? "restore" : "max"
            height: parent.height
            onClicked: bar.toggleMaximized()
        }

        WindowButton {
            kind: "close"
            height: parent.height
            onClicked: bar.window.close()
        }
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
