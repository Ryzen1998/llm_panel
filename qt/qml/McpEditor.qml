pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// Add server / Edit server (design/screens/mcp-edit.png): the name and Command | URL, then what it
// runs (command, arguments and environment) or where it is (the address, headers), and Check, which
// starts it once in a private home and says what it found. Save writes ~/local-llm/mcp.json.
// `load` takes the fields `Mcp.editor` gives (a pasted server comes through here too).
DialogPopup {
    id: d

    // the fields, as Mcp.editor gives them
    property var f: ({})
    // environment or header rows: [{key, value, secret}]
    property var rows: []
    property bool remote: false
    property string problem: ""
    property string target: ""
    property string failure: ""
    readonly property bool isNew: (f.old || "") === ""
    readonly property var check: JSON.parse(Mcp.draftCheck !== "" ? Mcp.draftCheck : "{}")

    signal deleteAsked(string name)

    function load(fields: var) {
        Mcp.dropDraft();
        f = fields;
        remote = fields.remote === true;
        rows = (remote ? fields.headers : fields.env).map(r => ({
                    key: r.key,
                    value: r.value,
                    secret: r.secret
                }));
        nameField.text = fields.name || "";
        commandField.text = fields.command || "";
        argsField.text = fields.args || "";
        urlField.text = fields.url || "";
        timeoutField.text = fields.timeout || "";
        failure = "";
        open();
        reviewLater.restart();
    }

    function fields(): string {
        const pairs = rows.filter(r => r.key.trim() !== "" || r.value !== "").map(r => ({
                    key: r.key,
                    value: r.value
                }));
        const o = Object.assign({}, f);
        o.name = nameField.text;
        o.remote = remote;
        o.command = commandField.text;
        o.args = argsField.text;
        o.url = urlField.text;
        o.timeout = timeoutField.text;
        o.env = remote ? [] : pairs;
        o.headers = remote ? pairs : [];
        return JSON.stringify(o);
    }

    function review() {
        const r = JSON.parse(Mcp.review(fields()));
        problem = r.error;
        target = r.target;
    }

    function save() {
        review();
        if (problem !== "")
            return;
        const why = Mcp.save(fields());
        if (why === "")
            close();
        else
            failure = why;
    }

    function edited() {
        failure = "";
        reviewLater.restart();
    }

    width: Math.min(Math.round(520 * Theme.zoom), (parent ? parent.width : 520) - 2 * Theme.space32)
    iconName: isNew ? "plus" : "pencil"
    title: isNew ? qsTr("Add server") : qsTr("Edit server")
    onOpened: {
        nameField.forceActiveFocus();
        if (isNew)
            nameField.selectAll();
    }
    onClosed: Mcp.dropDraft()

    Timer {
        id: reviewLater

        interval: 120
        onTriggered: d.review()
    }

    component Label: Text {
        color: Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    Label {
        text: qsTr("Name")
    }

    Row {
        width: d.bodyWidth
        spacing: Theme.space12

        Field {
            id: nameField

            objectName: "mcp-edit-name"
            width: parent.width - kind.width - parent.spacing
            size: "lg"
            placeholderText: qsTr("filesystem")
            Accessible.name: qsTr("Name")
            onTextEdited: d.edited()
            Keys.onReturnPressed: d.save()
        }

        Segmented {
            id: kind

            anchors.verticalCenter: parent.verticalCenter
            size: "lg"
            options: [qsTr("Command"), qsTr("URL")]
            current: d.remote ? 1 : 0
            onPicked: index => {
                d.remote = index === 1;
                d.rows = [];
                d.edited();
            }
        }
    }

    Label {
        text: d.remote ? qsTr("Address") : qsTr("Command")
    }

    Field {
        id: commandField

        objectName: "mcp-edit-command"
        visible: !d.remote
        width: d.bodyWidth
        size: "lg"
        mono: true
        placeholderText: "npx"
        Accessible.name: qsTr("Command")
        onTextEdited: d.edited()
        Keys.onReturnPressed: d.save()
    }

    Field {
        id: urlField

        visible: d.remote
        width: d.bodyWidth
        size: "lg"
        mono: true
        placeholderText: "https://example.com/mcp"
        Accessible.name: qsTr("Address")
        onTextEdited: d.edited()
        Keys.onReturnPressed: d.save()
    }

    Label {
        visible: !d.remote
        text: qsTr("Arguments")
    }

    Field {
        id: argsField

        objectName: "mcp-edit-args"
        visible: !d.remote
        width: d.bodyWidth
        size: "lg"
        mono: true
        placeholderText: qsTr("-y @modelcontextprotocol/server-filesystem ~/code")
        Accessible.name: qsTr("Arguments")
        onTextEdited: d.edited()
        Keys.onReturnPressed: d.save()
    }

    Label {
        text: d.remote ? qsTr("Headers") : qsTr("Environment")
    }

    Column {
        width: d.bodyWidth
        spacing: Theme.space6

        Repeater {
            model: d.rows

            Row {
                id: pair

                required property var modelData
                required property int index

                spacing: Theme.space6

                Field {
                    width: Math.round((d.bodyWidth - 2 * Theme.space6 - Theme.controlLg) * 0.38)
                    size: "lg"
                    mono: true
                    text: pair.modelData.key
                    placeholderText: d.remote ? "Authorization" : "NAME"
                    Accessible.name: qsTr("Name")
                    onTextEdited: {
                        d.rows[pair.index].key = text;
                        d.edited();
                    }
                }

                Field {
                    width: Math.round((d.bodyWidth - 2 * Theme.space6 - Theme.controlLg) * 0.62)
                    size: "lg"
                    mono: true
                    text: pair.modelData.value
                    echoMode: pair.modelData.secret && !activeFocus ? TextInput.Password : TextInput.Normal
                    placeholderText: qsTr("value")
                    Accessible.name: qsTr("Value")
                    onTextEdited: {
                        d.rows[pair.index].value = text;
                        d.edited();
                    }
                }

                IconButton {
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "x"
                    text: qsTr("Remove")
                    onClicked: {
                        const r = d.rows.slice();
                        r.splice(pair.index, 1);
                        d.rows = r;
                        d.edited();
                    }
                }
            }
        }

        PushButton {
            kind: "ghost"
            size: "sm"
            iconName: "plus"
            text: d.remote ? qsTr("Add a header") : qsTr("Add a variable")
            onClicked: d.rows = d.rows.concat([
                {
                    key: "",
                    value: "",
                    secret: false
                }
            ])
        }
    }

    Row {
        spacing: Theme.space8

        Label {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("Wait for it to start")
        }

        Field {
            id: timeoutField

            anchors.verticalCenter: parent.verticalCenter
            width: Math.round(56 * Theme.zoom)
            mono: true
            placeholderText: "30"
            inputMethodHints: Qt.ImhDigitsOnly
            Accessible.name: qsTr("Seconds to wait for it to start")
            onTextEdited: d.edited()
        }

        Label {
            anchors.verticalCenter: parent.verticalCenter
            text: qsTr("seconds")
        }
    }

    // what Check found, or what's wrong with the fields
    Row {
        width: d.bodyWidth
        spacing: Theme.space6
        visible: line.text !== ""

        Spinner {
            anchors.verticalCenter: parent.verticalCenter
            visible: d.check.state === "running"
            size: Theme.iconSm
        }

        Icon {
            anchors.top: parent.top
            anchors.topMargin: 2
            visible: d.check.state !== "running"
            name: d.problem === "" && d.failure === "" && d.check.state === "ok" ? "circle-check" : "circle-alert"
            size: Theme.iconSm
            color: line.color
        }

        Text {
            id: line

            width: parent.width - Theme.iconSm - parent.spacing
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: {
                if (d.failure !== "")
                    return d.failure;
                if (d.problem !== "" && (nameField.text !== "" || commandField.text !== "" || urlField.text !== ""))
                    return d.problem;
                if (d.check.state === "running")
                    return qsTr("Starting it…");
                if (d.check.state === "ok")
                    return d.check.tools.length === 1 ? qsTr("Started and listed 1 tool in %1 s").arg(d.check.secs) : qsTr("Started and listed %1 tools in %2 s").arg(d.check.tools.length).arg(d.check.secs);
                if (d.check.state === "failed")
                    return d.check.message;
                return "";
            }
            color: d.failure !== "" || (d.problem !== "" && d.check.state !== "running") || d.check.state === "failed" ? Theme.bad : d.check.state === "ok" ? Theme.ok : Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }

    leftButtons: [
        PushButton {
            visible: !d.isNew
            kind: "ghost-danger"
            iconName: "trash-2"
            text: qsTr("Delete")
            onClicked: d.deleteAsked(d.f.old)
        }
    ]

    buttons: [
        PushButton {
            iconName: "refresh-cw"
            text: qsTr("Check")
            loading: d.check.state === "running"
            enabled: d.problem === ""
            onClicked: Mcp.checkDraft(d.fields())
        },
        PushButton {
            text: qsTr("Cancel")
            onClicked: d.close()
        },
        PushButton {
            objectName: "mcp-edit-save"
            kind: "primary"
            text: d.isNew ? qsTr("Add server") : qsTr("Save")
            enabled: d.problem === ""
            onClicked: d.save()
        }
    ]
}
