import QtQuick
import LlmPanel

// A reply's text: one block of Markdown made into rich text by the Rust side (a paragraph, a
// heading, a list, a table, a quote or a rule). Links open in the browser only on a click (and only
// http, https and mailto). While the reply is being written, an accent caret stands at its end.
BlockFrame {
    id: b

    required property string html
    readonly property bool heading: html.startsWith("<h") && !rule
    readonly property bool quote: html.startsWith("<blockquote")
    readonly property bool rule: html.startsWith("<hr")
    readonly property bool table: html.startsWith("<table")
    readonly property bool list: html.startsWith("<ul") || html.startsWith("<ol")
    // where the lines under a table's rows go (Prose.table says why they are laid over the text)
    readonly property int columns: table ? (html.match(/<th /g) || []).length : 0
    readonly property var rowEnds: {
        body.text;
        body.width;
        body.contentHeight;
        return table ? Prose.rowEnds(body, columns) : [];
    }
    // the caret shows where the next word will come
    readonly property bool writing: streaming && last

    contentHeight: rule ? 1 : html === "" ? Theme.lineHeightProse : body.height
    // the design's margins collapse with the block before: a heading has 14 over it (5 more than a
    // paragraph leaves), a table nothing of its own
    above: rule ? Theme.space4 : heading && !first ? Math.round(5 * Theme.zoom) : 0
    below: rule ? Theme.blockGap + Theme.space4 : heading ? Theme.space4 : table ? Theme.blockGap + 1 : Theme.blockGap - 1
    lastBelow: table ? Theme.blockGap + 1 : 0

    Rectangle {
        visible: b.rule
        width: parent.width
        height: 1
        color: Theme.line
    }

    // a quote's bar; the Rust side already sets the words 14 px in
    Rectangle {
        visible: b.quote
        width: 2
        height: parent.height
        color: Theme.lineStrong
    }

    TextEdit {
        id: body

        visible: !b.rule
        // Qt sets a fixed line's text a pixel lower than the design's pictures do
        y: -1
        width: parent.width
        readOnly: true
        selectByMouse: true
        textFormat: TextEdit.RichText
        wrapMode: TextEdit.Wrap
        color: Theme.textProse
        selectionColor: Theme.selection
        selectedTextColor: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeProse
        text: b.html !== "" ? Prose.sheet + (b.table ? Prose.table(b.html) : b.list ? Prose.list(b.html) : b.html) : ""
        onLinkActivated: link => Backend.openLink(link)

        HoverHandler {
            cursorShape: parent.hoveredLink !== "" ? Qt.PointingHandCursor : Qt.IBeamCursor
        }
    }

    Repeater {
        model: b.rowEnds

        Rectangle {
            required property real modelData
            required property int index

            y: body.y + modelData
            width: Math.min(body.contentWidth, body.width)
            height: 1
            color: index === 0 ? Theme.lineStrong : Theme.line
        }
    }

    Rectangle {
        // where the text ends now; it moves as the text grows
        readonly property rect end: {
            body.text;
            body.width;
            body.contentHeight;
            return b.html !== "" ? body.positionToRectangle(body.length) : Qt.rect(0, 0, 0, Theme.lineHeightProse);
        }

        visible: b.writing && !b.rule
        x: b.html !== "" ? end.x + Theme.space2 : 0
        y: body.y + end.y + Math.round((end.height - height) / 2)
        width: Math.round(7 * Theme.zoom)
        height: Math.round(15 * Theme.zoom)
        radius: 1
        color: Theme.accent
    }
}
