pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import LlmPanel

// A model profile, to add or change (the egui app's Models dialog, one profile at a time): its name,
// where the model runs, and how to reach or start it. Saving keeps which profile is in use; Use, in
// the list, changes that. While the model on this computer runs, its own profile can't change how it
// starts, and it can't be deleted (as in the egui app).
FormDialog {
    id: ed

    property var profiles: []
    property int active: 0
    // what the profiles were read from, sent back with them; and whether they could be read at all
    property string seen: ""
    property bool unread: false
    // the profile being edited, or -1 for a new one
    property int index: -1
    property bool remote: false
    property bool script: false
    // the model files there are: {gguf: [...], basalt: [...]}
    property var found: ({
            gguf: [],
            basalt: []
        })
    readonly property var files: script ? found.basalt : found.gguf
    readonly property bool running: Backend.serverState === "ready" || Backend.serverState === "loading" || Backend.serverState === "stopping"
    // the model running now is this profile's
    readonly property bool locked: running && !Backend.remote && index === active

    function edit(i: int) {
        seen = Backend.profileList();
        const all = JSON.parse(seen);
        unread = all.error !== undefined;
        profiles = unread ? [] : all.profiles;
        active = unread ? 0 : all.active;
        index = i;
        found = JSON.parse(Backend.modelFiles());
        error = unread ? all.error : "";
        const p = i >= 0 && i < profiles.length ? profiles[i] : {
            name: qsTr("Local model"),
            is_remote: false,
            model: found.gguf.length > 0 ? found.gguf[0] : "",
            mmproj: "",
            use_script: false,
            port: 8080,
            base_url: "",
            api_key: "",
            default_ctx: 131072,
            extra_args: ""
        };
        fill(p);
        open();
        nameField.forceActiveFocus(Qt.TabFocusReason);
        nameField.selectAll();
    }

    function fill(p) {
        remote = p.is_remote;
        script = p.use_script;
        nameField.text = p.name;
        baseField.text = p.base_url;
        modelField.text = p.model;
        keyField.text = p.api_key;
        ctxField.value = p.default_ctx;
        mmprojField.text = p.mmproj;
        argsField.text = p.extra_args;
        portField.value = p.port;
    }

    // Local | Remote: a new remote endpoint starts as the egui app's does
    function setRemote(on: bool) {
        if (on === remote)
            return;
        remote = on;
        if (on && baseField.text === "") {
            if (index < 0 && nameField.text === qsTr("Local model"))
                nameField.text = qsTr("Remote API");
            baseField.text = "http://127.0.0.1:11434/v1";
            modelField.text = "qwen3:latest";
            ctxField.value = 65536;
            script = false;
        }
    }

    function profile() {
        const was = index >= 0 ? profiles[index] : {};
        return Object.assign({}, was, {
            name: nameField.text.trim(),
            is_remote: remote,
            model: modelField.text.trim(),
            mmproj: mmprojField.text.trim(),
            use_script: !remote && script,
            port: Math.round(portField.value),
            base_url: baseField.text.trim(),
            api_key: keyField.text,
            default_ctx: Math.round(ctxField.value),
            extra_args: argsField.text.trim()
        });
    }

    function save(list, active) {
        const err = Backend.saveProfiles(JSON.stringify(list), active, seen);
        if (err !== "") {
            error = err;
            return;
        }
        close();
    }

    title: index < 0 ? qsTr("Add a profile") : qsTr("Edit the profile")
    iconName: remote ? "globe" : "cpu"
    actionText: index < 0 ? qsTr("Add") : qsTr("Save")
    actionEnabled: !unread && nameField.text.trim() !== "" && modelField.text.trim() !== "" && (!remote || baseField.text.trim() !== "")
    canDelete: index >= 0 && profiles.length > 1 && !locked
    onAct: {
        const list = profiles.slice();
        if (index < 0)
            list.push(profile());
        else
            list[index] = profile();
        save(list, active);
    }
    onDeleteAsked: {
        const list = profiles.slice();
        list.splice(index, 1);
        // the same profile stays in use (the ones after the deleted one move up)
        save(list, active > index ? active - 1 : active === index ? 0 : active);
    }

    FormRow {
        label: qsTr("Name")

        Field {
            id: nameField

            width: parent.width
            onAccepted: if (ed.actionEnabled)
                ed.act()
        }
    }

    FormRow {
        label: qsTr("Runs")
        enabled: !ed.locked
        note: ed.locked ? qsTr("Stop the model to change how it starts.") : ""

        Segmented {
            options: [qsTr("On this computer"), qsTr("Elsewhere (an API)")]
            current: ed.remote ? 1 : 0
            onPicked: i => ed.setRemote(i === 1)
        }
    }

    FormRow {
        visible: ed.remote
        label: qsTr("Base URL")

        Field {
            id: baseField

            width: parent.width
            mono: true
            placeholderText: "http://host:port/v1"
        }
    }

    FormRow {
        label: ed.remote ? qsTr("Model ID") : qsTr("Model file")
        enabled: !ed.locked

        Field {
            id: modelField

            width: parent.width - (pick.visible ? pick.width + Theme.space8 : 0)
            mono: true
            placeholderText: ed.remote ? qsTr("e.g. gpt-4o or qwen3:32b") : ed.script ? qsTr("A .basalt file in ~/local-llm/models") : qsTr("A .gguf file in ~/local-llm/models/gguf, or a path")
        }

        PushButton {
            id: pick

            anchors.right: parent.right
            visible: !ed.remote
            text: qsTr("Pick…")
            onClicked: ed.files.length > 0 ? fileMenu.openUnder(pick, true) : fileDialog.open()
        }
    }

    FormRow {
        visible: ed.remote
        label: qsTr("API key")

        Field {
            id: keyField

            width: parent.width
            mono: true
            echoMode: TextInput.Password
            placeholderText: qsTr("Optional")
        }
    }

    FormRow {
        visible: ed.remote
        label: qsTr("Context")
        note: qsTr("Tokens the endpoint's model takes, 4,096 to 1,000,000.")

        NumberField {
            id: ctxField

            from: 4096
            to: 1000000
            implicitWidth: Math.round(96 * Theme.zoom)
            onCommitted: v => ctxField.value = v === null ? ctxField.value : v
        }
    }

    FormRow {
        visible: !ed.remote
        label: qsTr("Launch")
        enabled: !ed.locked

        Check {
            id: scriptCheck

            y: Math.round((Theme.control - height) / 2)
            checkable: false
            checked: ed.script
            text: Qt.platform.os === "windows" ? qsTr("Use LLM Panel's Basalt (basalt_config.json)") : qsTr("Use ~/local-llm/start-server.sh (Basalt)")
            onClicked: ed.script = !ed.script
        }
    }

    FormRow {
        visible: !ed.remote && !ed.script
        label: qsTr("mmproj")
        enabled: !ed.locked

        Field {
            id: mmprojField

            width: parent.width
            mono: true
            placeholderText: qsTr("Optional: for pictures, a file in models/gguf")
        }
    }

    FormRow {
        visible: !ed.remote && !ed.script
        label: qsTr("Extra args")
        enabled: !ed.locked

        Field {
            id: argsField

            width: parent.width
            mono: true
            placeholderText: qsTr("e.g. --spec-type draft-mtp")
        }
    }

    FormRow {
        visible: !ed.remote
        label: qsTr("Port")
        enabled: !ed.locked

        NumberField {
            id: portField

            from: 1024
            to: 65535
            onCommitted: v => portField.value = v === null ? portField.value : v
        }
    }

    PopupMenu {
        id: fileMenu

        minWidth: Math.round(280 * Theme.zoom)

        Repeater {
            model: ed.files

            MenuRow {
                required property string modelData

                text: modelData
                ticked: modelField.text === modelData
                tickSpace: true
                onClicked: {
                    fileMenu.close();
                    modelField.text = modelData;
                }
            }
        }

        MenuRule {}

        MenuRow {
            iconName: "folder-open"
            text: qsTr("Choose a file…")
            onClicked: {
                fileMenu.close();
                fileDialog.open();
            }
        }
    }

    FileDialog {
        id: fileDialog

        title: qsTr("Choose the model file")
        nameFilters: [qsTr("Models (*.gguf *.basalt)"), qsTr("All files (*)")]
        onAccepted: modelField.text = decodeURIComponent(selectedFile.toString().replace(/^file:\/\//, ""))
    }
}
