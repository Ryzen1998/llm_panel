import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Code in a message: its language, Wrap and Copy in a header, then the code coloured by syntect
// beside its line numbers. Long lines scroll sideways unless Wrap is on. Chat's CodeBlock and
// MessageBody (the Code screen, a plan) draw it. In Chat a block that is a whole page, an SVG or a
// diagram has a button that opens it as an artifact.
Rectangle {
    id: b

    property string code
    property string codeHtml
    property string lang
    property bool wrap: false
    property bool copied: false
    // what the block can open as beside the chat ("html", "svg", "mermaid"), or ""
    property string opensAs: ""
    // it's what the pane shows
    property bool shown: false
    readonly property int lines: code.split("\n").length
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

    signal opened

    // the code goes in by Tools.show: while it streams only its new lines are laid out
    property bool made: false
    readonly property string rich: Prose.codeSheet + codeHtml

    function show() {
        Tools.show(body, body.textDocument, rich);
    }

    onRichChanged: if (made)
        show()

    implicitHeight: 2 + head.height + area.height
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
                visible: b.opensAs !== ""
                size: "sm"
                iconSize: Math.round(13 * Theme.zoom)
                iconName: b.opensAs === "svg" ? "shapes" : b.opensAs === "mermaid" ? "share-2" : "app-window"
                text: qsTr("Open as artifact")
                checked: b.shown
                onClicked: b.opened()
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

        // The line numbers, a hundred to a Text, so a line more makes only the last ones again. With
        // Wrap on they are one, spaced as the lines are.
        Repeater {
            model: b.wrap ? 1 : Math.ceil(b.lines / 100)

            Text {
                required property int index
                readonly property int from: index * 100 + 1

                // Qt sets a fixed line's text a pixel lower than the design's pictures do
                y: b.padTop - 1 + index * 100 * Theme.lineHeightCode
                width: Math.round(30 * Theme.zoom)
                textFormat: Text.RichText
                color: Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                text: {
                    if (!b.wrap)
                        return Prose.numbers(from, Math.min(from + 99, b.lines));
                    body.width;
                    body.contentHeight;
                    return b.wrappedNumbers();
                }
            }
        }

        Flickable {
            id: flick

            Component.onCompleted: Tools.sideways(flick)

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
                // (its own width while nothing wraps: given one, Qt lays all of it out twice)
                width: b.wrap ? flick.width - Theme.space12 : undefined
                readOnly: true
                selectByMouse: true
                textFormat: TextEdit.RichText
                wrapMode: b.wrap ? TextEdit.Wrap : TextEdit.NoWrap
                color: Theme.textCode
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSize
                Component.onCompleted: {
                    b.made = true;
                    Tools.aim(body);
                    b.show();
                }
            }

            ScrollBar.horizontal: Scroller {}
        }
    }
}
