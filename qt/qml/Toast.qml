pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Effects
import LlmPanel

// The messages that rise over the composer, the newest lowest. Each has its own time, which passes
// only while someone can see it (`seen`: the window is drawn, in front for an error):
// - a word that something was done goes after 4 s, or as the next one comes;
// - an error stays longer the longer it is (7 s at least), has a × and never makes way for another;
// - `stay`: until its × is pressed.
// Three show at most; further errors wait for their turn. The pointer over one holds it.
Item {
    id: toast

    // the messages' time passes
    property bool seen: true
    // (the test steps') the newest one's words
    readonly property string text: list.count > 0 ? list.get(list.count - 1).words : ""

    // the last words shown (for the tests)
    property string last: ""

    function show(words: string, bad = false, stay = false) {
        if (words === "")
            return;
        last = words;
        for (let i = list.count - 1; i >= 0; i--) {
            const m = list.get(i);
            // the same again starts its time over; a word that something was done makes way
            if (m.words === words || (!m.bad && !m.stay))
                list.remove(i);
        }
        list.append({
            "words": words,
            "bad": bad,
            "stay": stay
        });
    }

    visible: list.count > 0
    implicitWidth: Math.round(520 * Theme.zoom)
    implicitHeight: col.implicitHeight

    ListModel {
        id: list
    }

    Column {
        id: col

        width: parent.width
        spacing: Theme.space6

        Repeater {
            model: list

            Item {
                id: m

                required property int index
                required property string words
                required property bool bad
                required property bool stay
                readonly property bool closes: bad || stay

                visible: index < 3
                anchors.horizontalCenter: parent.horizontalCenter
                width: Math.min(parent.width, label.implicitWidth + 2 * (Theme.space12 + 1) + (closes ? Theme.control + Theme.space4 : 0))
                height: Math.max(Math.round(36 * Theme.zoom), label.height + 2 * Theme.space8)

                RectangularShadow {
                    anchors.fill: parent
                    radius: Theme.radiusLg
                    offset.y: Theme.shadowPopupY * Theme.zoom
                    blur: Theme.shadowPopupBlur * Theme.zoom
                    color: Theme.shadowPopupColor
                }

                Rectangle {
                    anchors.fill: parent
                    radius: Theme.radiusLg
                    color: m.bad ? Qt.tint(Theme.toastFill, Theme.badSoft) : Theme.toastFill
                    border.color: m.bad ? Theme.badLine : Theme.bg5
                }

                Text {
                    id: label

                    x: Theme.space12 + 1
                    anchors.verticalCenter: parent.verticalCenter
                    width: m.width - 2 * x - (m.closes ? Theme.control + Theme.space4 : 0)
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: m.words
                    color: Theme.text
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                    Accessible.role: Accessible.AlertMessage
                    Accessible.name: m.words
                }

                IconButton {
                    objectName: "toast-close"
                    visible: m.closes
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.space6
                    y: Math.round(6 * Theme.zoom)
                    iconName: "x"
                    text: qsTr("Close")
                    onClicked: list.remove(m.index)
                }

                HoverHandler {
                    id: over
                }

                Timer {
                    property int left: m.bad ? Math.max(7000, Math.min(30000, 3000 + 70 * m.words.length)) : 4000

                    interval: 250
                    repeat: true
                    running: m.visible && !m.stay && toast.seen && !over.hovered && (!m.bad || m.Window.active)
                    onTriggered: {
                        left -= interval;
                        if (left <= 0)
                            list.remove(m.index);
                    }
                }
            }
        }
    }
}
