import QtQuick
import LlmPanel

// The chat pane's header: the chat's title, then how much of the context it has used, Search in
// this chat and the chat's menu.
Rectangle {
    id: head

    property string title
    // a saved chat is open (a new one has no menu on its title and nothing to search)
    property bool open: true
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

    function amount(n: int): string {
        return n < 1000 ? String(n) : (n / 1000).toFixed(1) + "K";
    }

    implicitHeight: Theme.barHeight
    color: Theme.bg1

    Text {
        id: name

        x: Theme.space16
        height: parent.height - 1
        width: Math.min(implicitWidth, tools.x - x - Theme.space10 - (chevron.visible ? chevron.width + Theme.space6 : 0))
        verticalAlignment: Text.AlignVCenter
        elide: Text.ElideRight
        text: head.title
        color: Theme.text
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        font.weight: Theme.weightStrong

        TapHandler {
            enabled: head.open
            onTapped: head.titleClicked()
        }
    }

    Icon {
        id: chevron

        visible: head.open
        anchors.left: name.right
        anchors.leftMargin: Theme.space6
        y: Math.round((head.height - 1 - height) / 2)
        name: "chevron-down"
        size: Theme.iconSm
        color: Theme.textFaint
    }

    Row {
        id: tools

        anchors.right: parent.right
        anchors.rightMargin: Theme.space8
        height: parent.height - 1
        spacing: Theme.space4

        Row {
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
                    visible: !head.tight
                    text: " / " + head.totalText
                    color: Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }
        }

        IconButton {
            anchors.verticalCenter: parent.verticalCenter
            iconName: "search"
            text: qsTr("Search in this chat")
            hint: "Ctrl F"
            enabled: head.open
            onClicked: head.searchRequested()
        }

        IconButton {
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
