import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A code block: its language, Wrap and Copy in a header, then the code coloured by syntect (made
// when the block is first shown) beside its line numbers. Long lines scroll sideways unless Wrap is
// on.
BlockFrame {
    id: b

    required property string code
    required property string codeHtml
    required property string lang
    property bool wrap: false
    property bool copied: false
    readonly property int codeX: Math.round(46 * Theme.zoom)
    readonly property int padTop: Theme.space8
    readonly property int padBottom: Math.round(9 * Theme.zoom)

    // With Wrap on a long line takes several rows, and its number stands at the first: the rows each
    // line takes are read from where the lines start.
    function wrappedNumbers(): string {
        const lines = b.code.split("\n");
        const row = Theme.lineHeightCode;
        let out = "";
        let at = 0;
        let y = body.positionToRectangle(0).y;
        for (let i = 0; i < lines.length; i++) {
            at += lines[i].length + 1;
            const next = i + 1 < lines.length ? body.positionToRectangle(at).y : y + row;
            out += (i > 0 ? "\n" : "") + (i + 1) + "\n".repeat(Math.max(0, Math.round((next - y) / row) - 1));
            y = next;
        }
        return Prose.numbered(out);
    }

    below: Theme.blockGap + 1
    lastBelow: Theme.blockGap + 1
    contentHeight: box.height
    // a reused row starts as a new one
    ListView.onReused: {
        wrap = false;
        copied = false;
    }

    Rectangle {
        id: box

        width: parent.width
        height: 2 + head.height + area.height
        radius: Theme.radius
        color: Theme.inset
        border.color: Theme.lineStrong

        Rectangle {
            id: head

            x: 1
            y: 1
            width: parent.width - 2
            height: Theme.subBarHeight
            topLeftRadius: Theme.radius - 1
            topRightRadius: Theme.radius - 1
            color: Theme.bg2

            Text {
                x: Theme.space12
                anchors.verticalCenter: parent.verticalCenter
                text: b.lang !== "" ? b.lang : qsTr("text")
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeCaps
                font.capitalization: Font.AllUppercase
                font.letterSpacing: Theme.capsTracking
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space4
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space2

                Row {
                    visible: b.copied
                    anchors.verticalCenter: parent.verticalCenter
                    rightPadding: Theme.space4
                    spacing: Math.round(5 * Theme.zoom)

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "check"
                        size: Math.round(11 * Theme.zoom)
                        color: Theme.ok
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("copied")
                        color: Theme.ok
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }

                IconButton {
                    size: "sm"
                    iconSize: Math.round(13 * Theme.zoom)
                    iconName: "wrap-text"
                    text: b.wrap ? qsTr("Don't wrap long lines") : qsTr("Wrap long lines")
                    checked: b.wrap
                    onClicked: b.wrap = !b.wrap
                }

                IconButton {
                    size: "sm"
                    iconSize: Math.round(13 * Theme.zoom)
                    iconName: "copy"
                    text: qsTr("Copy")
                    onClicked: {
                        Tools.copy(b.code);
                        b.copied = true;
                        copiedTimer.restart();
                    }
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }

            Timer {
                id: copiedTimer

                interval: 1500
                onTriggered: b.copied = false
            }
        }

        Item {
            id: area

            x: 1
            y: 1 + head.height
            width: parent.width - 2
            height: b.padTop + body.height + b.padBottom

            Text {
                // Qt sets a fixed line's text a pixel lower than the design's pictures do
                y: b.padTop - 1
                width: Math.round(30 * Theme.zoom)
                textFormat: Text.RichText
                color: Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                text: {
                    if (!b.wrap)
                        return Prose.numbers(b.code.split("\n").length);
                    body.width;
                    body.contentHeight;
                    return b.wrappedNumbers();
                }
            }

            Flickable {
                id: flick

                x: b.codeX
                width: parent.width - b.codeX
                height: parent.height
                clip: true
                contentWidth: b.wrap ? width : body.width + Theme.space12
                contentHeight: height
                flickableDirection: Flickable.HorizontalFlick
                boundsBehavior: Flickable.StopAtBounds
                // dragging selects the code; the wheel, a touchpad and the bar scroll it
                acceptedButtons: Qt.NoButton

                TextEdit {
                    id: body

                    y: b.padTop - 1
                    width: b.wrap ? flick.width - Theme.space12 : implicitWidth
                    readOnly: true
                    selectByMouse: true
                    textFormat: TextEdit.RichText
                    wrapMode: b.wrap ? TextEdit.Wrap : TextEdit.NoWrap
                    color: Theme.textCode
                    selectionColor: Theme.selection
                    selectedTextColor: Theme.text
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSize
                    text: Prose.codeSheet + b.codeHtml
                }

                ScrollBar.horizontal: Scroller {}
            }
        }
    }
}
