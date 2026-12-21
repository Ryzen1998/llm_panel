import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Search in this chat (Ctrl+F): the rows whose words hold what is typed, one at a time, lit in the
// chat. Enter or ↓ goes to the next, Shift+Enter or ↑ to the one before, Esc closes. It starts
// from the middle of what is in view.
Floating {
    id: bar

    required property MessageModel model
    required property ChatView view
    // the rows found, and which of them is shown (-1 for none)
    property var rows: []
    property int at: -1

    signal closed

    function show() {
        visible = true;
        field.forceActiveFocus();
        field.selectAll();
        if (field.text !== "")
            search();
    }

    // (tests) types into the field and searches at once
    function type(words: string) {
        field.text = words;
        typing.stop();
        search();
    }

    function hide() {
        if (!visible)
            return;
        visible = false;
        rows = [];
        at = -1;
        view.findRow = -1;
        closed();
    }

    function search() {
        rows = field.text.trim() === "" ? [] : JSON.parse(model.find(field.text));
        if (rows.length === 0) {
            go(-1);
            return;
        }
        const mid = view.indexAt(view.width / 2, view.contentY + view.height / 2);
        const next = rows.findIndex(r => r >= mid);
        go(mid < 0 || next < 0 ? rows.length - 1 : next);
    }

    function go(i: int) {
        at = i;
        view.findRow = i >= 0 ? rows[i] : -1;
        if (i >= 0)
            view.showRow(rows[i]);
    }

    function step(by: int) {
        if (rows.length > 0)
            go((at + by + rows.length) % rows.length);
    }

    level: "popup"
    visible: false

    Timer {
        id: typing

        interval: 150
        onTriggered: bar.search()
    }

    Row {
        spacing: Theme.space4

        Field {
            id: field

            width: Math.round(220 * Theme.zoom)
            iconName: "search"
            placeholderText: qsTr("Search in this chat")
            Accessible.name: qsTr("Search in this chat")
            onTextChanged: typing.restart()
            Keys.onPressed: event => {
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    if (typing.running) {
                        typing.stop();
                        bar.search();
                    } else {
                        bar.step(event.modifiers & Qt.ShiftModifier ? -1 : 1);
                    }
                    event.accepted = true;
                } else if (event.key === Qt.Key_Down) {
                    bar.step(1);
                    event.accepted = true;
                } else if (event.key === Qt.Key_Up) {
                    bar.step(-1);
                    event.accepted = true;
                } else if (event.key === Qt.Key_Escape) {
                    bar.hide();
                    event.accepted = true;
                }
            }
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.round(64 * Theme.zoom)
            horizontalAlignment: Text.AlignHCenter
            text: field.text.trim() === "" ? "" : bar.rows.length === 0 ? qsTr("none") : qsTr("%1 of %2").arg(bar.at + 1).arg(bar.rows.length)
            color: bar.rows.length === 0 && field.text.trim() !== "" ? Theme.warn : Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            iconName: "chevron-up"
            text: qsTr("The one before")
            hint: "Shift ↵"
            enabled: bar.rows.length > 1
            onClicked: bar.step(-1)
        }

        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            iconName: "chevron-down"
            text: qsTr("The next one")
            hint: "↵"
            enabled: bar.rows.length > 1
            onClicked: bar.step(1)
        }

        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            iconName: "x"
            text: qsTr("Close")
            hint: "Esc"
            onClicked: bar.hide()
        }
    }
}
