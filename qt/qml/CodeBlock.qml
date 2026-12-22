import QtQuick
import LlmPanel

// A code block of a message in Chat: a reply's, or one the user wrote (`mine`). Its colours are
// made when it's first shown.
BlockFrame {
    id: b

    required property string code
    required property string codeHtml
    required property string lang
    required property bool mine
    required property string opensAs
    // this is what the pane shows (the list says so)
    property bool shown: false

    signal open(int row)

    user: mine
    below: Theme.blockGap + 1
    lastBelow: Theme.blockGap + 1
    contentHeight: box.height
    // a reused row starts as a new one
    ListView.onReused: {
        box.wrap = false;
        box.copied = false;
    }

    CodeBox {
        id: box

        width: parent.width
        code: b.code
        codeHtml: b.codeHtml
        lang: b.lang
        opensAs: Backend.webengine ? b.opensAs : ""
        shown: b.shown
        onOpened: b.open(b.index)
    }
}
