import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// An artifact in a reply, as one row: what kind it is, its title, which version it is ("v2 of 2":
// the blocks of a chat with the same id are versions of one artifact), then Open (it shows beside
// the chat) and Code. An earlier version is quieter. While it is being written the row says so,
// counts its lines, and a thin bar runs along its bottom edge. One that a stopped or cut-off reply
// left unfinished says that, and offers only its code. The one that is open in the pane has an
// accent outline and bar.
BlockFrame {
    id: b

    required property string title
    required property string lang
    required property string artState
    required property int lines
    required property int artVersion
    required property int artVersions
    required property string artId
    readonly property bool older: artVersions > 0 && artVersion < artVersions
    // this is the artifact the pane shows (the list says so)
    property bool shown: false
    readonly property bool writing: artState !== "done" && streaming
    readonly property bool unfinished: artState !== "done" && !streaming
    readonly property string kindName: ({
            "html": qsTr("page"),
            "react": qsTr("app"),
            "svg": qsTr("picture"),
            "mermaid": qsTr("diagram"),
            "markdown": qsTr("document")
        })[lang] || qsTr("artifact")
    readonly property string kindIcon: ({
            "html": "app-window",
            "react": "app-window",
            "svg": "shapes",
            "mermaid": "share-2",
            "markdown": "file-text"
        })[lang] || "app-window"

    // an app made from an earlier version of this artifact (Apps.list's entry), offered the update
    // under the latest version's row
    readonly property string chatId: {
        const w = ApplicationWindow.window;
        return w && w.messages ? w.messages.chatId : "";
    }
    readonly property var app: artId === "" || chatId === "" ? undefined : JSON.parse(Apps.list).find(x => x.chat === b.chatId && x.artifact === b.artId)
    readonly property bool offer: app !== undefined && artState === "done" && !older && artVersions > 0 && (app.version < artVersion || (app.rewritten && app.version === artVersion))
    // "offer", then "busy", "done" (with Undo) or "failed"
    property string offerPhase: "offer"
    property string offerFailure
    property string offerApp
    property int offerFrom: 0

    signal open(int row)
    signal openCode(int row)

    below: Theme.blockGap + 1
    lastBelow: Theme.blockGap + 1
    contentHeight: card.height

    Connections {
        target: Apps

        function onFinished(op, id, error) {
            if ((op !== "update" && op !== "undo") || id !== b.offerApp || b.offerPhase !== "busy")
                return;
            b.offerFailure = error;
            b.offerPhase = error !== "" ? "failed" : op === "update" ? "done" : "offer";
        }
    }

    Rectangle {
        id: card

        readonly property bool hovered: pointer.hovered && !b.writing

        width: parent.width
        height: rowArea.height + (offerRow.visible ? offerRow.height : 0)
        radius: Theme.radius
        color: hovered ? Theme.bg3 : Theme.bg2
        border.color: b.shown ? Theme.accentLine : hovered ? Theme.bg5 : Theme.lineStrong

        HoverHandler {
            id: pointer
        }

        // the row itself; the update offer, when there is one, under it
        Item {
            id: rowArea

            width: parent.width
            height: Math.round(38 * Theme.zoom)
        }

        AppUpdateOffer {
            id: offerRow

            objectName: "appOffer"
            y: rowArea.height
            width: parent.width
            visible: b.offer || b.offerPhase !== "offer"
            appName: b.app !== undefined ? b.app.name : ""
            appVersion: b.offerPhase === "done" ? b.offerFrom : b.app !== undefined ? b.app.version : 0
            version: b.artVersion
            phase: b.offerPhase
            failure: b.offerFailure
            onUpdate: {
                b.offerApp = b.app.id;
                b.offerFrom = b.app.version;
                b.offerPhase = "busy";
                Apps.updateFromChat(b.app.id);
            }
            onUndo: {
                b.offerPhase = "busy";
                Apps.undoUpdate(b.offerApp);
            }
        }

        // the accent bar of the one that is open, cut to the row's rounded corners
        Item {
            visible: b.shown
            width: 3
            height: parent.height
            clip: true

            Rectangle {
                width: card.width
                height: card.height
                radius: card.radius
                color: Theme.accent
            }
        }

        Icon {
            id: lead

            x: Theme.space12 + 1
            anchors.verticalCenter: rowArea.verticalCenter
            name: b.kindIcon
            color: b.older ? Theme.textMuted : Theme.accent
        }

        Text {
            id: name

            anchors.left: lead.right
            anchors.leftMargin: Theme.space10
            anchors.verticalCenter: rowArea.verticalCenter
            width: Math.min(implicitWidth, Math.max(40, tail.x - x - meta.implicitWidth - 2 * Theme.space10))
            elide: Text.ElideRight
            text: b.title !== "" ? b.title : b.kindName
            color: b.older ? Theme.textDim : Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        Text {
            id: meta

            anchors.left: name.right
            anchors.leftMargin: Theme.space10
            anchors.right: tail.left
            anchors.rightMargin: Theme.space10
            anchors.verticalCenter: rowArea.verticalCenter
            elide: Text.ElideRight
            text: {
                const n = b.lines === 1 ? qsTr("1 line") : qsTr("%1 lines").arg(b.lines);
                const v = b.artVersions > 0 ? qsTr("v%1 of %2").arg(b.artVersion).arg(b.artVersions) : n;
                return (b.writing ? [b.kindName, qsTr("writing"), n] : b.unfinished ? [b.kindName, qsTr("unfinished"), n] : [b.kindName, v]).join(" · ");
            }
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Row {
            id: tail

            anchors.right: parent.right
            anchors.rightMargin: Theme.space6 + 1
            anchors.verticalCenter: rowArea.verticalCenter
            spacing: b.writing ? Theme.space2 : Theme.space10

            Spinner {
                visible: b.writing
                anchors.verticalCenter: parent.verticalCenter
                color: Theme.accent
            }

            Item {
                visible: b.writing
                width: Theme.space6
                height: 1
            }

            // Open: a quiet button; for the one the pane shows, the word OPEN in accent
            AbstractButton {
                id: openButton

                objectName: "open"
                visible: !b.writing && !b.unfinished
                anchors.verticalCenter: parent.verticalCenter
                implicitHeight: Theme.controlSm
                implicitWidth: openRow.implicitWidth + 2 * (b.shown ? Theme.space6 : Theme.space8)
                hoverEnabled: true
                focusPolicy: Qt.TabFocus
                Accessible.name: qsTr("Open beside the chat")
                onClicked: b.open(b.index)

                background: Rectangle {
                    radius: Theme.radiusSm
                    color: b.shown ? "transparent" : openButton.down ? Theme.pressTint : openButton.hovered ? Theme.hoverTint : "transparent"

                    FocusRing {
                        visible: openButton.visualFocus
                    }
                }

                contentItem: Item {
                    Row {
                        id: openRow

                        anchors.centerIn: parent
                        spacing: Theme.space6

                        Icon {
                            anchors.verticalCenter: parent.verticalCenter
                            name: "panel-right"
                            size: Math.round(13 * Theme.zoom)
                            color: b.shown ? Theme.accent : Theme.textDim
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: qsTr("Open")
                            color: b.shown ? Theme.accent : openButton.hovered || openButton.down ? Theme.text : Theme.textDim
                            font.family: b.shown ? Theme.monoFamily : Theme.fontFamily
                            font.pixelSize: b.shown ? Theme.monoSizeCaps : Theme.fontSizeSmall
                            font.capitalization: b.shown ? Font.AllUppercase : Font.MixedCase
                            font.letterSpacing: b.shown ? Theme.capsTracking : 0
                        }
                    }
                }
            }

            IconButton {
                visible: !b.writing
                anchors.verticalCenter: parent.verticalCenter
                iconName: "code-xml"
                text: qsTr("Show its code")
                onClicked: b.openCode(b.index)
            }
        }

        // while it is written: a piece of accent on a track along the bottom edge
        Item {
            visible: b.writing
            y: parent.height - 2
            width: parent.width
            height: 2
            clip: true

            Rectangle {
                y: 2 - card.height
                width: card.width
                height: card.height
                radius: card.radius
                color: Theme.bg4
            }

            Rectangle {
                id: piece

                width: Math.round(parent.width * 0.38)
                height: 2
                color: Theme.accent

                SequentialAnimation on x {
                    running: b.writing && b.visible
                    loops: Animation.Infinite

                    NumberAnimation {
                        from: -piece.width
                        to: card.width
                        duration: Theme.durPulse
                        easing.type: Theme.easeMove
                    }
                }
            }
        }
    }
}
