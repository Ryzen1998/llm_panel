pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The quit prompt. Quitting asks only when it would stop something: it says how many processes are
// running and names the first few, with nothing to click. "Keep running" has the keyboard; Esc, the
// cross and a click on it close the prompt and nothing stops.
Popup {
    id: prompt

    required property RunningWatch watch
    // whatever else quitting would end, one sentence each, above the processes' line:
    // "The agent is in the middle of a task; quitting stops it."
    property list<string> reasons: []
    readonly property int count: watch.alive

    // "Quit and stop them": stop everything, then quit. The prompt has closed by then.
    signal quitRequested

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.round(460 * Theme.zoom)
    padding: 0
    modal: true
    focus: true
    closePolicy: Popup.CloseOnEscape
    onOpened: keep.forceActiveFocus(Qt.TabFocusReason)

    Overlay.modal: Rectangle {
        color: Theme.scrim
    }

    background: Floating {
        level: "dialog"
        inset: 0
    }

    contentItem: Column {
        Item {
            width: parent.width
            height: Math.round(40 * Theme.zoom)

            Text {
                x: Theme.space16
                anchors.verticalCenter: parent.verticalCenter
                text: qsTr("Quit LLM Panel?")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSize
                font.weight: Theme.weightStrong
            }

            IconButton {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space8
                anchors.verticalCenter: parent.verticalCenter
                iconName: "x"
                text: qsTr("Keep running")
                Keys.onReturnPressed: click()
                Keys.onEnterPressed: click()
                onClicked: prompt.close()
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: 1
                color: Theme.line
            }
        }

        Item {
            width: parent.width
            height: body.height + Math.round(14 * Theme.zoom) + Theme.space4

            Column {
                id: body

                x: Theme.space16
                y: Math.round(14 * Theme.zoom)
                width: parent.width - 2 * Theme.space16
                spacing: Theme.space10

                Repeater {
                    model: prompt.reasons

                    delegate: Text {
                        required property string modelData

                        width: body.width
                        text: modelData
                        textFormat: Text.PlainText
                        wrapMode: Text.WordWrap
                        lineHeight: Math.round(19 * Theme.zoom)
                        lineHeightMode: Text.FixedHeight
                        color: Theme.textDim
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSize
                    }
                }

                Text {
                    width: body.width
                    visible: prompt.count > 0 || prompt.reasons.length === 0
                    // only numbers and these words go into the marked-up line
                    text: prompt.count === 0 ? qsTr("Nothing is running any more.") : "<font color=\"" + Theme.text + "\">" + (prompt.count === 1 ? qsTr("1 process is running") : qsTr("%1 processes are running").arg(prompt.count)) + "</font>" + (prompt.count === 1 ? qsTr("; quitting stops it.") : qsTr("; quitting stops them."))
                    textFormat: Text.StyledText
                    wrapMode: Text.WordWrap
                    lineHeight: Math.round(19 * Theme.zoom)
                    lineHeightMode: Text.FixedHeight
                    color: Theme.textDim
                    font.family: Theme.fontFamily
                    font.pixelSize: Theme.fontSize
                }

                // which ones: the first few, then how many more
                Rectangle {
                    width: body.width
                    height: named.height + 2
                    visible: prompt.count > 0
                    radius: Theme.radius
                    color: Theme.inset
                    border.color: Theme.lineStrong

                    Column {
                        id: named

                        x: 1
                        y: 1
                        width: parent.width - 2

                        Repeater {
                            model: prompt.watch.firstAlive

                            delegate: RunningRow {
                                required property var modelData
                                required property int index

                                width: named.width
                                watch: prompt.watch
                                plain: true
                                last: index === prompt.watch.firstAlive.length - 1 && prompt.count <= prompt.watch.firstAlive.length
                                key: modelData.key
                                kind: modelData.kind
                                label: modelData.label
                                project: modelData.project
                                status: modelData.status
                                exitCode: modelData.exitCode
                                startedMs: modelData.startedMs
                                endedMs: modelData.endedMs
                                addresses: modelData.addresses
                            }
                        }

                        Item {
                            width: named.width
                            height: Math.round(26 * Theme.zoom)
                            visible: prompt.count > prompt.watch.firstAlive.length

                            Text {
                                x: Math.round(33 * Theme.zoom)
                                anchors.verticalCenter: parent.verticalCenter
                                text: qsTr("and %1 more").arg(prompt.count - prompt.watch.firstAlive.length)
                                color: Theme.textMuted
                                font.family: Theme.monoFamily
                                font.pixelSize: Theme.monoSizeSmall
                                font.wordSpacing: Theme.monoWordSpacing
                            }
                        }
                    }
                }

                // the well stands 12 px over the buttons' row
                Item {
                    width: 1
                    height: Theme.space2
                    visible: prompt.count > 0
                }
            }
        }

        Item {
            width: parent.width
            height: Theme.controlLg + Theme.space10 + Theme.space12

            Row {
                anchors.right: parent.right
                anchors.rightMargin: Theme.space12
                y: Theme.space10
                spacing: Theme.space6

                PushButton {
                    id: keep

                    size: "lg"
                    text: qsTr("Keep running")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: prompt.close()
                }

                PushButton {
                    size: "lg"
                    kind: "danger"
                    text: prompt.count === 0 ? qsTr("Quit") : prompt.count === 1 ? qsTr("Quit and stop it") : qsTr("Quit and stop them")
                    Keys.onReturnPressed: click()
                    Keys.onEnterPressed: click()
                    onClicked: {
                        prompt.close();
                        prompt.quitRequested();
                    }
                }
            }
        }
    }

    enter: Transition {
        NumberAnimation {
            property: "opacity"
            from: 0
            to: 1
            duration: Theme.dur
        }
    }
}
