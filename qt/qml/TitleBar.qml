import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import LlmPanel

// Our title bar. Dragging its empty part moves the window and a double click maximises it; both
// go through the compositor (startSystemMove), so they behave like the system's own. The window
// buttons sit on the right.
Rectangle {
    id: bar

    required property Window window
    property string title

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

    RowLayout {
        anchors.fill: parent
        anchors.leftMargin: 12
        spacing: 10

        Image {
            source: "image://lp/icon"
            sourceSize.width: 18
            sourceSize.height: 18
            Layout.preferredWidth: 18
            Layout.preferredHeight: 18
        }

        Label {
            text: "LLM Panel"
            color: Theme.text
            font.weight: Font.DemiBold
        }

        Label {
            text: bar.title
            color: Theme.textDim
            elide: Text.ElideRight
            visible: text !== ""
            Layout.fillWidth: true
        }

        Item {
            Layout.fillWidth: true
            visible: bar.title === ""
        }

        Row {
            Layout.fillHeight: true

            WindowButton {
                kind: "min"
                height: bar.height
                onClicked: bar.window.showMinimized()
            }

            WindowButton {
                kind: bar.window.visibility === Window.Maximized ? "restore" : "max"
                height: bar.height
                onClicked: bar.toggleMaximized()
            }

            WindowButton {
                kind: "close"
                height: bar.height
                onClicked: bar.window.close()
            }
        }
    }
}
