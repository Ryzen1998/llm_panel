import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The saved chats, grouped by day.
Item {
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

    ListView {
        id: list

        anchors.fill: parent
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        model: root.model
        section.property: "group"

        section.delegate: Item {
            required property string section

            width: ListView.view.width
            height: Theme.rowHeight

            Text {
                x: Theme.space12
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Theme.space6
                text: parent.section
                color: Theme.textFaint
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeCaps
                font.capitalization: Font.AllUppercase
                font.letterSpacing: Theme.capsTracking
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        delegate: ListRow {
            required property int index
            required property string title

            width: ListView.view.width
            text: title
            selected: index === root.current
            onClicked: root.select(index)
        }

        ScrollBar.vertical: Scroller {}
    }

    Text {
        visible: list.count === 0
        x: Theme.space12
        y: Theme.space12
        text: qsTr("No chats yet")
        color: Theme.textFaint
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
    }
}
