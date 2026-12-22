import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The model server's log (the egui app's Server log, Ctrl+L): its last 400 lines, read again every
// second while it is open, staying at the end unless scrolled up. The design has no picture of it:
// it is the kit's dialog (AskDialog's header and buttons), wide enough for a log's lines, with the
// text in mono on the well (bg1), as output reads elsewhere.
Popup {
    id: d

    property string text: ""
    readonly property alias view: view

    function show() {
        d.text = "";
        refresh();
        open();
    }

    function refresh() {
        const end = view.atEnd || d.text === "";
        const t = Backend.serverLog();
        if (t === d.text)
            return;
        d.text = t;
        if (end)
            Qt.callLater(view.toEnd);
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Math.round(760 * Theme.zoom), parent.width - 2 * Theme.space32)
    height: Math.min(Math.round(560 * Theme.zoom), parent.height - 2 * Theme.space32)
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    onOpened: done.forceActiveFocus(Qt.TabFocusReason)

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
    }

    Timer {
        interval: 1000
        repeat: true
        running: d.opened
        onTriggered: d.refresh()
    }

    contentItem: Item {
        Item {
            id: head

            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Row {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    name: "scroll-text"
                    size: Theme.iconSm
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Server log")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: !Backend.remote
                    text: [Backend.modelName, Backend.engine, Backend.serverAddress].filter(s => s !== "").join(" · ")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            IconButton {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                iconName: "x"
                text: qsTr("Close")
                onClicked: d.close()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Rectangle {
            x: Theme.space16
            y: head.height + Theme.space16
            width: parent.width - 2 * Theme.space16
            height: foot.y - y
            radius: Theme.radius
            color: Theme.bg1
            border.color: Theme.line

            Flickable {
                id: view

                readonly property bool atEnd: contentHeight <= height || contentY >= contentHeight - height - 2

                function toEnd() {
                    contentY = Math.max(0, contentHeight - height);
                }

                anchors.fill: parent
                anchors.margins: 1
                clip: true
                contentWidth: width
                contentHeight: log.height
                boundsBehavior: Flickable.StopAtBounds

                ScrollBar.vertical: Scroller {}

                TextEdit {
                    id: log

                    Component.onCompleted: Tools.aim(log)

                    width: view.width
                    padding: Theme.space12
                    readOnly: true
                    selectByMouse: true
                    wrapMode: TextEdit.WrapAnywhere
                    textFormat: TextEdit.PlainText
                    text: d.text !== "" ? d.text : Backend.remote ? qsTr("This profile's model runs elsewhere: its server keeps its own log.") : qsTr("Nothing yet: the log starts when the model does.")
                    color: d.text !== "" ? Theme.textDim : Theme.textMuted
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.text
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                }
            }
        }

        Item {
            id: foot

            y: parent.height - height
            width: parent.width
            height: Theme.controlLg + 2 * Theme.space16

            Text {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                width: buttons.x - x - Theme.space16
                elide: Text.ElideMiddle
                text: qsTr("%1 · the last 400 lines").arg(Backend.serverLogFile())
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            Row {
                id: buttons

                anchors.right: parent.right
                anchors.rightMargin: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                PushButton {
                    iconName: "copy"
                    text: qsTr("Copy all")
                    enabled: d.text !== ""
                    onClicked: Tools.copy(d.text)
                }

                PushButton {
                    id: done

                    kind: "primary"
                    text: qsTr("Close")
                    onClicked: d.close()
                }
            }
        }
    }
}
