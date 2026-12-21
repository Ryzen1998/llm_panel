pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The models agents may choose: one line per model with a switch each; together they are one
// setting. `lines` are plain values, { name, meta, on, state }:
//   state  "" | "locked" (the last one on while agents choose: it stays on and says "at least
//          one") | "gone" (on, but no longer offered: it says so, and leaves the list once off)
// `flipped(index, on)` when a switch is pressed; the lines are the row's to change.
Rectangle {
    id: list

    property var lines: []
    // nothing here can be changed
    property bool off: false
    readonly property real lineHeight: Math.round(32 * Theme.zoom)

    signal flipped(index: int, on: bool)

    implicitHeight: lines.length > 0 ? lines.length * lineHeight + (lines.length - 1) + 2 : Math.round(36 * Theme.zoom) + 2
    radius: Theme.radius
    color: Theme.bg1
    border.color: Theme.line

    Text {
        x: Theme.space10 + 1
        anchors.verticalCenter: parent.verticalCenter
        visible: list.lines.length === 0
        text: qsTr("The agent has no models to offer now.")
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
    }

    Column {
        x: 1
        y: 1
        width: parent.width - 2
        spacing: 1

        Repeater {
            // by their number, so a line and its switch stay (and keep the keyboard) when a switch flips
            model: list.lines.length

            delegate: Item {
                id: line

                required property int index
                readonly property var entry: list.lines[index] || ({})
                readonly property string mark: entry.state || ""

                width: parent ? parent.width : 0
                height: list.lineHeight

                // the hairline under every line but the last
                Rectangle {
                    y: parent.height
                    width: parent.width
                    height: 1
                    visible: line.index < list.lines.length - 1
                    color: Theme.line
                }

                Row {
                    x: Theme.space10
                    width: flip.x - x - Theme.space10
                    height: parent.height
                    spacing: Theme.space10
                    clip: true

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, parent.width - (meta.visible ? Math.min(meta.implicitWidth, parent.width / 2) + parent.spacing : 0) - (note.visible ? note.implicitWidth + parent.spacing : 0))
                        text: line.entry.name
                        color: list.off ? Theme.textFaint : line.mark === "gone" ? Theme.textMuted : Theme.text
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }

                    Text {
                        id: meta

                        anchors.verticalCenter: parent.verticalCenter
                        visible: text !== ""
                        text: line.entry.meta || ""
                        color: list.off ? Theme.textFaint : Theme.textMuted
                        textFormat: Text.PlainText
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }

                    Text {
                        id: note

                        anchors.verticalCenter: parent.verticalCenter
                        visible: text !== ""
                        text: line.mark === "gone" ? qsTr("not offered now") : line.mark === "locked" ? qsTr("at least one") : ""
                        color: line.mark === "gone" ? Theme.warn : Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }
                }

                Toggle {
                    id: flip

                    x: parent.width - width - Theme.space10
                    anchors.verticalCenter: parent.verticalCenter
                    enabled: !list.off && line.mark !== "locked"
                    checked: line.entry.on
                    Accessible.name: line.entry.name
                    // the switch shows what the row says, not what was pressed
                    onClicked: {
                        const want = !line.entry.on;
                        checked = Qt.binding(() => line.entry.on);
                        list.flipped(line.index, want);
                    }
                }
            }
        }
    }
}
