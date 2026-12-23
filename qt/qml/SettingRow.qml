import QtQuick
import LlmPanel

// A setting (design/system/SPEC.md, "Setting row"): its name, a line on what it does, and its
// controls at the right, 50 high at least with a line under it; `stacked` puts the controls under
// the words, the row's full width (the system prompt). A setting that doesn't apply now stays in
// place, faint, and says why (`why`). While Settings' search has words, a row without them hides.
Item {
    id: row

    property string label
    property string desc
    // a remark under it, in plain words also where `desc` is a value (`mono`)
    property string note
    // more words the search finds it by
    property string words: ""
    // the setting doesn't apply now: why
    property string why: ""
    property bool rule: true
    property bool mono: false
    property bool stacked: false
    property int minHeight: Math.round(50 * Theme.zoom)
    default property alias controls: box.data
    readonly property bool hit: SettingsSearch.shows(row, [label, desc, note, words])

    visible: hit
    width: parent ? parent.width : 0
    implicitHeight: stacked ? texts.implicitHeight + Theme.space8 + box.height + 2 * Theme.space12 + 1 : Math.max(minHeight, texts.implicitHeight + 2 * Theme.space8) + 1

    Column {
        id: texts

        y: row.stacked ? Theme.space12 : Math.round((row.height - 1 - height) / 2)
        width: row.width - (!row.stacked && box.width > 0 ? box.width + Theme.space24 : 0)
        spacing: Math.round(3 * Theme.zoom)

        Text {
            width: parent.width
            text: row.label
            elide: Text.ElideRight
            color: row.why !== "" ? Theme.textFaint : Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        Text {
            visible: text !== ""
            width: parent.width
            text: row.why !== "" ? row.why : row.desc
            // (a value on one line loses its middle; wrapped, it would lose its end without a sign)
            wrapMode: row.mono && row.why === "" ? Text.NoWrap : Text.Wrap
            maximumLineCount: row.mono && row.why === "" ? 1 : 4
            elide: row.mono && row.why === "" ? Text.ElideMiddle : Text.ElideRight
            color: Theme.textMuted
            font.family: row.mono && row.why === "" ? Theme.monoFamily : Theme.fontFamily
            font.pixelSize: row.mono && row.why === "" ? Theme.monoSizeSmall : Theme.fontSizeSmall
            font.wordSpacing: row.mono && row.why === "" ? Theme.monoWordSpacing : 0
        }

        Text {
            visible: text !== ""
            width: parent.width
            text: row.why !== "" ? "" : row.note
            wrapMode: Text.Wrap
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }

    Row {
        id: box

        x: row.stacked ? 0 : row.width - width
        y: row.stacked ? texts.y + texts.height + Theme.space8 : Math.round((row.height - 1 - height) / 2)
        width: row.stacked ? row.width : implicitWidth
        spacing: Theme.space12
        enabled: row.why === ""
    }

    Rectangle {
        visible: row.rule
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
