pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Paste JSON (design/screens/mcp-paste.png): a server's `mcpServers` block, one server, or another
// app's whole settings file. What it holds is said as it is typed; several servers are added at
// once, a single one opens in the editor first (as the egui app does).
DialogPopup {
    id: d

    property var found: ({
            error: "",
            names: [],
            fresh: 0
        })
    property string failure: ""
    readonly property int count: found.names.length
    property alias text: area.text

    signal editAsked(var fields)

    function ask() {
        area.text = "";
        failure = "";
        found = {
            error: "",
            names: [],
            fresh: 0
        };
        open();
    }

    function add() {
        if (count === 0)
            return;
        const r = JSON.parse(Mcp.pasteAdd(area.text));
        if (r.error) {
            failure = r.error;
        } else if (r.edit) {
            close();
            editAsked(r.edit);
        } else {
            close();
        }
    }

    function names(list: var): string {
        if (list.length <= 1)
            return list.join("");
        return qsTr("%1 and %2").arg(list.slice(0, -1).join(", ")).arg(list[list.length - 1]);
    }

    width: Math.min(Math.round(520 * Theme.zoom), (parent ? parent.width : 520) - 2 * Theme.space32)
    iconName: "clipboard-paste"
    title: qsTr("Paste JSON")
    onOpened: area.forceActiveFocus()

    Timer {
        id: readLater

        interval: 150
        onTriggered: d.found = JSON.parse(Mcp.pasteRead(area.text))
    }

    Text {
        width: d.bodyWidth
        wrapMode: Text.Wrap
        textFormat: Text.StyledText
        text: qsTr("Paste the <font color=\"%1\">mcpServers</font> block from a server's instructions, or a whole settings file from another app.").arg(Theme.text)
        color: Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        lineHeight: 1.15
    }

    Rectangle {
        width: d.bodyWidth
        height: Math.round(190 * Theme.zoom)
        radius: Theme.radius
        color: Theme.field
        border.color: area.activeFocus ? Theme.accent : Theme.lineStrong

        FocusRing {
            visible: area.activeFocus
        }

        ScrollView {
            anchors.fill: parent
            anchors.margins: 1

            TextArea {
                id: area

                objectName: "mcp-paste-text"
                padding: Theme.space10
                wrapMode: TextArea.Wrap
                color: Theme.text
                selectionColor: Theme.selection
                selectedTextColor: Theme.text
                placeholderText: "{ \"mcpServers\": { … } }"
                placeholderTextColor: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall + 1
                background: null
                Accessible.name: qsTr("The servers' JSON")
                onTextChanged: {
                    d.failure = "";
                    readLater.restart();
                }
            }
        }
    }

    Row {
        width: d.bodyWidth
        spacing: Theme.space6
        visible: said.text !== ""

        Icon {
            anchors.top: parent.top
            anchors.topMargin: 2
            name: said.color === Theme.ok ? "circle-check" : "circle-alert"
            size: Theme.iconSm
            color: said.color
        }

        Text {
            id: said

            width: parent.width - Theme.iconSm - parent.spacing
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: {
                if (d.failure !== "")
                    return d.failure;
                if (d.found.error !== "")
                    return d.found.error;
                const n = d.count;
                if (n === 0)
                    return "";
                const all = d.names(d.found.names);
                const head = n === 1 ? qsTr("1 server found: %1.").arg(all) : qsTr("%1 servers found: %2.").arg(n).arg(all);
                if (d.found.fresh === n)
                    return head + " " + (n === 1 ? qsTr("It isn't in your list yet.") : n === 2 ? qsTr("Neither is in your list yet.") : qsTr("None is in your list yet."));
                if (d.found.fresh === 0)
                    return head + " " + qsTr("Your list has a server of each name already: they're added with a number.");
                return head + " " + qsTr("%1 of them have a name your list has already: they're added with a number.").arg(n - d.found.fresh);
            }
            color: d.failure !== "" || d.found.error !== "" ? Theme.bad : d.found.fresh === d.count ? Theme.ok : Theme.warn
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }

    buttons: [
        PushButton {
            text: qsTr("Cancel")
            onClicked: d.close()
        },
        PushButton {
            objectName: "mcp-paste-add"
            kind: "primary"
            text: d.count <= 1 ? qsTr("Add server") : qsTr("Add %1 servers").arg(d.count)
            enabled: d.count > 0 && d.found.error === ""
            onClicked: d.add()
        }
    ]
}
