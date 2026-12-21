import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The chat pane's header: the chat's title, then how much of the context it has used, Search in
// this chat and the chat's menu. The title is renamed in place (`rename()`): Enter keeps the new
// name, Esc puts the old one back. A temporary chat says it isn't saved, with Save beside it; a chat
// with its own instructions says so (a click opens them). The meter opens its menu: Compact.
Rectangle {
    id: head

    property string title
    readonly property alias menuButton: more
    readonly property bool renaming: field.visible
    // a saved chat is open (a new one has no menu on its title and nothing to search)
    property bool open: true
    // the chat has messages (Search, Save), and is in the list (Rename)
    property bool hasMessages: open
    property bool listed: open
    // a temporary chat; the chat has instructions of its own
    property bool temporary: false
    property bool custom: false
    // the meter's menu is open
    property bool meterOpen: false
    readonly property alias meterButton: meterBox
    // tokens the chat has used, and the context's size
    property int used: 0
    property int total: 1
    property string totalText
    readonly property real share: total > 0 ? used / total : 0
    // in a narrow pane only the amount stays
    readonly property bool tight: width < Math.round(420 * Theme.zoom)

    signal searchRequested
    signal menuRequested
    signal titleClicked
    signal renamed(string title)
    signal saveRequested
    signal instructionsRequested
    signal meterClicked

    function rename() {
        if (!listed)
            return;
        field.text = title;
        field.visible = true;
        field.forceActiveFocus();
        field.selectAll();
    }

    function finish(keep: bool) {
        if (!field.visible)
            return;
        field.visible = false;
        const t = field.text.trim();
        if (keep && t !== "" && t !== title)
            renamed(t);
    }

    function amount(n: int): string {
        return n < 1000 ? String(n) : (n / 1000).toFixed(1) + "K";
    }

    implicitHeight: Theme.barHeight
    color: Theme.bg1

    Text {
        id: titleText

        x: Theme.space16
        height: parent.height - 1
        width: Math.min(implicitWidth, tools.x - x - Theme.space10 - (chevron.visible ? chevron.width + Theme.space6 : 0) - (marks.width > 0 ? marks.width + Theme.space10 : 0))
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        visible: !field.visible
        text: head.title
        color: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        font.weight: Theme.weightStrong

        TapHandler {
            onTapped: head.titleClicked()
            onDoubleTapped: head.rename()
        }
    }

    Field {
        id: field

        visible: false
        x: Theme.space10
        anchors.verticalCenter: titleText.verticalCenter
        width: Math.max(Math.round(200 * Theme.zoom), Math.min(titleText.implicitWidth + 2 * Theme.space10, tools.x - x - Theme.space10))
        font.weight: Theme.weightStrong
        font.pixelSize: Theme.fontSize
        Accessible.name: qsTr("The chat's name")
        onAccepted: head.finish(true)
        onActiveFocusChanged: if (!activeFocus)
            head.finish(true)
        Keys.onEscapePressed: head.finish(false)
    }

    Icon {
        id: chevron

        visible: !field.visible
        anchors.left: titleText.right
        anchors.leftMargin: Theme.space6
        y: Math.round((head.height - 1 - height) / 2)
        name: "chevron-down"
        size: Theme.iconSm
        color: Theme.textFaint
    }

    // "not saved" and Save (a temporary chat); "instructions" (a chat with its own)
    Row {
        id: marks

        visible: !field.visible
        anchors.left: chevron.right
        anchors.leftMargin: Theme.space10
        anchors.verticalCenter: chevron.verticalCenter
        spacing: Theme.space8

        Tag {
            objectName: "temp-tag"
            anchors.verticalCenter: parent.verticalCenter
            visible: head.temporary
            text: qsTr("not saved")
            tone: "warn"
        }

        PushButton {
            objectName: "temp-save"
            anchors.verticalCenter: parent.verticalCenter
            visible: head.temporary
            enabled: head.hasMessages
            size: "sm"
            iconName: "check"
            text: qsTr("Save")
            ToolTip.visible: hovered
            ToolTip.text: head.hasMessages ? qsTr("Keep this chat: it goes into your chats") : qsTr("Nothing to save yet")
            onClicked: head.saveRequested()
        }

        Tag {
            id: customTag

            objectName: "custom-tag"
            anchors.verticalCenter: parent.verticalCenter
            visible: head.custom
            text: qsTr("instructions")
            tone: "accent"

            HoverHandler {
                cursorShape: Qt.PointingHandCursor
            }

            TapHandler {
                onTapped: head.instructionsRequested()
            }
        }
    }

    Row {
        id: tools

        anchors.right: parent.right
        anchors.rightMargin: Theme.space8
        height: parent.height - 1
        spacing: Theme.space4

        // the meter is a button: its menu has Compact
        Item {
            id: meterBox

            objectName: "chat-meter"
            anchors.verticalCenter: parent.verticalCenter
            width: meterRow.width
            height: Theme.control
            Accessible.role: Accessible.Button
            Accessible.name: qsTr("Context used: %1 of %2").arg(head.amount(head.used)).arg(head.totalText)

            Rectangle {
                anchors.fill: parent
                radius: Theme.radius
                color: meterMouse.containsMouse || head.meterOpen ? Theme.hoverTint : "transparent"
            }

            MouseArea {
                id: meterMouse

                anchors.fill: parent
                hoverEnabled: true
                enabled: head.hasMessages
                cursorShape: Qt.PointingHandCursor
                onClicked: head.meterClicked()
            }

            Row {
                id: meterRow

                anchors.verticalCenter: parent.verticalCenter
                leftPadding: Math.round(7 * Theme.zoom)
                rightPadding: Math.round(7 * Theme.zoom)
                spacing: Theme.space6

                Meter {
                    visible: !head.tight
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(48 * Theme.zoom)
                    height: Theme.space8
                    cells: 10
                    value: head.share
                    tone: head.share >= 0.95 ? "bad" : head.share >= 0.8 ? "warn" : ""
                }

                // one run of text, "5.7K / 256K", in two colours
                Row {
                    anchors.verticalCenter: parent.verticalCenter

                    Text {
                        text: head.amount(head.used)
                        color: Theme.text
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }

                    Text {
                        visible: !head.tight && head.totalText !== ""
                        text: " / " + head.totalText
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }
                }
            }
        }

        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            iconName: "search"
            text: qsTr("Search in this chat")
            hint: "Ctrl F"
            enabled: head.hasMessages
            onClicked: head.searchRequested()
        }

        IconButton {
            id: more

            anchors.verticalCenter: parent.verticalCenter
            iconName: "ellipsis"
            text: qsTr("More")
            onClicked: head.menuRequested()
        }
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }
}
