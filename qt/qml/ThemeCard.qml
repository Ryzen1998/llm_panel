pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// A theme in Settings › General: a corner of the app's window drawn in that theme's own colours, at
// the app's own sizes, and its name under it. The colours come from Theme.palettes, so the picture
// can't promise what the theme doesn't have.
Item {
    id: card

    // an entry of Theme.list
    property var theme: ({})
    property bool picked: false
    // the one on show, where another is picked too (the desktop's other setting)
    property bool showing: false
    property bool ring: false
    readonly property var p: Theme.palettes[theme.key]

    signal chosen

    // words in the picture
    component Words: Text {
        textFormat: Text.PlainText
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    implicitHeight: view.height + Theme.space8 + names.height
    Accessible.role: Accessible.RadioButton
    Accessible.name: theme.name + ". " + theme.about
    Accessible.checked: picked

    HoverHandler {
        id: over
    }

    TapHandler {
        onTapped: card.chosen()
    }

    // the ring of what is picked is the theme's in use, outside the picture's own edge
    Rectangle {
        visible: card.picked
        anchors.fill: view
        anchors.margins: -3
        radius: view.radius + 3
        color: "transparent"
        border.width: 2
        border.color: card.ring ? Theme.accent : Theme.accentLine
    }

    Rectangle {
        id: view

        width: parent.width
        height: Math.round(124 * Theme.zoom)
        radius: Theme.radius
        color: card.p.bg1
        border.color: over.hovered && !card.picked ? Theme.lineHover : Theme.lineStrong

        // the chat list
        Rectangle {
            id: side

            x: 1
            y: 1
            width: Math.round(58 * Theme.zoom)
            height: parent.height - 2
            topLeftRadius: view.radius - 1
            bottomLeftRadius: view.radius - 1
            color: card.p.bg0

            Repeater {
                model: [qsTr("Tides"), qsTr("Bread"), qsTr("Trip")]

                Rectangle {
                    id: line

                    required property int index
                    required property string modelData

                    y: Theme.space8 + index * height
                    width: side.width
                    height: Math.round(24 * Theme.zoom)
                    color: index === 0 ? card.p.selectTint : "transparent"

                    Rectangle {
                        visible: line.index === 0
                        width: 2
                        height: parent.height
                        color: card.p.accent
                    }

                    Words {
                        x: Theme.space8 + 2
                        anchors.verticalCenter: parent.verticalCenter
                        text: line.modelData
                        color: line.index === 0 ? card.p.text : card.p.textDim
                    }
                }
            }

            Rectangle {
                anchors.right: parent.right
                width: 1
                height: parent.height
                color: card.p.line
            }
        }

        Item {
            id: talk

            anchors.left: side.right
            anchors.leftMargin: Theme.space12
            anchors.right: parent.right
            anchors.rightMargin: Theme.space12
            height: parent.height
            clip: true

            Words {
                id: said

                y: Theme.space8 + Math.round(3 * Theme.zoom)
                width: parent.width
                elide: Text.ElideRight
                text: qsTr("Two tides a day:")
                color: card.p.textProse
            }

            Rectangle {
                id: code

                y: said.y + said.height + Theme.space8
                width: parent.width
                height: Math.round(28 * Theme.zoom)
                radius: Theme.radiusSm
                color: card.p.inset
                border.color: card.p.lineStrong

                Text {
                    x: Theme.space8
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x
                    clip: true
                    textFormat: Text.StyledText
                    text: {
                        const c = (name, words) => "<font color=\"" + card.p[name] + "\">" + words + "</font>";
                        return c("synKeyword", "let") + c("textCode", " t = ") + c("synFunction", "tide") + c("textCode", "(") + c("synNumber", "9") + c("textCode", ")");
                    }
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            // the composer's foot: a quiet word and the main button
            Words {
                anchors.verticalCenter: send.verticalCenter
                text: qsTr("Reply")
                color: card.p.textMuted
            }

            Rectangle {
                id: send

                anchors.right: parent.right
                y: code.y + code.height + Theme.space12
                width: sendWord.implicitWidth + 2 * Theme.space8
                height: Math.round(22 * Theme.zoom)
                radius: Theme.radiusSm
                color: card.p.accent

                Words {
                    id: sendWord

                    anchors.centerIn: parent
                    text: qsTr("Send")
                    color: card.p.textOnAccent
                    font.weight: Theme.weightStrong
                }
            }
        }
    }

    Column {
        id: names

        y: view.height + Theme.space8
        width: parent.width
        spacing: Math.round(2 * Theme.zoom)

        Row {
            spacing: Theme.space6

            Text {
                text: card.theme.name
                color: card.picked || over.hovered ? Theme.text : Theme.textDim
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: card.picked ? Theme.weightStrong : Theme.weightRegular
            }

            Tag {
                anchors.verticalCenter: parent.verticalCenter
                visible: card.showing
                tone: "accent"
                text: qsTr("now")
            }
        }

        Text {
            width: parent.width
            text: card.theme.about
            wrapMode: Text.Wrap
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }
}
