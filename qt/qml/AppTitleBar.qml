import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// An installed app's title bar: its icon and name where LLM Panel's has the mark and its name, the
// app's menu, the window buttons. Dragging its empty part moves the window and a double click
// maximises it, through the compositor, like the main window's. A globe after the name while the
// app can use the internet. Its last pixel row is the line under it.
Rectangle {
    id: bar

    required property Window window
    property string name
    property bool online: false
    readonly property bool active: window.active
    readonly property alias menuButton: more

    signal menuRequested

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

        AppIcon {
            anchors.verticalCenter: parent.verticalCenter
            name: bar.name
            size: Math.round(18 * Theme.zoom)
            opacity: bar.active ? 1 : 0.5
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, bar.width - Math.round(260 * Theme.zoom))
            text: bar.name
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: bar.active ? Theme.textDim : Theme.textFaint
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        Item {
            anchors.verticalCenter: parent.verticalCenter
            visible: bar.online
            width: Math.round(13 * Theme.zoom)
            height: width

            Icon {
                name: "globe"
                size: parent.width
                color: bar.active ? Theme.textMuted : Theme.textFaint
            }

            HoverHandler {
                id: globeHover
            }

            Tip {
                text: qsTr("This app can use the internet")
                visible: globeHover.hovered
            }
        }
    }

    Row {
        anchors.right: parent.right
        height: bar.height - 1

        IconButton {
            id: more

            anchors.verticalCenter: parent.verticalCenter
            size: "sm"
            iconName: "ellipsis"
            text: qsTr("Menu")
            checked: false
            onClicked: bar.menuRequested()
        }

        Item {
            width: Theme.space8
            height: 1
        }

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
