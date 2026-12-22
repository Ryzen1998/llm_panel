import QtQuick
import LlmPanel

// A model's reasoning: dim, with a rule at its left.
Item {
    id: t

    property string text

    implicitHeight: words.height

    Rectangle {
        width: 2
        height: words.height
        radius: 1
        color: Theme.lineStrong
    }

    Text {
        id: words

        x: Theme.space12
        width: parent.width - x
        text: t.text
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        lineHeight: Math.round(19 * Theme.zoom)
        lineHeightMode: Text.FixedHeight
    }
}
