pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Something long to read: a file sent with a message (as it is, in mono), or the summary that
// stands for a compacted chat's older messages (as a reply is set). Copy takes all of it. The
// design has no picture of it: it is the server log's dialog, the kit's header and buttons around
// the well.
Popup {
    id: d

    property string title: ""
    property string note: ""
    property string iconName: "file-text"
    // the words Copy takes, and what a file shows
    property string text: ""
    // the summary: its blocks, [{kind, html}]
    property var blocks: []

    function showFile(name: string, words: string) {
        title = name;
        note = "";
        iconName = "file-text";
        text = words;
        blocks = [];
        open();
    }

    function showSummary(rich, words: string) {
        title = qsTr("Summary of earlier messages");
        note = qsTr("The model reads this in place of them");
        iconName = "layers";
        text = words;
        blocks = rich;
        open();
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Math.round(760 * Theme.zoom), parent.width - 2 * Theme.space32)
    height: Math.min(Math.round(560 * Theme.zoom), parent.height - 2 * Theme.space32, Math.max(Math.round(240 * Theme.zoom), head.height + foot.height + Theme.space16 + col.implicitHeight + 2))
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    onOpened: {
        view.contentY = 0;
        done.forceActiveFocus(Qt.TabFocusReason);
    }

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
    }

    contentItem: Item {
        Item {
            id: head

            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Icon {
                id: headIcon

                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                name: d.iconName
                size: Theme.iconSm
            }

            Text {
                id: headTitle

                anchors.left: headIcon.right
                anchors.leftMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, closeButton.x - x - Theme.space8)
                elide: Text.ElideMiddle
                textFormat: Text.PlainText
                text: d.title
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }

            Text {
                anchors.left: headTitle.right
                anchors.leftMargin: Theme.space10
                anchors.right: closeButton.left
                anchors.rightMargin: Theme.space8
                anchors.baseline: headTitle.baseline
                elide: Text.ElideRight
                text: d.note
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            IconButton {
                id: closeButton

                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                iconName: "x"
                text: qsTr("Close")
                onClicked: d.close()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Rectangle {
            x: Theme.space16
            y: head.height + Theme.space16
            width: parent.width - 2 * Theme.space16
            height: foot.y - y
            radius: Theme.radius
            color: Theme.bg1
            border.color: Theme.line

            Flickable {
                id: view

                anchors.fill: parent
                anchors.margins: 1
                clip: true
                contentWidth: width
                contentHeight: col.implicitHeight
                boundsBehavior: Flickable.StopAtBounds

                ScrollBar.vertical: Scroller {}

                Column {
                    id: col

                    width: view.width
                    padding: Theme.space12
                    spacing: Theme.space8

                    TextEdit {
                        visible: d.blocks.length === 0
                        width: col.width - 2 * col.padding
                        readOnly: true
                        selectByMouse: true
                        wrapMode: TextEdit.Wrap
                        textFormat: TextEdit.PlainText
                        text: d.blocks.length > 0 ? "" : d.text !== "" ? d.text : qsTr("Nothing in it that can be read.")
                        color: d.text !== "" ? Theme.textCode : Theme.textMuted
                        selectionColor: Theme.selection
                        selectedTextColor: Theme.text
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSize
                    }

                    Repeater {
                        model: d.blocks

                        TextEdit {
                            required property var modelData
                            readonly property string html: modelData.html

                            width: col.width - 2 * col.padding
                            readOnly: true
                            selectByMouse: true
                            wrapMode: TextEdit.Wrap
                            textFormat: TextEdit.RichText
                            color: Theme.textProse
                            selectionColor: Theme.selection
                            selectedTextColor: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeProse
                            text: modelData.kind === "code" ? Prose.codeSheet + html : Prose.sheet + (html.startsWith("<table") ? Prose.table(html) : html.startsWith("<ul") || html.startsWith("<ol") ? Prose.list(html) : html)
                            onLinkActivated: link => Backend.openLink(link)
                        }
                    }
                }
            }
        }

        Item {
            id: foot

            y: parent.height - height
            width: parent.width
            height: Theme.controlLg + 2 * Theme.space16

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                PushButton {
                    iconName: "copy"
                    text: qsTr("Copy all")
                    enabled: d.text !== ""
                    onClicked: Tools.copy(d.text)
                }

                PushButton {
                    id: done

                    kind: "primary"
                    text: qsTr("Close")
                    onClicked: d.close()
                }
            }
        }
    }
}
