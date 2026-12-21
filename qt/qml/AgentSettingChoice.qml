pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One choice out of a few, in a setting's row: a button that shows the choice, with a chevron, and
// opens a menu under it. `options` are plain values, { text, meta, note }: `meta` is small mono
// text at the row's right end (a model's id), `note` an amber one in its place ("not offered
// now"). The first option stands apart from the rest by a line when `firstApart` (the default:
// "Same as the agent"). `picked(index)` when another one is chosen; `current` is the row's to set.
AbstractButton {
    id: c

    property var options: []
    property int current: 0
    property bool firstApart: true
    // the menu is never narrower than this
    property real menuWidth: Math.round(280 * Theme.zoom)
    readonly property bool open: menu.visible
    readonly property color fill: !enabled ? Theme.bg2 : open || hovered || down ? Theme.bg4 : Theme.bg3
    readonly property color edge: !enabled ? Theme.line : visualFocus ? Theme.accent : open ? Theme.bg5 : Theme.lineStrong

    signal picked(index: int)

    function choose(index: int) {
        menu.close();
        if (index !== c.current)
            c.picked(index);
    }

    text: options[current] ? options[current].text : ""
    implicitHeight: Theme.control
    implicitWidth: words.implicitWidth + Math.round(9 * Theme.zoom) + Theme.space8 + Math.round(11 * Theme.zoom) + Theme.space6 + 2
    hoverEnabled: true
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.ComboBox
    onClicked: open ? menu.close() : menu.open()
    Keys.onDownPressed: menu.open()
    Keys.onReturnPressed: menu.open()
    Keys.onEnterPressed: menu.open()

    background: Rectangle {
        radius: Theme.radiusSm
        color: c.fill
        border.color: c.edge

        FocusRing {
            visible: c.visualFocus
        }
    }

    contentItem: Item {
        Text {
            id: words

            x: Math.round(9 * Theme.zoom) + 1
            anchors.verticalCenter: parent.verticalCenter
            text: c.text
            color: c.enabled ? Theme.text : Theme.textFaint
            textFormat: Text.PlainText
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Icon {
            x: parent.width - width - Theme.space6 - 1
            anchors.verticalCenter: parent.verticalCenter
            name: "chevron-down"
            size: Math.round(11 * Theme.zoom)
            color: c.enabled ? Theme.textMuted : Theme.textFaint
        }
    }

    Popup {
        id: menu

        objectName: "menu"

        // the row the keyboard is on
        property int at: 0

        function step(by: int) {
            const n = c.options.length;
            if (n > 0)
                menu.at = (menu.at + by + n) % n;
        }

        x: c.width - width
        y: c.height + Theme.space4
        width: Math.max(c.menuWidth, c.width)
        padding: Theme.space4
        margins: Theme.space6
        focus: true
        closePolicy: Popup.CloseOnEscape | Popup.CloseOnPressOutsideParent
        onAboutToShow: at = c.current

        background: Floating {
            inset: 0
        }

        contentItem: Column {
            focus: true
            Keys.onDownPressed: menu.step(1)
            Keys.onUpPressed: menu.step(-1)
            Keys.onReturnPressed: c.choose(menu.at)
            Keys.onEnterPressed: c.choose(menu.at)
            Keys.onSpacePressed: c.choose(menu.at)

            Repeater {
                model: c.options

                delegate: Column {
                    id: entry

                    required property int index
                    required property var modelData

                    width: parent ? parent.width : 0

                    AbstractButton {
                        id: o

                        objectName: "option"

                        readonly property bool lit: hovered || entry.index === menu.at

                        width: parent.width
                        implicitHeight: Math.round(26 * Theme.zoom)
                        hoverEnabled: true
                        focusPolicy: Qt.NoFocus
                        onClicked: c.choose(entry.index)
                        onHoveredChanged: {
                            if (hovered)
                                menu.at = entry.index;
                        }

                        background: Rectangle {
                            radius: Theme.radiusSm
                            color: o.lit ? Theme.selectTint : "transparent"
                        }

                        contentItem: Item {
                            Icon {
                                x: Theme.space8
                                anchors.verticalCenter: parent.verticalCenter
                                visible: entry.index === c.current
                                name: "check"
                                size: Math.round(13 * Theme.zoom)
                                color: Theme.accent
                            }

                            Text {
                                x: Theme.space8 + Math.round(13 * Theme.zoom) + Theme.space8
                                width: side.x - x - Theme.space8
                                anchors.verticalCenter: parent.verticalCenter
                                text: entry.modelData.text
                                color: o.lit ? Theme.text : Theme.textDim
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                            }

                            Text {
                                id: side

                                readonly property string note: entry.modelData.note || ""

                                x: parent.width - width - Theme.space8
                                anchors.verticalCenter: parent.verticalCenter
                                text: note !== "" ? note : entry.modelData.meta || ""
                                color: note !== "" ? Theme.warn : Theme.textMuted
                                textFormat: Text.PlainText
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                                font.wordSpacing: Theme.monoWordSpacing
                            }
                        }
                    }

                    // the line between the first choice and the others
                    Item {
                        visible: c.firstApart && entry.index === 0 && c.options.length > 1
                        width: parent.width
                        height: 2 * Theme.space4 + 1

                        Rectangle {
                            x: -Theme.space4
                            y: Theme.space4
                            width: parent.width + 2 * Theme.space4
                            height: 1
                            color: Theme.line
                        }
                    }
                }
            }
        }
    }
}
