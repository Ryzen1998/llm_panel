pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Install from the catalog (design/screens/mcp-install.png): what installing does, the values the
// server needs, what it will run, and who published it. Nothing is downloaded here: the server is
// added to the list, and its runtime fetches it the first time it starts (Check, or a session).
DialogPopup {
    id: d

    property int n: -1
    property var form: ({})
    property int way: 0
    property var fields: []
    property int optional: 0
    property bool showOptional: false
    property var values: ({})
    property var preview: ({})
    property string failure: ""

    signal added

    function ask(which: int) {
        n = which;
        form = JSON.parse(Mcp.installForm(which));
        failure = "";
        showOptional = false;
        pickWay(form.way || 0);
        open();
    }

    function pickWay(w: int) {
        way = w;
        const r = JSON.parse(Mcp.installFields(n, w));
        fields = r.fields || [];
        optional = r.optional || 0;
        const v = {};
        for (const f of fields)
            v[f.key] = f.value;
        values = v;
        refresh();
    }

    function refresh() {
        preview = JSON.parse(Mcp.installPreview(n, way, JSON.stringify(values)));
    }

    function install() {
        const why = Mcp.install(n, way, JSON.stringify(values));
        if (why === "") {
            close();
            added();
        } else {
            failure = why;
        }
    }

    // the runtime's name in the words, in the text's colour
    function marked(words: string): string {
        const esc = words.replace(/&/g, "&amp;").replace(/</g, "&lt;");
        return esc.replace(/starts, (\S+) downloads/, "starts, <font color=\"" + Theme.text + "\">$1</font> downloads");
    }

    width: Math.min(Math.round(520 * Theme.zoom), (parent ? parent.width : 520) - 2 * Theme.space32)
    iconName: "download"
    title: qsTr("Install %1?").arg(form.title || "")
    onOpened: Qt.callLater(() => {
        const first = fieldColumn.children.find(c => c.visible && c.field);
        if (first)
            first.field.forceActiveFocus();
    })

    component Label: Text {
        color: Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    Text {
        width: d.bodyWidth
        wrapMode: Text.Wrap
        textFormat: Text.StyledText
        text: d.marked(d.preview.what || "")
        color: Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSize
        lineHeight: 1.15
    }

    Segmented {
        visible: (d.form.ways || []).length > 1
        options: (d.form.ways || []).map(w => w.label)
        current: d.way
        onPicked: index => d.pickWay(index)
    }

    Column {
        id: fieldColumn

        width: d.bodyWidth
        spacing: Theme.space10

        Repeater {
            model: d.fields

            Column {
                id: one

                required property var modelData
                readonly property alias field: input

                width: fieldColumn.width
                visible: one.modelData.required || d.showOptional
                spacing: Theme.space6

                Label {
                    width: parent.width
                    elide: Text.ElideRight
                    text: one.modelData.label + (one.modelData.required ? "" : " " + qsTr("(optional)"))
                }

                Field {
                    id: input

                    width: parent.width
                    size: "lg"
                    mono: true
                    text: one.modelData.value
                    echoMode: one.modelData.secret ? TextInput.Password : TextInput.Normal
                    placeholderText: one.modelData.description
                    Accessible.name: one.modelData.label
                    onTextEdited: {
                        d.values[one.modelData.key] = text;
                        d.failure = "";
                        d.refresh();
                    }
                    Keys.onReturnPressed: d.install()
                }
            }
        }

        PushButton {
            visible: d.optional > 0 && !d.showOptional
            kind: "ghost"
            size: "sm"
            iconName: "plus"
            text: d.optional === 1 ? qsTr("1 optional setting") : qsTr("%1 optional settings").arg(d.optional)
            onClicked: d.showOptional = true
        }
    }

    Label {
        text: qsTr("It will run")
        visible: (d.preview.target || "") !== ""
    }

    Rectangle {
        width: d.bodyWidth
        height: runs.implicitHeight + 2 * Theme.space10
        visible: (d.preview.target || "") !== ""
        radius: Theme.radius
        color: Theme.inset
        border.color: Theme.lineStrong

        Text {
            id: runs

            x: Theme.space10
            y: Theme.space10
            width: parent.width - 2 * Theme.space10
            wrapMode: Text.WrapAnywhere
            textFormat: Text.PlainText
            text: d.preview.target || ""
            color: Theme.textCode
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall + 1
            lineHeight: 1.2
        }
    }

    Text {
        width: d.bodyWidth
        visible: text !== ""
        wrapMode: Text.Wrap
        text: d.preview.need || ""
        color: Theme.warn
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    Text {
        width: d.bodyWidth
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: d.form.publisher ? qsTr("From the MCP Registry, published by %1. LLM Panel hasn't checked what it does.").arg(d.form.publisher) : qsTr("From the MCP Registry. LLM Panel hasn't checked what it does.")
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
        lineHeight: 1.2
    }

    Text {
        width: d.bodyWidth
        visible: text !== ""
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: d.failure
        color: Theme.bad
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    buttons: [
        PushButton {
            text: qsTr("Cancel")
            onClicked: d.close()
        },
        PushButton {
            objectName: "mcp-install-add"
            kind: "primary"
            text: qsTr("Add server")
            onClicked: d.install()
        }
    ]
}
