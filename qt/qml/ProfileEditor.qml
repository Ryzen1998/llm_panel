pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Dialogs
import LlmPanel

// A model profile, to add or change (the egui app's Models dialog, one profile at a time): its name,
// where the model runs, and how to reach or start it. Saving keeps which profile is in use; Use, in
// the list, changes that. While the model on this computer runs, its own profile can't change how it
// starts, and it can't be deleted (as in the egui app).
// A model elsewhere is one of DeepSeek, OpenAI or Anthropic (a key and a model are all they need), or
// another endpoint. A key saved is never shown again: only that it is set, with Replace and Remove.
// Get the list and Check are the only buttons that send anything, and only when pressed.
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
    // "deepseek" | "openai" | "anthropic" | "other"
    property string vendor: "other"
    readonly property var vendors: ["deepseek", "openai", "anthropic", "other"]
    property var companies: []
    readonly property var company: remote ? companies.find(c => c.key === vendor) || null : null
    // the models to pick from: the company's own list once it was asked for, else the ones known
    property var listed: null
    readonly property var models: listed !== null ? listed : company ? company.models : []
    readonly property var chosen: models.find(m => m.id === modelField.text.trim()) || null
    // the key: saved (`hasKey`), being typed, or to be removed when the profile is saved
    property bool replacing: false
    property bool dropping: false
    readonly property bool ownKey: !company && index >= 0 && index < profiles.length && profiles[index].is_remote && (profiles[index].vendor || "other") === "other" && profiles[index].keySet
    // the address was changed to another server: the key saved for the old one doesn't go there
    readonly property bool moved: ownKey && !Backend.sameServer(profiles[index].base_url, baseField.text)
    readonly property bool hasKey: !dropping && !replacing && (company ? company.keySet : ownKey && !moved)
    // what was asked and is on its way ("" | "list" | "check"), and what came back
    property string asking: ""
    property int ticket: 0
    property string answer: ""
    property bool answerOk: false
    // the name follows the model until it is typed
    property bool ownName: false
    // the model files there are: {gguf: [...], basalt: [...]}
    property var found: ({
            gguf: [],
            basalt: []
        })
    readonly property var files: script ? found.basalt : found.gguf
    readonly property bool running: Backend.serverState === "ready" || Backend.serverState === "loading" || Backend.serverState === "stopping"
    // the model running now is this profile's
    readonly property bool locked: running && !Backend.remote && index === active
    // Glimmer's own start script knows its files and its port
    readonly property bool glimmer: !remote && !script && index >= 0 && index < profiles.length && profiles[index].model === "glimmer-exl3-cpp/models/honkware-uncensored-sc"

    function edit(i: int) {
        seen = Backend.profileList();
        const all = JSON.parse(seen);
        unread = all.error !== undefined;
        profiles = unread ? [] : all.profiles;
        active = unread ? 0 : all.active;
        companies = unread ? [] : all.companies;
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
            vendor: "other",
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
        vendor = p.vendor || "other";
        ownName = index >= 0;
        forget();
        script = p.use_script;
        nameField.text = p.name;
        baseField.text = p.base_url;
        modelField.text = p.model;
        keyField.text = "";
        replacing = false;
        dropping = false;
        ctxField.value = p.default_ctx;
        mmprojField.text = p.mmproj;
        argsField.text = p.extra_args;
        portField.value = p.port;
    }

    // the test steps' way in (TestSteps.qml, "editor")
    function step(what: string, value: string) {
        if (what === "remote")
            setRemote(true);
        else if (what === "vendor")
            setVendor(value);
        else if (what === "key")
            keyField.text = value;
        else if (what === "model")
            modelField.text = value;
        else if (what === "base")
            baseField.text = value;
        else if (what === "name") {
            nameField.text = value;
            ownName = true;
        } else if (what === "replace")
            replacing = true;
        else if (what === "drop")
            dropping = true;
        else if (what === "list" || what === "check")
            ask(what);
        else if (what === "menu")
            modelMenu.openUnder(modelPick, true);
        else if (what === "menuclose")
            modelMenu.close();
        else if (what === "save")
            act();
    }

    function told(): var {
        return {"open": visible, "vendor": vendor, "name": nameField.text, "model": modelField.text, "hasKey": hasKey, "moved": moved, "models": models.length, "answer": answer, "ok": answerOk, "error": error, "can": actionEnabled};
    }

    // the list and the answers belong to one company and one key
    function forget() {
        listed = null;
        asking = "";
        answer = "";
        ticket++;
    }

    function setVendor(v: string) {
        if (v === vendor)
            return;
        vendor = v;
        forget();
        keyField.text = "";
        replacing = false;
        dropping = false;
        if (company) {
            setModel(company.models.length > 0 ? company.models[0] : {id: "", name: ""});
        } else {
            baseField.text = "http://127.0.0.1:11434/v1";
            modelField.text = "qwen3:latest";
            ctxField.value = 65536;
            if (!ownName)
                nameField.text = qsTr("Remote API");
        }
    }

    function setModel(m) {
        modelField.text = m.id;
        answer = "";
        if (!ownName && m.name !== "")
            nameField.text = m.name;
    }

    function ask(what: string) {
        asking = what;
        answer = "";
        ticket++;
        Backend.askCompany(ticket, what, JSON.stringify(profile()));
    }

    Connections {
        function onCompanyAnswered(ticket, text) {
            if (ticket !== ed.ticket)
                return;
            const a = JSON.parse(text);
            const what = ed.asking;
            ed.asking = "";
            ed.answerOk = a.ok;
            if (what === "list" && a.ok) {
                ed.listed = a.models;
                ed.answer = qsTr("%1 gave %2 models.").arg(ed.company ? ed.company.name : "").arg(a.models.length);
                modelMenu.openUnder(modelPick, true);
            } else {
                ed.answer = a.text;
            }
        }

        target: Backend
    }

    // Local | Remote: a new one elsewhere starts with a company
    function setRemote(on: bool) {
        if (on === remote)
            return;
        remote = on;
        if (on && index < 0 && vendor === "other" && baseField.text === "") {
            script = false;
            setVendor("anthropic");
        } else if (on && baseField.text === "") {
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
            vendor: remote ? vendor : "other",
            listed: company && chosen && chosen.listed ? chosen.listed : was.vendor === vendor && was.model === modelField.text.trim() ? was.listed : null,
            model: modelField.text.trim(),
            mmproj: mmprojField.text.trim(),
            use_script: !remote && script,
            port: Math.round(portField.value),
            base_url: baseField.text.trim(),
            newKey: hasKey ? "" : keyField.text,
            dropKey: dropping && keyField.text === "",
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
    actionEnabled: !unread && nameField.text.trim() !== "" && modelField.text.trim() !== "" && (!remote || company !== null || baseField.text.trim() !== "")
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
            onTextEdited: ed.ownName = true
            onAccepted: if (ed.actionEnabled)
                ed.act()
        }
    }

    FormRow {
        visible: !ed.glimmer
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
        label: qsTr("Company")
        note: ed.company ? qsTr("What this model reads goes to %1, and your %1 account pays for it.").arg(ed.company.name) : ""

        Segmented {
            options: ["DeepSeek", "OpenAI", "Anthropic", qsTr("Other")]
            current: ed.vendors.indexOf(ed.vendor)
            onPicked: i => ed.setVendor(ed.vendors[i])
        }
    }

    // the key of a company, before its model: the list needs it
    FormRow {
        visible: ed.remote
        label: qsTr("API key")
        note: ed.moved ? qsTr("The saved key was for the old address, so it isn't sent to this one. Type the key again if this server needs it.") : ed.dropping ? qsTr("Removed when you save.") : (ed.company && ed.hasKey ? qsTr("Used for all your %1 models. ").arg(ed.company.name) : ed.company ? qsTr("From your account on %1's site. ").arg(ed.company.name) : "") + qsTr("Kept in a file only you can read. ") + (visible ? Backend.keysNote() : "")

        Field {
            id: keyField

            visible: !ed.hasKey
            width: parent.width - (keep.visible ? keep.width + Theme.space8 : 0)
            mono: true
            echoMode: TextInput.Password
            placeholderText: ed.company ? qsTr("Paste your key") : qsTr("Optional")
            onTextEdited: ed.answer = ""
        }

        PushButton {
            id: keep

            anchors.right: parent.right
            visible: (ed.replacing || ed.dropping) && !ed.moved
            text: qsTr("Keep the old one")
            onClicked: {
                ed.replacing = false;
                ed.dropping = false;
                keyField.text = "";
            }
        }

        Row {
            visible: ed.hasKey
            height: Theme.control
            spacing: Theme.space8

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: "circle-check"
                size: Theme.iconSm
                color: Theme.ok
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                rightPadding: Theme.space8
                text: qsTr("A key is set")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                text: qsTr("Replace")
                onClicked: {
                    ed.replacing = true;
                    ed.answer = "";
                    keyField.forceActiveFocus(Qt.TabFocusReason);
                }
            }

            PushButton {
                kind: "ghost"
                text: qsTr("Remove")
                onClicked: {
                    ed.dropping = true;
                    ed.answer = "";
                }
            }
        }
    }

    FormRow {
        visible: ed.remote && !ed.company
        label: qsTr("Base URL")

        Field {
            id: baseField

            width: parent.width
            mono: true
            placeholderText: "http://host:port/v1"
        }
    }

    FormRow {
        label: ed.company ? qsTr("Model") : ed.remote ? qsTr("Model ID") : qsTr("Model file")
        enabled: !ed.locked && !ed.glimmer
        note: {
            const m = ed.chosen;
            if (!ed.company)
                return "";
            if (!m)
                return modelField.text.trim() === "" ? "" : qsTr("Not in the list: LocalLM treats it as %1's newest.").arg(ed.company.name);
            const levels = m.levels.length > 0 ? qsTr("Think %1").arg(m.levels.join(", ")) : qsTr("no thinking");
            return [m.context > 0 ? qsTr("%1 tokens").arg(m.context.toLocaleString(Qt.locale("en_US"), "f", 0)) : "", levels, m.pictures ? qsTr("takes pictures") : qsTr("no pictures")].filter(t => t !== "").join(" · ");
        }

        Field {
            id: modelField

            width: parent.width - (pick.visible ? pick.width + Theme.space8 : modelPick.visible ? modelPick.width + Theme.space8 : 0)
            mono: true
            onTextEdited: ed.answer = ""
            placeholderText: ed.company ? qsTr("Pick one, or type its ID") : ed.remote ? qsTr("e.g. gpt-4o or qwen3:32b") : ed.script ? qsTr("A .basalt file in ~/local-llm/models") : qsTr("A .gguf file in ~/local-llm/models/gguf, or a path")
        }

        Dropdown {
            id: modelPick

            anchors.right: parent.right
            visible: ed.company !== null
            text: qsTr("Choose")
            onClicked: modelMenu.openUnder(modelPick, true)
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
        visible: ed.company !== null
        label: ""

        PushButton {
            id: check

            enabled: ed.asking === "" && modelField.text.trim() !== "" && (ed.hasKey || keyField.text.trim() !== "")
            text: qsTr("Check")
            onClicked: ed.ask("check")
        }

        Spinner {
            visible: ed.asking !== ""
            x: check.width + Theme.space12
            y: Math.round((Theme.control - height) / 2)
        }

        Text {
            objectName: "company-answer"
            x: check.width + Theme.space12 + (ed.asking !== "" ? Theme.space24 : 0)
            y: Math.max(0, Math.round((Theme.control - (lineCount > 1 ? implicitHeight : contentHeight)) / 2))
            width: parent.width - x
            wrapMode: Text.Wrap
            text: ed.asking === "list" ? qsTr("Asking %1 for its models…").arg(ed.company ? ed.company.name : "") : ed.asking === "check" ? qsTr("Asking the model…") : ed.answer !== "" ? ed.answer : qsTr("Sends one tiny message to see that the key and the model work.")
            color: ed.asking !== "" || ed.answer === "" ? Theme.textMuted : ed.answerOk ? Theme.ok : Theme.bad
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }

    FormRow {
        visible: ed.remote && !ed.company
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
        visible: !ed.remote && !ed.glimmer
        label: qsTr("Launch")
        enabled: !ed.locked

        Check {
            id: scriptCheck

            y: Math.round((Theme.control - height) / 2)
            checkable: false
            checked: ed.script
            text: Qt.platform.os === "windows" ? qsTr("Use LocalLM's Basalt (basalt_config.json)") : qsTr("Use ~/local-llm/start-server.sh (Basalt)")
            onClicked: ed.script = !ed.script
        }
    }

    FormRow {
        visible: !ed.remote && !ed.script && !ed.glimmer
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
        visible: !ed.remote && !ed.script && !ed.glimmer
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
        id: modelMenu

        minWidth: Math.round(300 * Theme.zoom)
        startAtTicked: true

        Item {
            implicitWidth: menu1.implicitWidth
            implicitHeight: menu1.implicitHeight

            Text {
                id: menu1

                leftPadding: Theme.space8
                topPadding: Theme.space4
                bottomPadding: Theme.space4
                text: ed.listed !== null ? qsTr("%1's list").arg(ed.company ? ed.company.name : "") : qsTr("Models LocalLM knows")
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeCaps
                font.capitalization: Font.AllUppercase
                font.letterSpacing: Theme.capsTracking
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        // (a company's own list is long: it scrolls)
        ListView {
            id: modelList

            readonly property bool ticked: false

            implicitWidth: Math.round(300 * Theme.zoom)
            implicitHeight: Math.min(contentHeight, Math.round(312 * Theme.zoom))
            clip: true
            model: ed.models
            boundsBehavior: Flickable.StopAtBounds

            ScrollBar.vertical: Scroller {}

            delegate: MenuRow {
                required property var modelData

                width: modelList.width
                text: modelData.name
                note: modelData.context > 0 ? (modelData.context >= 1000000 ? (modelData.context / 1000000).toFixed(0) + "M" : Math.round(modelData.context / 1000) + "K") : ""
                ticked: modelField.text === modelData.id
                tickSpace: true
                onClicked: {
                    modelMenu.close();
                    ed.setModel(modelData);
                }
            }
        }

        MenuRule {}

        MenuRow {
            iconName: "refresh-cw"
            text: ed.listed !== null ? qsTr("Get the list again") : qsTr("Get the list from %1").arg(ed.company ? ed.company.name : "")
            note: ed.hasKey || keyField.text.trim() !== "" ? "" : qsTr("needs your key")
            enabled: ed.asking === "" && (ed.hasKey || keyField.text.trim() !== "")
            onClicked: {
                modelMenu.close();
                ed.ask("list");
            }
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
