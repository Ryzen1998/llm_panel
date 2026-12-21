import QtQuick
import LlmPanel

// The frame of one of the coding agent's settings: its name, and under it what it does; the
// control at the right (the row's child). A value that isn't the default gets a dot in the left
// margin and, before the control, the default and Reset. The row is as wide as it is given; the
// dot hangs 13 px outside it, in the page's padding. In a row too narrow to leave the words 160 px
// beside all of that, the default isn't written out: Reset's tip has it.
Item {
    id: row

    property string label: ""
    property string hint: ""
    // a sentence after the hint for a limit nobody could guess: "At most 600 s."
    property string limit: ""
    // what has to happen before the control can be used
    property string need: ""
    // why the last change didn't land, or why what is typed doesn't fit
    property string problem: ""
    // the default as it is written after "default": "10", "60 s", "off", "same as the agent"
    property string standard: ""
    // the value isn't the default
    property bool changed: false
    // Reset can be pressed
    property bool resettable: true
    // a change is on its way to the agent
    property bool busy: false
    // it has no effect now, and still works
    property bool idle: false
    // it can't be changed
    property bool off: false
    // a few words before the control: "subagents off"
    property string aside: ""
    // the control goes under the words, as wide as the row (the models list)
    property bool stacked: false
    default property alias control: slot.data
    readonly property real fade: idle ? 0.5 : 1
    // something stands before the control
    readonly property bool led: busy || changed || aside !== ""
    readonly property real lead: stacked ? Theme.space10 : Math.round(7 * Theme.zoom)
    // what stands before the control, as wide as it is with the default written out
    readonly property real ledWidth: {
        const parts = [];
        if (busy)
            parts.push(Theme.space12);
        if (changed)
            parts.push(standardWords.implicitWidth, resetBox.width);
        if (aside !== "")
            parts.push(asideBox.width);
        return parts.reduce((sum, w) => sum + w, 0) + Math.max(0, parts.length - 1) * Theme.space8;
    }
    // too little room for the words beside all of it: the default is left to Reset's tip
    readonly property bool tight: !stacked && changed && width - slot.width - Theme.space16 - ledWidth - Theme.space8 < Math.round(160 * Theme.zoom)

    signal resetRequested

    implicitHeight: (stacked ? lead + words.height + Math.round(7 * Theme.zoom) + slot.height + Theme.space12 : Math.max(Math.round(44 * Theme.zoom), 2 * lead + words.height)) + 1

    component Small: Text {
        width: parent ? parent.width : 0
        wrapMode: Text.WordWrap
        textFormat: Text.PlainText
        lineHeightMode: Text.FixedHeight
        lineHeight: Math.round(17 * Theme.zoom)
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    Rectangle {
        x: -Math.round(13 * Theme.zoom)
        y: Math.round((row.stacked ? 18 : 15) * Theme.zoom)
        width: Math.round(5 * Theme.zoom)
        height: width
        radius: width / 2
        visible: row.changed
        color: Theme.accent
    }

    Column {
        id: words

        y: row.stacked ? row.lead : Math.round((row.height - 1 - height) / 2)
        width: row.width - (row.stacked ? 0 : slot.width + Theme.space16) - (row.led ? before.width + (row.stacked ? Theme.space16 : Theme.space8) : 0)
        opacity: row.fade

        Text {
            width: parent.width
            text: row.label
            color: row.off ? Theme.textFaint : Theme.text
            elide: Text.ElideRight
            textFormat: Text.PlainText
            lineHeightMode: Text.FixedHeight
            lineHeight: Math.round(18 * Theme.zoom)
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        Item {
            width: 1
            height: 1
        }

        Small {
            text: row.limit !== "" ? row.hint + " " + row.limit : row.hint
            color: row.off ? Theme.textFaint : Theme.textMuted
        }

        Item {
            visible: row.need !== ""
            width: 1
            height: 1
        }

        Small {
            visible: row.need !== ""
            text: row.need
            color: Theme.textDim
        }

        Item {
            visible: row.problem !== ""
            width: 1
            height: Math.round(3 * Theme.zoom)
        }

        Small {
            objectName: "problem"
            visible: row.problem !== ""
            text: row.problem
            color: Theme.bad
        }
    }

    // what stands before the control: the spinner, the default and Reset, a few words
    Row {
        id: before

        x: (row.stacked ? row.width : slot.x - Theme.space8) - width
        y: Math.round(words.y + (words.height - height) / 2)
        height: Theme.controlSm
        spacing: Theme.space8

        Spinner {
            anchors.verticalCenter: parent.verticalCenter
            visible: row.busy
            size: Theme.space12
        }

        Text {
            id: standardWords

            anchors.verticalCenter: parent.verticalCenter
            visible: row.changed && !row.tight
            text: qsTr("default %1").arg(row.standard)
            color: Theme.textMuted
            textFormat: Text.PlainText
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Item {
            id: resetBox

            visible: row.changed
            width: reset.width + (row.stacked ? 0 : Theme.space4)
            height: parent.height

            IconButton {
                id: reset

                objectName: "reset"
                size: "sm"
                iconName: "rotate-ccw"
                text: qsTr("Reset to %1").arg(row.standard)
                enabled: !row.off && row.resettable
                onClicked: {
                    if (!row.busy)
                        row.resetRequested();
                }
                // Reset goes when the default is back. Qt leaves the keyboard on a hidden item:
                // the control takes it. (Asked from the slot: from a hidden item Qt finds nothing.)
                onVisibleChanged: {
                    if (!visible && activeFocus)
                        slot.nextItemInFocusChain(true).forceActiveFocus(Qt.TabFocusReason);
                }
            }
        }

        Item {
            id: asideBox

            visible: row.aside !== ""
            width: Math.round(6 * Theme.zoom) + asideWords.width
            height: parent.height

            Text {
                id: asideWords

                x: Math.round(6 * Theme.zoom)
                anchors.verticalCenter: parent.verticalCenter
                text: row.aside
                color: Theme.textDim
                textFormat: Text.PlainText
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }
    }

    Item {
        id: slot

        x: row.stacked ? 0 : row.width - width
        y: row.stacked ? row.lead + words.height + Math.round(7 * Theme.zoom) : Math.round((row.height - 1 - height) / 2)
        width: row.stacked ? row.width : childrenRect.width
        height: childrenRect.height
        opacity: row.fade
    }

    Rectangle {
        y: row.height - 1
        width: row.width
        height: 1
        color: Theme.line
    }
}
