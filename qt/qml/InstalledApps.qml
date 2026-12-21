pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Settings › Apps: the artifacts installed as apps, by name. Remove asks first. `apps`: a list of
// {id, name, kindWord, version, latest, chatTitle, saved, desktop, internet, pending} (see
// InstalledAppRow).
Item {
    id: s

    property var apps: []
    property bool windows: false
    property string folder: "~/local-llm/apps"
    readonly property alias removeDialog: removal
    readonly property alias rows: repeater

    signal open(string id)
    signal update(string id)
    signal remove(string id)
    signal setDesktop(string id, bool on)
    signal setInternet(string id, bool on)
    signal showFolder(string id)

    function askRemove(app) {
        removal.app = app;
        removal.open();
    }

    implicitWidth: Math.round(704 * Theme.zoom)
    implicitHeight: column.implicitHeight

    Column {
        id: column

        width: parent.width

        Item {
            width: parent.width
            height: Math.round(22 * Theme.zoom) + heading.implicitHeight + Theme.space8

            Row {
                y: Math.round(22 * Theme.zoom)
                spacing: Theme.space12

                Text {
                    id: heading

                    text: qsTr("Apps")
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSizeTitle
                    font.weight: Theme.weightStrong
                }

                Text {
                    anchors.baseline: heading.baseline
                    text: qsTr("artifacts you installed, each in a window of its own")
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.lineStrong
            }
        }

        Repeater {
            id: repeater

            model: s.apps

            InstalledAppRow {
                required property var modelData

                width: column.width
                app: modelData
                windows: s.windows
                onOpen: s.open(modelData.id)
                onUpdate: s.update(modelData.id)
                onRemove: s.askRemove(modelData)
                onSetDesktop: on => s.setDesktop(modelData.id, on)
                onSetInternet: on => s.setInternet(modelData.id, on)
                onShowFolder: s.showFolder(modelData.id)
            }
        }

        // none yet
        Column {
            visible: s.apps.length === 0
            width: parent.width
            topPadding: Math.round(56 * Theme.zoom)
            spacing: 0

            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.round(40 * Theme.zoom)
                height: width
                radius: Theme.radiusLg
                color: Theme.bg2
                border.color: Theme.lineStrong

                Icon {
                    anchors.centerIn: parent
                    name: "app-window"
                    size: Theme.iconLg
                    color: Theme.textMuted
                }
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                topPadding: Theme.space16
                bottomPadding: Theme.space4
                text: qsTr("No apps yet")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeDisplay
                font.weight: Theme.weightStrong
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.min(implicitWidth, Math.round(420 * Theme.zoom))
                text: qsTr("Open an artifact and choose Install as app. It gets a window of its own and a place in %1, and runs without LLM Panel.").arg(s.windows ? qsTr("the Start menu") : qsTr("your app menu"))
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                color: Theme.textMuted
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                lineHeight: Math.round(19 * Theme.zoom)
                lineHeightMode: Text.FixedHeight
            }
        }

        Text {
            visible: s.apps.length > 0
            width: parent.width
            topPadding: Theme.space12
            text: qsTr("Apps live in %1, and each keeps its own saved data. With internet access on, an app can use the internet, but never this computer or your local network.").arg(s.folder)
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }
    }

    DialogPopup {
        id: removal

        property var app: ({
                name: "",
                saved: "",
                desktop: false
            })

        iconName: "trash-2"
        title: qsTr("Remove %1?").arg(app.name)
        onOpened: keep.forceActiveFocus()

        Text {
            width: removal.bodyWidth
            text: qsTr("It leaves %1%2, and what it saved (%3) is deleted. If it's open, its window closes.").arg(s.windows ? qsTr("the Start menu") : qsTr("your app menu")).arg(removal.app.desktop ? qsTr(" and your desktop") : "").arg(removal.app.saved) + " " + qsTr("The chat it came from still has the artifact.")
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Theme.textDim
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            lineHeight: Math.round(19 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }

        buttons: [
            PushButton {
                id: keep

                size: "lg"
                text: qsTr("Keep it")
                onClicked: removal.close()
            },
            PushButton {
                size: "lg"
                kind: "danger"
                text: qsTr("Remove")
                onClicked: {
                    removal.close();
                    s.remove(removal.app.id);
                }
            }
        ]
    }
}
