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
    readonly property string contextText: {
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

    readonly property alias editor: profileEditor
    readonly property alias contextMenu: ctxMenu

    signal logAsked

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
        caption: (pg.profiles.length === 1 ? qsTr("1 profile") : qsTr("%1 profiles").arg(pg.profiles.length)) + (pg.running ? qsTr(" · stop the model to switch") : "")
        first: true
        tools: [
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
                        enabled: !pg.running || (pg.shared && prof.modelData.remote)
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
            label: qsTr("Context size")
            desc: pg.remote ? "" : qsTr("How much of a conversation the model sees. Changing it while the model runs reloads it.")
            why: pg.remote ? qsTr("Set in the profile (the pencil above): the endpoint's model has its own.") : ""
            words: qsTr("tokens ctx window")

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
            desc: qsTr("A message sent while the model is stopped starts it, then goes.")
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
            desc: qsTr("Frees the GPU after this long without a request.")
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

    ContextMenu {
        id: ctxMenu
    }
}
