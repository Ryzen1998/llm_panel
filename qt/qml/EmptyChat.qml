pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A new chat with nothing sent yet, around the composer (the window's own, which stands at
// `composerY`): over it the greeting and what the model is doing (`line`), under it four ways to
// start and three keys. A starter only puts words in the composer. In a short window the keys go
// first, then the starters.
Item {
    id: empty

    property string line
    property real composerHeight: 0
    // the composer's box, which the starters line up with
    property real boxWidth: 0
    // an empty composer's height: what is typed grows it downwards, over the starters' place
    readonly property int composerRest: Math.round(100 * Theme.zoom)
    readonly property int full: greeting.height + composerRest + starters.height
    readonly property bool hasKeys: full + keys.height + 2 * Theme.space16 <= height
    readonly property bool hasStarters: full + 2 * Theme.space16 <= height
    readonly property int over: Math.max(Theme.space8, Math.round((height - greeting.height - composerRest - (hasStarters ? starters.height : 0) - (hasKeys ? keys.height : 0)) / 2))
    readonly property int composerY: Math.max(0, Math.min(over + greeting.height, height - composerHeight))

    signal picked(string words)

    Column {
        id: greeting

        // (what is typed has pushed the composer up to it: the words under it win)
        opacity: y + height <= empty.composerY + 1 ? 1 : 0
        anchors.horizontalCenter: parent.horizontalCenter
        y: empty.over
        width: Math.min(Math.round(560 * Theme.zoom), empty.width - 2 * Theme.pagePadding)
        bottomPadding: Theme.space8

        Mark {
            anchors.horizontalCenter: parent.horizontalCenter
            size: Math.round(36 * Theme.zoom)
        }

        Text {
            width: parent.width
            // 20/26: Qt sets a fixed line's text at its top, CSS in its middle
            topPadding: Theme.space16 + 1
            bottomPadding: Theme.space4 - 1
            lineHeight: Math.round(26 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
            horizontalAlignment: Text.AlignHCenter
            text: qsTr("What should we work on?")
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeDisplay
            font.weight: Theme.weightStrong
        }

        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width, Math.round(420 * Theme.zoom))
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            topPadding: 1
            bottomPadding: 1
            lineHeight: Math.round(19 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
            text: empty.line
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

    }

        Grid {
            id: starters

            visible: empty.hasStarters && y + height <= empty.height
            x: Math.round((empty.width - width) / 2)
            y: empty.composerY + Math.max(empty.composerHeight, empty.composerRest)
            width: empty.boxWidth
            columns: 2
            spacing: Theme.space8

            Repeater {
                model: [
                    {
                        "icon": "code-xml",
                        "title": qsTr("Explain or fix code"),
                        "note": qsTr("Paste a function, a diff or an error"),
                        "words": qsTr("Explain this code, then fix what is wrong with it:\n\n")
                    },
                    {
                        "icon": "file-text",
                        "title": qsTr("Write or edit"),
                        "note": qsTr("A draft, an email, a summary"),
                        "words": qsTr("Write a first draft of ")
                    },
                    {
                        "icon": "app-window",
                        "title": qsTr("Make something"),
                        "note": qsTr("A small app, a chart, a diagram"),
                        "words": qsTr("Make a small app that ")
                    },
                    {
                        "icon": "lightbulb",
                        "title": qsTr("Think it through"),
                        "note": qsTr("A plan, a decision, a comparison"),
                        "words": qsTr("Help me think this through: ")
                    }
                ]

                delegate: AbstractButton {
                    id: starter

                    required property var modelData

                    width: (parent.width - Theme.space8) / 2
                    height: Math.round(44 * Theme.zoom)
                    hoverEnabled: true
                    focusPolicy: Qt.TabFocus
                    Accessible.name: modelData.title
                    onClicked: empty.picked(modelData.words)

                    background: Rectangle {
                        radius: Theme.radius
                        color: starter.down ? Theme.bg4 : starter.hovered ? Theme.bg3 : Theme.bg2
                        border.color: starter.visualFocus ? Theme.accent : starter.hovered || starter.down ? Theme.bg5 : Theme.lineStrong

                        FocusRing {
                            visible: starter.visualFocus
                            corner: Theme.radius
                        }
                    }

                    contentItem: Item {
                        Icon {
                            id: lead

                            x: Theme.space10 + 1
                            anchors.verticalCenter: parent.verticalCenter
                            name: starter.modelData.icon
                            size: Theme.iconLg
                            color: Theme.textDim
                        }

                        Column {
                            anchors.left: lead.right
                            anchors.leftMargin: Theme.space10
                            anchors.right: parent.right
                            anchors.rightMargin: Theme.space10 + 1
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 1

                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                text: starter.modelData.title
                                color: Theme.text
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSize
                            }

                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                text: starter.modelData.note
                                color: Theme.textMuted
                                font.family: Theme.fontFamily
                                font.pixelSize: Theme.fontSizeSmall
                            }
                        }
                    }
                }
            }
        }

        Row {
            id: keys

            visible: empty.hasKeys && y + height <= empty.height
            height: implicitHeight + Theme.space20
            topPadding: Theme.space20
            anchors.horizontalCenter: parent.horizontalCenter
            y: starters.y + starters.height
            spacing: Math.round(18 * Theme.zoom)

            Repeater {
                model: [
                    {
                        "key": "Ctrl K",
                        "does": qsTr("search chats")
                    },
                    {
                        "key": "Ctrl 2",
                        "does": qsTr("go to Code")
                    },
                    {
                        "key": "Ctrl V",
                        "does": qsTr("paste a picture or a file")
                    }
                ]

                delegate: Row {
                    required property var modelData

                    spacing: Theme.space6

                    Kbd {
                        anchors.verticalCenter: parent.verticalCenter
                        text: parent.modelData.key
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: parent.modelData.does
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }
                }
            }
        }
}
