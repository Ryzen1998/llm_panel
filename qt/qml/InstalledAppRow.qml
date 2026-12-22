pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// One installed app in Settings › Apps: its icon, name and what it is, where it came from and how
// much it saved; its internet access switch; Update when its chat has a later version, Open, and a
// menu (the desktop, its folder, Remove…). `app`: {id, name, kindWord, version, latest, chatTitle,
// saved, desktop, internet, pending}; `pending`: internet access is on but the app's open window
// started without it (it comes when the app restarts).
Item {
    id: r

    required property var app
    property bool windows: false
    readonly property bool hasUpdate: app.latest > app.version || app.rewritten === true
    readonly property alias menuButton: more

    signal open
    signal update
    signal remove
    signal setDesktop(bool on)
    signal setInternet(bool on)
    signal showFolder

    implicitHeight: Math.max(Math.round(52 * Theme.zoom), who.implicitHeight + 2 * Theme.space8)
    implicitWidth: Math.round(704 * Theme.zoom)

    AppIcon {
        id: icon

        anchors.verticalCenter: parent.verticalCenter
        name: r.app.name
        size: Math.round(28 * Theme.zoom)
    }

    Column {
        id: who

        anchors.left: icon.right
        anchors.leftMargin: Theme.space12
        anchors.right: actions.left
        anchors.rightMargin: Theme.space16
        anchors.verticalCenter: parent.verticalCenter
        spacing: 1

        Row {
            spacing: Theme.space8

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: r.app.name
                textFormat: Text.PlainText
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }

            Tag {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.hasUpdate
                tone: "accent"
                text: qsTr("v%1 in chat").arg(r.app.latest)
            }

            Tag {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.app.desktop
                text: qsTr("on desktop")
            }

            Tag {
                anchors.verticalCenter: parent.verticalCenter
                visible: r.app.pending === true
                tone: "warn"
                text: qsTr("internet after restart")
            }
        }

        Text {
            width: parent.width
            text: r.app.kindWord + " · v" + r.app.version + " · from “" + r.app.chatTitle + "” · " + r.app.saved + " saved"
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
            lineHeight: Math.round(16 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }
    }

    Row {
        id: actions

        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.space6

        PushButton {
            visible: r.hasUpdate
            iconName: "arrow-up"
            text: qsTr("Update to v%1").arg(r.app.latest)
            onClicked: r.update()
        }

        PushButton {
            text: qsTr("Open")
            onClicked: r.open()
        }

        IconButton {
            id: more

            iconName: "ellipsis"
            text: qsTr("More")
            onClicked: rowMenu.open()
        }

        // internet access, a switch with its word, last so the switches line up (as on the MCP page)
        Row {
            anchors.verticalCenter: parent.verticalCenter
            leftPadding: Theme.space16
            spacing: Theme.space8

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Internet")
                color: r.app.internet ? Theme.textDim : Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: r.app.internet === true
                Accessible.name: qsTr("Internet access for %1").arg(r.app.name)
                onClicked: r.setInternet(!r.app.internet)
            }
        }
    }

    Rectangle {
        anchors.bottom: parent.bottom
        width: parent.width
        height: 1
        color: Theme.line
    }

    MenuPopup {
        id: rowMenu

        parent: more
        x: parent.width - width
        y: parent.height + Theme.space4

        MenuRow {
            width: parent.width
            iconName: "pin"
            text: r.app.desktop ? qsTr("Take it off the desktop") : qsTr("Put it on the desktop")
            onClicked: {
                rowMenu.close();
                r.setDesktop(!r.app.desktop);
            }
        }

        MenuRow {
            width: parent.width
            iconName: "folder-open"
            text: qsTr("Show its folder")
            onClicked: {
                rowMenu.close();
                r.showFolder();
            }
        }

        MenuPopup.Line {}

        MenuRow {
            width: parent.width
            iconName: "trash-2"
            text: qsTr("Remove…")
            danger: true
            onClicked: {
                rowMenu.close();
                r.remove();
            }
        }
    }

    function openMenu() {
        rowMenu.open();
    }
}
