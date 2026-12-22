import QtQuick
import LlmPanel

// the mark of a row: an empty ring, a tick on green, a cross on red, a spinner, or the check box
Item {
    id: mk

    // "todo", "waiting", "off", "running", "done", "already", "failed"
    property string step

    width: Math.round(16 * Theme.zoom)
    height: width

    Rectangle {
        anchors.fill: parent
        visible: mk.step === "todo" || mk.step === "waiting" || mk.step === "off"
        radius: width / 2
        color: "transparent"
        border.width: 1
        border.color: Theme.textFaint
    }

    Rectangle {
        anchors.fill: parent
        visible: mk.step === "done" || mk.step === "already" || mk.step === "failed"
        radius: width / 2
        color: mk.step === "failed" ? Theme.bad : Theme.ok

        Icon {
            anchors.centerIn: parent
            name: mk.step === "failed" ? "x" : "check"
            size: Math.round(10 * Theme.zoom)
            color: mk.step === "failed" ? Theme.textOnBad : Theme.textOnOk
        }
    }

    Spinner {
        anchors.centerIn: parent
        visible: mk.step === "running"
        size: parent.width
    }
}
