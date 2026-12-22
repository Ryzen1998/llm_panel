import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A dialog (design/system/SPEC.md, "Menus and overlays"): 480 wide on bg2 over the scrim; a 40 px
// header with the title and a close button, the body (words, a field, a caption under it), then
// the buttons at the right with the main one last. A button at the left (`extra`) does something
// to the field ("Make it one line"). When the main action destroys something (`danger`), the focus
// starts on the safe button.
Popup {
    id: d

    property string title
    property string iconName: ""
    property string text: ""
    // a field to type into, with this value
    property bool asks: false
    property alias value: input.text
    // asks: the text comes selected, so that typing replaces it; off, the cursor waits at its end,
    // or at its start when it is longer than the field, so that it reads from its first word
    property bool selects: true
    property string placeholder: ""
    property string caption: ""
    property string okText: qsTr("OK")
    property string cancelText: qsTr("Cancel")
    property bool danger: false
    property string extraText: ""
    property string extraIcon: ""
    property bool extraBusy: false

    // a page's words: never read as rich text (it would load what an <img> in them names), and a long
    // text scrolls
    property bool plain: false
    property real maxTextHeight: Infinity
    // an empty value is an answer too, and is given as it was typed
    property bool blankOk: false
    // nothing to cancel: a word to the user
    property bool cancels: true

    signal accepted(string value)
    signal extra

    function ask() {
        open();
    }

    function accept() {
        if (asks && !blankOk && input.text.trim() === "")
            return;
        const v = blankOk ? input.text : input.text.trim();
        close();
        accepted(v);
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(Math.round(480 * Theme.zoom), parent.width - 2 * Theme.space16)
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    onOpened: {
        if (asks) {
            input.forceActiveFocus();
            if (selects)
                input.select(input.length, 0); // all of it, with the cursor (and the view) at its start
            else
                input.cursorPosition = input.contentWidth > input.width - input.leftPadding - input.rightPadding ? 0 : input.length;
        } else if (danger) {
            cancel.forceActiveFocus(Qt.TabFocusReason);
        } else {
            ok.forceActiveFocus(Qt.TabFocusReason);
        }
    }

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Row {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                Icon {
                    anchors.verticalCenter: parent.verticalCenter
                    visible: d.iconName !== ""
                    name: d.iconName
                    size: Theme.iconSm
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    text: d.title
                    textFormat: d.plain ? Text.PlainText : Text.AutoText
                    width: Math.min(implicitWidth, d.width - Math.round(90 * Theme.zoom))
                    elide: Text.ElideRight
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    font.weight: Theme.weightStrong
                }
            }

            IconButton {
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

        Column {
            x: Theme.space16
            width: parent.width - 2 * Theme.space16
            topPadding: Theme.space16
            bottomPadding: Theme.space16
            spacing: Theme.space8

            Flickable {
                visible: d.text !== ""
                width: parent.width
                height: Math.min(words.implicitHeight, d.maxTextHeight)
                contentHeight: words.implicitHeight
                interactive: contentHeight > height
                clip: interactive
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: Scroller {}

                Text {
                    id: words

                    width: parent.width
                    text: d.text
                    textFormat: d.plain ? Text.PlainText : Text.AutoText
                    wrapMode: Text.Wrap
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    lineHeight: 1.35
                }
            }

            Field {
                id: input

                visible: d.asks
                width: parent.width
                size: "lg"
                placeholderText: d.placeholder
                onAccepted: d.accept()
            }

            Text {
                visible: d.caption !== ""
                width: parent.width
                text: d.caption
                wrapMode: Text.Wrap
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
                lineHeight: 1.3
            }
        }

        Item {
            width: parent.width
            height: Theme.controlLg + Theme.space16

            PushButton {
                x: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                visible: d.extraText !== ""
                kind: "ghost"
                iconName: d.extraIcon
                text: d.extraText
                loading: d.extraBusy
                enabled: !d.extraBusy && (!d.asks || d.blankOk || input.text.trim() !== "")
                onClicked: d.extra()
            }

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.space8

                PushButton {
                    id: cancel

                    visible: d.cancels
                    text: d.cancelText
                    // (a button takes the space bar only by itself)
                    Keys.onReturnPressed: d.close()
                    Keys.onEnterPressed: d.close()
                    onClicked: d.close()
                }

                PushButton {
                    id: ok

                    kind: d.danger ? "danger" : "primary"
                    text: d.okText
                    Keys.onReturnPressed: d.accept()
                    Keys.onEnterPressed: d.accept()
                    hintIcon: d.danger ? "" : "corner-down-left"
                    enabled: !d.asks || d.blankOk || input.text.trim() !== ""
                    onClicked: d.accept()
                }
            }
        }
    }
}
