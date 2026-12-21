import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The saved chats, grouped by day.
Rectangle {
    id: root

    required property ChatListModel model
    property int current: -1

    signal opened(string path)

    function select(row) {
        if (row < 0 || row >= list.count)
            return;
        current = row;
        list.positionViewAtIndex(row, ListView.Contain);
        opened(model.path(row));
    }

    color: Theme.sidebar

    ListView {
        id: list

        anchors.fill: parent
        anchors.topMargin: 4
        anchors.bottomMargin: 6
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        model: root.model
        section.property: "group"
        section.delegate: Label {
            required property string section

            text: section
            color: Theme.textDim
            font.pixelSize: Theme.fontSizeSmall
            font.weight: Font.DemiBold
            leftPadding: 16
            topPadding: 12
            bottomPadding: 4
        }

        delegate: ItemDelegate {
            id: d

            required property int index
            required property string title

            width: ListView.view.width
            height: 34
            leftPadding: 16
            rightPadding: 12
            highlighted: index === root.current
            hoverEnabled: true
            onClicked: root.select(index)

            contentItem: Label {
                text: d.title
                elide: Text.ElideRight
                color: Theme.text
                verticalAlignment: Text.AlignVCenter
            }

            background: Rectangle {
                anchors.fill: parent
                anchors.leftMargin: 6
                anchors.rightMargin: 6
                radius: 6
                color: d.highlighted ? Theme.selected : d.hovered ? Theme.hover : "transparent"
            }
        }

        ScrollBar.vertical: ScrollBar {}
    }
}
