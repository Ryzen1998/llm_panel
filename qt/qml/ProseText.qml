import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One block of a message's words: a paragraph, a heading, a list, a table, a quote or a rule, made
// into rich text by the Rust side (qt/src/markdown.rs). Chat's TextBlock and UserBlock and
// MessageBody (the Code screen, a plan, a summary) all draw it, so words look the same everywhere.
// Links open in the browser only on a click (and only http, https and mailto). A table wider than
// its place keeps its columns readable and scrolls sideways.
Item {
    id: b

    property string html
    // the words are the user's, as written: no Markdown but `code`
    property bool plain: false
    // more is on its way: an accent caret stands where the next word will come
    property bool writing: false
    property color ink: Theme.textProse
    readonly property bool heading: !plain && html.startsWith("<h") && !rule
    readonly property bool quote: !plain && html.startsWith("<blockquote")
    readonly property bool rule: !plain && html.startsWith("<hr")
    readonly property bool table: !plain && html.startsWith("<table")
    readonly property bool list: !plain && (html.startsWith("<ul") || html.startsWith("<ol"))
    // the design's margins collapse with the block before: a heading has 14 over it (5 more than a
    // paragraph leaves), a table nothing of its own
    readonly property int above: rule ? Theme.space4 : heading ? Math.round(5 * Theme.zoom) : 0
    readonly property int below: rule ? Theme.blockGap + Theme.space4 : heading ? Theme.space4 : table ? Theme.blockGap + 1 : Theme.blockGap - 1
    readonly property int lastBelow: table ? Theme.blockGap + 1 : 0
    // where the lines under a table's rows go (Prose.table says why they are laid over the text)
    readonly property int columns: table ? (html.match(/<th /g) || []).length : 0
    // where inline code stands, for the chips behind it. Both are looked up once the words are laid
    // out (`place`), and only the marks that moved are touched: a long table has hundreds
    property var rowEnds: []
    property var chips: []
    // the words as Qt shows them; they go in by Tools.show, which doesn't have Qt write out the
    // block it has to compare it
    readonly property string rich: html === "" ? "" : plain ? Prose.plain(html) : Prose.sheet + (table ? Prose.table(html) : list ? Prose.list(html) : html)
    property bool made: false
    // while the words go in, the table's width follows and lays them out again: `place` waits
    property bool laying: false
    // a table takes the width its words ask for, up to its place; past that each column keeps
    // enough for a few words and for its longest one, and the table scrolls. (`natural` and
    // `least` are set from the text's layout, not bound to it: the width it gets depends on them)
    property real natural: 0
    property real least: 0
    readonly property real tableWidth: !table ? 0 : natural <= width ? width : Math.max(width, least, Math.min(natural, columns * Math.round(170 * Theme.zoom)))
    readonly property bool wide: table && tableWidth > width + 1

    function measure() {
        if (table && body.contentWidth > body.width + 1)
            least = Math.ceil(body.contentWidth);
    }

    function show() {
        laying = true;
        Tools.show(body, body.textDocument, rich);
        laying = false;
        place();
    }

    function place() {
        if (laying || !made)
            return;
        const ends = table ? Prose.rowEnds(body, columns) : [];
        fit(lines, ends.length);
        for (let i = 0; i < ends.length; i++)
            if (ends[i] !== rowEnds[i])
                rows.itemAt(i).y = ends[i];
        rowEnds = ends;
        const now = html.includes("&nbsp;<code") ? Prose.chips(body) : [];
        fit(marks, now.length);
        for (let i = 0; i < now.length; i++)
            if (i >= chips.length || now[i] !== chips[i]) {
                const chip = back.itemAt(i);
                chip.x = now[i].x;
                chip.y = now[i].y;
                chip.width = now[i].width;
                chip.height = now[i].height;
            }
        chips = now;
    }

    // one entry a mark, so that only those that come or go are made or dropped
    function fit(model: ListModel, n: int) {
        if (model.count > n)
            model.remove(n, model.count - n);
        while (model.count < n)
            model.append({});
    }

    ListModel {
        id: lines
    }

    ListModel {
        id: marks
    }

    onHtmlChanged: if (least > 0)
        least = 0
    onRichChanged: if (made)
        show()
    onWidthChanged: if (table) {
        least = 0;
        Qt.callLater(measure);
    }

    implicitHeight: rule ? 1 : html === "" ? Theme.lineHeightProse : body.height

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

    Item {
        id: view

        width: parent.width
        height: parent.height
        clip: b.wide
        onClipChanged: Tools.sideways(view)

        Item {
            x: sideways.item ? -Math.round(sideways.item.position * b.tableWidth) : 0
            // Qt sets a fixed line's text a pixel lower than the design's pictures do
            y: -1
            width: b.table ? b.tableWidth : parent.width

            Repeater {
                id: back

                model: marks

                Rectangle {
                    radius: Theme.radiusXs
                    color: Theme.bg3
                    border.color: Theme.line
                }
            }

            TextEdit {
                id: body

                visible: !b.rule
                width: parent.width
                readOnly: true
                selectByMouse: true
                textFormat: TextEdit.RichText
                wrapMode: b.table ? TextEdit.WordWrap : TextEdit.Wrap
                color: b.ink
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeProse
                Component.onCompleted: {
                    b.made = true;
                    Tools.aim(body);
                    b.show();
                }
                onWidthChanged: b.place()
                onContentHeightChanged: b.place()
                onImplicitWidthChanged: if (b.table)
                    b.natural = implicitWidth
                onContentWidthChanged: b.measure()
                onSelectedTextChanged: if (b.table)
                    Tools.redraw(body)
                onLinkActivated: link => Backend.openLink(link)

                HoverHandler {
                    cursorShape: parent.hoveredLink !== "" ? Qt.PointingHandCursor : Qt.IBeamCursor
                }
            }

            Repeater {
                id: rows

                model: lines

                Rectangle {
                    required property int index

                    width: Math.min(body.contentWidth, body.width)
                    height: 1
                    color: index === 0 ? Theme.lineStrong : Theme.line
                }
            }
        }
    }

    Loader {
        id: sideways

        active: b.wide
        y: b.height - 1
        width: parent.width

        sourceComponent: Scroller {
            id: bar

            orientation: Qt.Horizontal
            size: b.width / b.tableWidth
            policy: ScrollBar.AlwaysOn

            // a touchpad, a tilting wheel, or the wheel with Shift
            WheelHandler {
                parent: b
                orientation: Qt.Horizontal
                acceptedDevices: PointerDevice.Mouse | PointerDevice.TouchPad
                onWheel: event => {
                    const by = event.pixelDelta.x !== 0 ? event.pixelDelta.x : event.angleDelta.x / 2;
                    bar.position = Math.max(0, Math.min(1 - bar.size, bar.position - by / b.tableWidth));
                }
            }
        }
    }

    Loader {
        active: b.writing && !b.rule

        sourceComponent: Rectangle {
            // where the text ends now; it moves as the text grows
            readonly property rect end: {
                body.width;
                body.contentHeight;
                return b.html !== "" ? body.positionToRectangle(body.length) : Qt.rect(0, 0, 0, Theme.lineHeightProse);
            }

            x: b.html !== "" ? end.x + Theme.space2 : 0
            y: -1 + end.y + Math.round((end.height - height) / 2)
            width: Math.round(7 * Theme.zoom)
            height: Math.round(15 * Theme.zoom)
            radius: 1
            color: Theme.accent
        }
    }
}
