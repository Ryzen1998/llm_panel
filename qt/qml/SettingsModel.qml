pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// Settings › Model (design/screens/settings-model.png): the profiles (the egui app's Models dialog:
// add, edit, delete, use), the model on this computer (its context, when it starts and stops, its
// file and its log) and the memory in use now.
SettingsSheet {
    id: pg

    readonly property var profiles: JSON.parse(Backend.profiles !== "" ? Backend.profiles : "[]")
    readonly property var active: {
        for (const p of profiles)
            if (p.active)
                return p;
        return profiles.length > 0 ? profiles[0] : null;
    }
    readonly property bool remote: Backend.remote
    readonly property string server: Backend.serverState
    // a model runs on this computer: the profiles stay as they are until it stops
    // (the Code screen works with it too: Chat can move on to a model elsewhere)
    readonly property bool shared: !!active && (s.code_plan_model === active.id || s.code_build_model === active.id)
    readonly property bool running: !remote && (server === "ready" || server === "loading" || server === "stopping")
    readonly property var choices: JSON.parse(Backend.contextChoices())
    readonly property bool glimmer: !remote && Backend.glimmer
    readonly property string contextText: {
        if (glimmer) {
            for (const p of JSON.parse(Backend.presetChoices()))
                if (p.key === Backend.preset)
                    return qsTr("%1 · %2 tokens").arg(p.label).arg(p.context);
        }
        for (const c of choices)
            if (c.tokens === Backend.contextChoice)
                return qsTr("%1 tokens").arg(c.label);
        return Backend.contextSize;
    }
    property var file: ({
            path: "",
            size: "",
            found: false
        })
    // the idle time to come back to when it is turned on again
    property int lastIdle: 20
    readonly property int idle: pg.s.idle_unload_mins || 0
    readonly property string localWhy: qsTr("Only for a model on this computer: this profile's runs elsewhere.")

    // the model opened to the user's other devices (share::ShareView)
    readonly property var share: JSON.parse(Backend.share !== "" ? Backend.share : "{}")
    readonly property var devices: share.using || []
    // "laptop", "laptop and phone", "laptop and 2 more"
    readonly property string deviceNames: devices.length < 2 ? devices[0] || "" : devices.length === 2 ? qsTr("%1 and %2").arg(devices[0]).arg(devices[1]) : qsTr("%1 and %2 more").arg(devices[0]).arg(devices.length - 1)

    // another model on this computer listens on another port, so the address changes with the model
    readonly property bool portsDiffer: !!active && profiles.some(p => !p.remote && p.address !== active.address)

    readonly property alias editor: profileEditor
    readonly property alias newKey: newKeyDialog
    readonly property alias contextMenu: ctxMenu

    signal logAsked
    signal glimmerAsked

    // Copy, and that it was: `source` gives the text when it's pressed ("" copies nothing)
    component CopyButton: PushButton {
        id: copier

        property string what
        property var source
        property bool copied: false

        anchors.verticalCenter: parent ? parent.verticalCenter : undefined
        iconName: copied ? "check" : "copy"
        text: copied ? qsTr("Copied") : qsTr("Copy")
        Accessible.name: what
        onClicked: {
            const t = source() || "";
            if (t === "")
                return;
            Tools.copy(t);
            copied = true;
            copiedTimer.restart();
        }

        Timer {
            id: copiedTimer

            interval: 1500
            onTriggered: copier.copied = false
        }
    }

    // RAM or video memory: its name and amount over a wide meter
    component Gauge: Item {
        id: gauge

        property string name
        property real used: 0
        property real total: 0

        Text {
            y: Math.round(14 * Theme.zoom)
            text: gauge.name
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.letterSpacing: Theme.capsTracking
        }

        Text {
            anchors.right: parent.right
            y: Math.round(13 * Theme.zoom)
            text: gauge.total > 0 ? qsTr("%1 of %2 GB").arg(gauge.used.toFixed(1)).arg(gauge.total.toFixed(1)) : qsTr("none found")
            color: Theme.textDim
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Meter {
            y: Math.round(32 * Theme.zoom)
            width: parent.width
            cells: 24
            value: gauge.total > 0 ? gauge.used / gauge.total : 0
            tone: value > 0.95 ? "bad" : value > 0.85 ? "warn" : ""
        }
    }

    function refresh() {
        file = JSON.parse(Backend.modelFile(active && !active.remote ? active.file : ""));
    }

    key: "model"
    onVisibleChanged: if (visible)
        refresh()
    onActiveChanged: if (visible)
        refresh()
    onIdleChanged: if (idle > 0)
        lastIdle = idle

    SettingSection {
        title: qsTr("Models")
        caption: (pg.profiles.length === 1 ? qsTr("1 profile") : qsTr("%1 profiles").arg(pg.profiles.length)) + (pg.running ? qsTr(" · switching stops the one that runs") : "")
        first: true
        tools: [
            // the second model, while it isn't in the list
            PushButton {
                objectName: "model-glimmer"
                visible: Qt.platform.os === "linux" && !pg.profiles.some(p => p.glimmer)
                iconName: "download"
                text: qsTr("Set up Glimmer…")
                onClicked: pg.glimmerAsked()
            },
            PushButton {
                iconName: "plus"
                text: qsTr("Add a profile")
                onClicked: profileEditor.edit(-1)
            }
        ]

        Repeater {
            model: pg.profiles

            Item {
                id: prof

                required property var modelData
                required property int index
                readonly property bool hit: SettingsSearch.shows(prof, [modelData.name, modelData.model, modelData.url, qsTr("profile endpoint")])

                visible: hit
                width: parent ? parent.width : 0
                height: Math.round(51 * Theme.zoom) + 1

                Rectangle {
                    id: tile

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.round(28 * Theme.zoom)
                    height: width
                    radius: Theme.radius
                    color: prof.modelData.active ? Theme.accentSoft : Theme.bg3
                    border.color: prof.modelData.active ? "transparent" : Theme.lineStrong

                    Icon {
                        anchors.centerIn: parent
                        name: prof.modelData.remote ? "globe" : "cpu"
                        size: Theme.icon
                        color: prof.modelData.active ? Theme.accent : Theme.textDim
                    }
                }

                Column {
                    x: tile.width + Theme.space12
                    anchors.verticalCenter: parent.verticalCenter
                    width: tail.x - x - Theme.space12
                    spacing: Math.round(3 * Theme.zoom)

                    Row {
                        spacing: Theme.space8

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: prof.modelData.name
                            color: Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSize
                            font.weight: Theme.weightStrong
                        }

                        Tag {
                            anchors.verticalCenter: parent.verticalCenter
                            visible: prof.modelData.active
                            text: qsTr("In use")
                            tone: "accent"
                        }
                    }

                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: (prof.modelData.company !== "" ? [prof.modelData.company, prof.modelData.model, prof.modelData.noKey ? qsTr("no API key") : ""] : prof.modelData.remote ? [qsTr("remote"), prof.modelData.url, prof.modelData.model] : [qsTr("on this computer"), prof.modelData.engine, prof.modelData.address, prof.modelData.model]).filter(t => t !== "").join(" · ")
                        color: Theme.textMuted
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }
                }

                Row {
                    id: tail

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.space12

                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: prof.modelData.active
                        spacing: Theme.space6

                        StatusDot {
                            anchors.verticalCenter: parent.verticalCenter
                            tone: pg.server === "ready" ? "ok" : pg.server === "loading" || pg.server === "stopping" ? "busy" : pg.server === "failed" ? "bad" : ""
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            text: pg.server === "failed" ? qsTr("stopped unexpectedly") : pg.server
                            color: pg.server === "failed" ? Theme.bad : Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                        }
                    }

                    PushButton {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !prof.modelData.active
                        size: "sm"
                        text: qsTr("Use")
                        // (another one on this computer: the two change places)
                        enabled: !pg.running || !prof.modelData.remote || pg.shared
                        onClicked: Backend.selectProfile(prof.index)
                    }

                    IconButton {
                        anchors.verticalCenter: parent.verticalCenter
                        size: "sm"
                        iconName: "pencil"
                        text: qsTr("Edit %1").arg(prof.modelData.name)
                        onClicked: profileEditor.edit(prof.index)
                    }
                }

                Rectangle {
                    anchors.bottom: parent.bottom
                    width: parent.width
                    height: 1
                    color: Theme.line
                }
            }
        }
    }

    SettingSection {
        title: pg.active ? pg.active.name : qsTr("The model")
        caption: pg.remote ? qsTr("a model elsewhere") : qsTr("the model on this computer")

        SettingRow {
            label: pg.glimmer ? qsTr("How it runs") : qsTr("Context size")
            desc: pg.remote ? "" : pg.glimmer ? (Backend.presetNow !== "" ? qsTr("Runs as %1 now. ").arg(Backend.presetNow) : "") + qsTr("Automatic looks at the card's free memory at each start: Fast if it fits, else Low memory. Changing it while the model runs reloads it.") : qsTr("How much of a conversation the model sees. Changing it while the model runs reloads it.")
            why: pg.remote ? qsTr("Set in the profile (the pencil above): the endpoint's model has its own.") : ""
            words: qsTr("tokens ctx window context preset fast low memory safe")

            Dropdown {
                id: ctxButton

                objectName: "contextSize"
                anchors.verticalCenter: parent.verticalCenter
                text: pg.contextText
                enabled: pg.server !== "stopping"
                onClicked: ctxMenu.openUnder(ctxButton, true)
            }
        }

        SettingRow {
            label: qsTr("Start the model when you send")
            desc: qsTr("A message sent while the model is stopped starts it, then goes. So does a request from another device.")
            why: pg.remote ? pg.localWhy : ""
            words: qsTr("auto start load")

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: pg.s.auto_start === true
                onClicked: pg.set("auto_start", !checked)
            }
        }

        SettingRow {
            label: qsTr("Stop the model when idle")
            desc: pg.deviceNames !== "" ? qsTr("In use from %1: the time starts again when that ends.").arg(pg.deviceNames) : qsTr("Frees the GPU after this long without a request, from here or from another device.")
            why: pg.remote ? pg.localWhy : ""
            words: qsTr("unload idle timeout")

            NumberField {
                anchors.verticalCenter: parent.verticalCenter
                enabled: pg.idle > 0
                value: pg.idle > 0 ? pg.idle : pg.lastIdle
                from: 1
                to: 120
                unit: qsTr("min")
                onCommitted: v => v !== null && pg.set("idle_unload_mins", v)
            }

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: pg.idle > 0
                onClicked: pg.set("idle_unload_mins", checked ? 0 : pg.lastIdle)
            }
        }

        SettingRow {
            label: qsTr("Use from my other devices")
            desc: pg.share.note || qsTr("Opens this model to your own Tailscale network, and to no other, while LocalLM is open. A device needs the address and the key.")
            why: pg.remote ? pg.localWhy : pg.share.state === "windows" ? qsTr("Not available on Windows yet.") : ""
            words: qsTr("tailscale network remote share address key phone laptop endpoint")

            Row {
                anchors.verticalCenter: parent.verticalCenter
                visible: pg.share.on === true && !pg.remote && words.text !== ""
                spacing: Theme.space6

                StatusDot {
                    anchors.verticalCenter: parent.verticalCenter
                    tone: pg.share.state === "on" ? "ok" : pg.share.state === "failed" ? "bad" : "busy"
                }

                Text {
                    id: words

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, Math.round(240 * Theme.zoom))
                    elide: Text.ElideRight
                    text: pg.deviceNames !== "" ? qsTr("in use from %1").arg(pg.deviceNames) : ({
                            "starting": qsTr("opening"),
                            "on": qsTr("open"),
                            "no-tailscale": qsTr("waiting for Tailscale"),
                            "taken": qsTr("port in use"),
                            "failed": qsTr("not open")
                        })[pg.share.state] || ""
                    textFormat: Text.PlainText
                    color: pg.share.state === "failed" ? Theme.bad : Theme.textMuted
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.monoSizeSmall
                    font.wordSpacing: Theme.monoWordSpacing
                }
            }

            Toggle {
                anchors.verticalCenter: parent.verticalCenter
                checkable: false
                checked: pg.s.share === true
                onClicked: pg.set("share", !checked)
            }
        }

        SettingRow {
            visible: hit && pg.share.on === true && !pg.remote && desc !== ""
            label: qsTr("Address for other devices")
            desc: pg.share.url || ""
            note: pg.portsDiffer ? qsTr("The port at its end changes when you use another model.") : ""
            mono: true
            words: qsTr("tailscale url endpoint copy")

            CopyButton {
                what: qsTr("Copy the address")
                source: () => pg.share.url
            }
        }

        SettingRow {
            visible: hit && pg.share.on === true && !pg.remote && desc !== ""
            label: qsTr("The same address by name")
            desc: pg.share.name_url || ""
            mono: true
            words: qsTr("tailscale url endpoint copy magicdns")

            CopyButton {
                what: qsTr("Copy the address by name")
                source: () => pg.share.name_url
            }
        }

        SettingRow {
            visible: hit && pg.share.on === true && !pg.remote && pg.share.state !== "windows"
            label: qsTr("Key for other devices")
            desc: qsTr("Goes where a program asks for an API key. Without it nothing gets through.")
            words: qsTr("tailscale api key password copy")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("New key…")
                onClicked: newKeyDialog.ask()
            }

            CopyButton {
                what: qsTr("Copy the key")
                source: () => Backend.shareKey(false)
            }
        }

        SettingRow {
            visible: hit && pg.share.on === true && !pg.remote && desc !== ""
            label: qsTr("Model name for other devices")
            desc: pg.share.model || ""
            note: pg.glimmer ? qsTr("Works with programs that speak OpenAI's chat format, not Anthropic's: Claude Code needs Qwen.") : ""
            mono: true
            words: qsTr("tailscale model id copy")

            CopyButton {
                what: qsTr("Copy the model name")
                source: () => pg.share.model
            }
        }

        SettingRow {
            readonly property int tokens: pg.share.context || 0

            visible: hit && pg.share.on === true && !pg.remote && (pg.share.model || "") !== ""
            label: qsTr("Context for other devices")
            desc: tokens > 0 ? qsTr("%1 tokens").arg(tokens.toLocaleString(Qt.locale("en_US"), "f", 0)) : qsTr("known once the model runs")
            mono: true
            words: qsTr("tailscale context window length tokens copy")

            CopyButton {
                visible: (pg.share.context || 0) > 0
                what: qsTr("Copy the context")
                source: () => String(pg.share.context || "")
            }
        }

        SettingRow {
            label: qsTr("Model file")
            desc: pg.file.path === "" ? "" : pg.file.found ? pg.file.path + " · " + pg.file.size : qsTr("%1 · not found").arg(pg.file.path)
            why: pg.remote ? qsTr("The model is on the endpoint's computer.") : ""
            mono: true
            words: qsTr("gguf weights path")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                iconName: "folder-open"
                text: qsTr("Show in folder")
                onClicked: Backend.openFolder("model", pg.active ? pg.active.file : "")
            }
        }

        SettingRow {
            label: qsTr("Server log")
            desc: qsTr("What %1 printed while loading and answering.").arg(pg.active && pg.active.engine !== "" ? pg.active.engine : qsTr("the server"))
            why: pg.remote ? qsTr("The endpoint's server keeps its own log.") : ""
            words: qsTr("output errors")

            PushButton {
                anchors.verticalCenter: parent.verticalCenter
                iconName: "scroll-text"
                text: qsTr("Open the log")
                hint: "Ctrl L"
                onClicked: pg.logAsked()
            }
        }
    }

    SettingSection {
        title: qsTr("Memory in use")
        caption: qsTr("now")

        Row {
            id: meters

            readonly property bool hit: SettingsSearch.shows(meters, ["RAM VRAM GPU memory"])
            readonly property int cell: (width - spacing) / 2

            visible: hit
            width: parent ? parent.width : 0
            height: Math.round(52 * Theme.zoom)
            spacing: Math.round(32 * Theme.zoom)

            Gauge {
                width: meters.cell
                height: meters.height
                name: "RAM"
                used: Backend.ramUsed
                total: Backend.ramTotal
            }

            Gauge {
                width: meters.cell
                height: meters.height
                name: "VRAM"
                used: Backend.vramUsed
                total: Backend.vramTotal
            }
        }
    }

    ProfileEditor {
        id: profileEditor
    }

    AskDialog {
        id: newKeyDialog

        title: qsTr("Make a new key?")
        text: qsTr("The key you have now stops working at once, on every device that uses it. A reply on its way to one is cut off.")
        okText: qsTr("Make a new key")
        cancelText: qsTr("Keep this one")
        danger: true
        onAccepted: {
            const k = Backend.shareKey(true);
            if (k !== "") {
                Tools.copy(k);
                Backend.toast(qsTr("The new key is copied: paste it on your other devices."), false, false);
            }
        }
    }

    ContextMenu {
        id: ctxMenu
    }
}
