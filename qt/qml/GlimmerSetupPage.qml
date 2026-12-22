pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The setup wizard's second page, inside SetupPage: Muse Glimmer 1.5 30B on its own engine. First
// what it needs of this computer, each missing part with the command for the user to run; then the
// five parts it fetches and builds, and one button. The work and the words are `GlimmerSetup`.
Column {
    id: page

    readonly property var v: JSON.parse(GlimmerSetup.view !== "" ? GlimmerSetup.view : "{}")
    readonly property string phase: v.phase || "looking"
    readonly property bool busy: phase === "running"
    // nothing to install: it's here, or the folder is somebody else's
    readonly property bool settled: v.state === "installed" || v.state === "foreign"

    signal closed

    spacing: 0

    component Words: Text {
        color: Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
        textFormat: Text.PlainText
        elide: Text.ElideRight
    }

    component Mono: Text {
        color: Theme.textMuted
        font.family: Theme.monoFamily
        font.pixelSize: Theme.monoSizeSmall
        font.wordSpacing: Theme.monoWordSpacing
        textFormat: Text.PlainText
        elide: Text.ElideRight
    }

    component Gap: Item {
        width: 1
        height: Theme.space16
    }

    // a word that opens a page in the browser
    component Link: PushButton {
        required property string url

        kind: "ghost"
        size: "sm"
        iconName: "external-link"
        Accessible.role: Accessible.Link
        onClicked: Backend.openLink(url)
    }

    Row {
        visible: page.phase === "looking"
        spacing: Theme.space8

        Spinner {
            anchors.verticalCenter: parent.verticalCenter
        }

        Text {
            text: qsTr("Looking at this computer…")
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }
    }

    // installed, somebody else's folder, no room, or what went wrong
    Rectangle {
        id: notice

        readonly property bool good: page.v.state === "installed"
        readonly property string words: good ? (page.phase === "done" ? qsTr("Glimmer is installed. Pick it under the chats, then press Start.") : qsTr("Installed in %1. There's nothing to do: pick it under the chats.").arg(page.v.home || "")) : page.v.state === "foreign" ? page.v.foreign : page.phase === "error" ? page.v.error : page.phase === "start" ? page.v.full : ""

        visible: page.phase !== "looking" && words !== ""
        width: parent.width
        height: said.implicitHeight + 2 * Theme.space12
        radius: Theme.radius
        color: good ? Theme.bg2 : page.phase === "error" ? Theme.badSoft : Theme.warnSoft
        border.color: good ? Theme.lineStrong : page.phase === "error" ? Theme.badLine : Theme.warnLine

        Icon {
            x: Theme.space12
            y: Theme.space12
            name: notice.good ? "check" : "circle-alert"
            size: Theme.iconSm
            color: notice.good ? Theme.ok : page.phase === "error" ? Theme.bad : Theme.warn
        }

        Text {
            id: said

            objectName: "glimmer-notice"
            x: Math.round(36 * Theme.zoom)
            y: Theme.space12
            width: parent.width - x - Theme.space12
            wrapMode: Text.Wrap
            maximumLineCount: 8
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: notice.words
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }
    }

    Gap {
        visible: notice.visible
    }

    // what it needs of this computer
    Column {
        visible: page.phase === "start" && !page.settled
        width: parent.width

        Repeater {
            model: page.phase === "start" && !page.settled ? page.v.needs : []

            Item {
                id: need

                required property var modelData
                readonly property bool missing: modelData.state === "missing"
                readonly property bool more: (modelData.fix || "") !== "" || (modelData.link || "") !== ""

                width: page.width
                height: Math.round(26 * Theme.zoom) + (more && missing ? Math.round(30 * Theme.zoom) : 0)

                Icon {
                    id: tick

                    y: Math.round(6 * Theme.zoom)
                    name: need.missing ? "x" : need.modelData.state === "ok" ? "check" : "circle"
                    size: Theme.iconSm
                    color: need.missing ? Theme.bad : need.modelData.state === "ok" ? Theme.ok : Theme.textMuted
                }

                Words {
                    x: Math.round(28 * Theme.zoom)
                    anchors.verticalCenter: tick.verticalCenter
                    width: Math.round(120 * Theme.zoom)
                    text: need.modelData.name
                    color: Theme.text
                }

                Words {
                    x: Math.round(152 * Theme.zoom)
                    anchors.verticalCenter: tick.verticalCenter
                    width: parent.width - x
                    text: need.modelData.detail
                    color: need.missing ? Theme.bad : Theme.textMuted
                }

                Row {
                    x: Math.round(152 * Theme.zoom)
                    y: Math.round(27 * Theme.zoom)
                    visible: need.missing && need.more
                    spacing: Theme.space8

                    Rectangle {
                        visible: need.modelData.fix !== ""
                        width: cmd.implicitWidth + 2 * Theme.space8
                        height: Theme.controlSm
                        radius: Theme.radiusSm
                        color: Theme.inset
                        border.color: Theme.lineStrong

                        Mono {
                            id: cmd

                            anchors.centerIn: parent
                            text: need.modelData.fix
                            color: Theme.textDim
                        }
                    }

                    PushButton {
                        visible: need.modelData.fix !== ""
                        size: "sm"
                        iconName: "copy"
                        text: qsTr("Copy")
                        Accessible.name: qsTr("Copy the command for %1").arg(need.modelData.name)
                        onClicked: Tools.copy(need.modelData.fix)
                    }

                    Link {
                        visible: need.modelData.link !== ""
                        text: qsTr("NVIDIA's page")
                        url: need.modelData.link
                    }
                }
            }
        }

        Gap {}
    }

    Rectangle {
        visible: parts.visible
        width: parent.width
        height: 1
        color: Theme.line
    }

    // its parts
    Column {
        id: parts

        visible: page.phase !== "looking" && !page.settled
        width: parent.width

        Repeater {
            model: parts.visible ? page.v.rows : []

            Item {
                id: row

                required property var modelData
                readonly property bool bar: modelData.frac >= 0

                width: page.width
                height: Math.round(46 * Theme.zoom) + (bar ? Theme.space8 : 0)

                StepMark {
                    y: Math.round(15 * Theme.zoom)
                    step: row.modelData.state
                }

                Column {
                    x: Math.round(28 * Theme.zoom)
                    y: Math.round(6 * Theme.zoom)
                    width: parent.width - x - right.width - Theme.space16
                    spacing: Theme.space2

                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        text: row.modelData.title
                        color: row.modelData.state === "waiting" ? Theme.textDim : Theme.text
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                        font.weight: Theme.weightStrong
                    }

                    Words {
                        width: parent.width
                        text: row.modelData.detail
                        color: row.modelData.state === "failed" ? Theme.bad : row.modelData.state === "running" ? Theme.textDim : Theme.textMuted
                    }
                }

                Mono {
                    id: right

                    anchors.right: parent.right
                    y: Math.round(16 * Theme.zoom)
                    text: row.modelData.right
                }

                Rectangle {
                    x: Math.round(28 * Theme.zoom)
                    y: Math.round(46 * Theme.zoom)
                    visible: row.bar
                    width: parent.width - x
                    height: Math.round(3 * Theme.zoom)
                    radius: height / 2
                    color: Theme.bg4

                    Rectangle {
                        width: Math.max(0, Math.min(1, row.modelData.frac)) * parent.width
                        height: parent.height
                        radius: height / 2
                        color: row.modelData.state === "failed" ? Theme.bad : Theme.accent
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

        Gap {}
    }

    // what the install says, the last five lines
    Rectangle {
        id: logBox

        visible: page.busy && (page.v.log || []).length > 0
        width: parent.width
        height: logText.implicitHeight + 2 * Theme.space12
        radius: Theme.radius
        color: Theme.inset
        border.color: Theme.lineStrong

        Column {
            id: logText

            x: Theme.space12
            y: Theme.space12
            width: parent.width - 2 * Theme.space12
            spacing: Math.round(3 * Theme.zoom)

            Repeater {
                model: page.v.log || []

                Mono {
                    required property string modelData
                    required property int index

                    width: logText.width
                    text: modelData
                    color: index === (page.v.log || []).length - 1 ? Theme.textDim : Theme.textMuted
                }
            }
        }
    }

    Gap {
        visible: logBox.visible
    }

    // whose they are
    Column {
        visible: page.phase === "start" && !page.settled
        width: parent.width
        spacing: Theme.space4

        Words {
            width: parent.width
            wrapMode: Text.Wrap
            text: qsTr("The engine is free software under the AGPL. The model has terms of its own. LocalLM only downloads and starts them.")
            color: Theme.textMuted
        }

        Row {
            x: -Theme.space8
            spacing: Theme.space4

            Link {
                text: qsTr("Engine")
                url: page.v.engine || ""
            }

            Link {
                text: qsTr("Model and its terms")
                url: page.v.model || ""
            }

            Link {
                text: qsTr("Drafter")
                url: page.v.drafter || ""
            }
        }

        Item {
            width: 1
            height: Theme.space8
        }
    }

    Item {
        visible: page.phase !== "looking"
        width: parent.width
        height: Theme.controlLg

        Row {
            id: buttons

            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.space8

            PushButton {
                objectName: "glimmer-install"
                visible: page.phase === "start" && !page.settled
                enabled: page.v.can === true
                size: "lg"
                kind: "primary"
                iconName: "download"
                text: page.v.state === "begun" ? qsTr("Carry on") : qsTr("Install Glimmer")
                onClicked: GlimmerSetup.begin()
            }

            PushButton {
                objectName: "glimmer-retry"
                visible: page.phase === "error"
                size: "lg"
                kind: "primary"
                iconName: "refresh-cw"
                text: qsTr("Try again")
                onClicked: GlimmerSetup.begin()
            }

            PushButton {
                objectName: "glimmer-cancel"
                visible: page.busy
                size: "lg"
                text: qsTr("Cancel")
                onClicked: GlimmerSetup.cancel()
            }

            PushButton {
                objectName: "glimmer-look"
                visible: page.phase === "start" && page.v.state !== "installed" && !page.v.can || page.v.state === "foreign"
                size: "lg"
                iconName: "refresh-cw"
                text: qsTr("Look again")
                onClicked: GlimmerSetup.look()
            }

            PushButton {
                objectName: "glimmer-close"
                visible: !page.busy
                size: "lg"
                kind: page.phase === "done" ? "primary" : "default"
                text: page.phase === "done" ? qsTr("Done") : qsTr("Close")
                onClicked: page.closed()
            }
        }

        Mono {
            anchors.left: buttons.right
            anchors.leftMargin: Theme.space12
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            visible: !page.settled
            text: page.v.foot || ""
            color: page.phase === "start" && page.v.full ? Theme.warn : Theme.textMuted
        }
    }
}
