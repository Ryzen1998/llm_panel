import QtQuick
import LlmPanel

// A field in a form dialog: its name at the left, the control filling the rest, and a muted line
// under it when there is something to say (`note`). A field that can't change now is faint.
Item {
    id: r

    property string label
    property string note: ""
    property int labelWidth: Math.round(112 * Theme.zoom)
    default property alias control: box.data

    width: parent ? parent.width : 0
    implicitHeight: box.height + (note !== "" ? noteText.implicitHeight + Theme.space4 : 0)

    Text {
        width: r.labelWidth - Theme.space12
        height: Theme.control
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        text: r.label
        color: r.enabled ? Theme.textDim : Theme.textFaint
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    Item {
        id: box

        x: r.labelWidth
        width: r.width - r.labelWidth
        height: Math.max(Theme.control, childrenRect.height)
    }

    Text {
        id: noteText

        x: r.labelWidth
        y: box.height + Theme.space4
        width: box.width
        visible: r.note !== ""
        text: r.note
        wrapMode: Text.Wrap
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }
}
