import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Where a message is written: Enter sends, Shift+Enter starts a new line; Stop while a reply
// streams. The line under it says how the reply is going.
Rectangle {
    id: c

    property bool streaming: false
    property string status: ""

    signal send(string text)
    signal stop

    function submit() {
        const t = input.text.trim();
        if (t === "" || streaming)
            return;
        send(t);
        input.text = "";
    }

    implicitHeight: box.height + statusLine.height + 18
    color: Theme.bg

    Rectangle {
        id: box

        x: Math.round((c.width - width) / 2)
        y: 8
        width: Math.max(200, Math.min(Theme.contentWidth, c.width - 2 * Theme.pagePadding))
        height: Math.min(180, Math.max(48, input.implicitHeight + 12))
        radius: 12
        color: Theme.surface
        border.color: input.activeFocus ? Theme.accentDim : Theme.border

        ScrollView {
            anchors.left: parent.left
            anchors.right: action.left
            anchors.top: parent.top
            anchors.bottom: parent.bottom
            anchors.margins: 6

            TextArea {
                id: input

                placeholderText: qsTr("Message — Enter to send, Shift+Enter for a new line")
                placeholderTextColor: Theme.textDim
                wrapMode: TextArea.Wrap
                color: Theme.text
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                background: null
                Keys.onPressed: event => {
                    if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                        c.submit();
                        event.accepted = true;
                    }
                }
            }
        }

        Button {
            id: action

            anchors.right: parent.right
            anchors.rightMargin: 8
            anchors.verticalCenter: parent.verticalCenter
            text: c.streaming ? qsTr("Stop") : qsTr("Send")
            enabled: c.streaming || input.text.trim() !== ""
            onClicked: c.streaming ? c.stop() : c.submit()
        }
    }

    Label {
        id: statusLine

        x: box.x + 4
        anchors.top: box.bottom
        anchors.topMargin: 4
        text: c.status
        color: Theme.textDim
        font.pixelSize: Theme.fontSizeSmall
    }
}
