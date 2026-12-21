import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A picture as large as the window allows (never larger than it is), over the scrim: one sent with
// a message, or one waiting in a composer. A click anywhere or Esc closes it. The design has no
// picture of it: the scrim and the edge are the dialogs' own.
Popup {
    id: d

    property string source: ""

    function show(src: string) {
        if (src === "")
            return;
        source = src;
        open();
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.max(1, Math.round(img.implicitWidth * k))
    height: Math.max(1, Math.round(img.implicitHeight * k))
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutside
    onClosed: source = ""

    readonly property real k: img.implicitWidth > 0 ? Math.min(1, (parent.width - 2 * Theme.space32) / img.implicitWidth, (parent.height - 2 * Theme.space32) / img.implicitHeight) : 1

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Rectangle {
        color: Theme.bg1
    }

    contentItem: Item {
        Image {
            id: img

            anchors.fill: parent
            source: d.source
            fillMode: Image.PreserveAspectFit
            smooth: true
            mipmap: true
            Accessible.name: qsTr("The picture, large")
        }

        // the edge, so a dark picture stands off the scrim
        Rectangle {
            anchors.fill: parent
            color: "transparent"
            border.color: Theme.lineStrong
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: d.close()
        }
    }
}
