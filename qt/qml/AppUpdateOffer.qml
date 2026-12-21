import QtQuick
import LlmPanel
import "AppText.js" as AppText

// Under an artifact's row in a reply, when an app made from an earlier version of it is installed:
// "Your app Pomodoro Timer runs v1." and Update to v2. What the app saved stays. After the update it
// says so, with Undo (the app keeps the copy it had); `phase` "failed" says what went wrong.
// It sits inside the row's frame, under a hairline, so it reads as part of the artifact.
Item {
    id: o

    property string appName
    property int appVersion: 1
    property int version: 2
    // "offer" | "busy" | "done" | "failed"
    property string phase: "offer"
    property string failure

    signal update
    signal undo

    implicitHeight: Math.max(Math.round(34 * Theme.zoom), label.implicitHeight + 2 * Theme.space8) + 1

    Rectangle {
        width: parent.width
        height: 1
        color: Theme.line
    }

    Icon {
        id: icon

        x: Theme.space12
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: 1
        name: o.phase === "done" ? "circle-check" : o.phase === "failed" ? "circle-alert" : "app-window"
        size: Theme.iconSm
        color: o.phase === "done" ? Theme.ok : o.phase === "failed" ? Theme.bad : Theme.textMuted
    }

    Text {
        id: label

        anchors.left: icon.right
        anchors.leftMargin: Theme.space8
        anchors.right: actions.left
        anchors.rightMargin: Theme.space12
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: 1
        textFormat: Text.StyledText
        text: {
            if (o.phase === "failed")
                return qsTr("Couldn't update %1: %2").arg(AppText.esc(o.appName)).arg(AppText.esc(o.failure));
            const name = "<font color=\"" + Theme.text + "\">" + AppText.esc(o.appName) + "</font>";
            if (o.phase === "done")
                return qsTr("%1 runs v%2 now. What it saved stays.").arg(name).arg(o.version);
            return qsTr("Your app %1 runs v%2.").arg(name).arg(o.appVersion);
        }
        wrapMode: Text.Wrap
        color: o.phase === "failed" ? Theme.bad : Theme.textDim
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
    }

    Row {
        id: actions

        anchors.right: parent.right
        anchors.rightMargin: Theme.space6
        anchors.verticalCenter: parent.verticalCenter
        anchors.verticalCenterOffset: 1
        spacing: Theme.space6

        PushButton {
            visible: o.phase !== "done"
            size: "sm"
            iconName: o.phase === "failed" ? "" : "arrow-up"
            text: o.phase === "failed" ? qsTr("Try again") : qsTr("Update to v%1").arg(o.version)
            loading: o.phase === "busy"
            onClicked: o.update()
        }

        PushButton {
            visible: o.phase === "done"
            size: "sm"
            kind: "ghost"
            iconName: "undo-2"
            text: qsTr("Undo")
            onClicked: o.undo()
        }
    }
}
