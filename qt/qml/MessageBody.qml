pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// A whole message's words, block under block: the Code screen's transcript, a plan's card, a
// summary. `blocks` is the Rust side's JSON (markdown::blocks_json). A block keeps its item while
// the message grows, and only one whose words changed is laid out again.
Column {
    id: m

    property string blocks
    property bool writing: false
    property color ink: Theme.textProse
    readonly property var list: blocks !== "" ? JSON.parse(blocks) : []
    readonly property int count: list.length

    // one entry a block: a Repeater given a number makes every item again whenever it changes, a
    // model only the ones that come or go
    function fit() {
        while (slots.count > count)
            slots.remove(slots.count - 1);
        while (slots.count < count)
            slots.append({});
    }

    onCountChanged: fit()
    Component.onCompleted: fit()

    ListModel {
        id: slots
    }

    Repeater {
        model: slots

        Item {
            id: one

            objectName: "words"
            required property int index
            readonly property var block: m.list[index] || ({})
            readonly property bool code: block.k === "code"
            readonly property bool last: index === m.count - 1
            readonly property string html: block.html || ""

            width: m.width
            implicitHeight: words.active ? words.y + words.height + (last ? 0 : words.item.below) : box.height + (last ? 0 : Theme.blockGap + 1)

            Loader {
                id: words

                active: !one.code
                y: item && one.index > 0 ? item.above : 0
                width: parent.width

                sourceComponent: ProseText {
                    plain: one.block.k === "plain"
                    html: one.html
                    ink: m.ink
                    writing: m.writing && one.last
                }
            }

            Loader {
                id: box

                active: one.code
                width: parent.width

                sourceComponent: CodeBox {
                    code: one.block.code || ""
                    codeHtml: one.html
                    lang: one.block.lang || ""
                }
            }
        }
    }
}
