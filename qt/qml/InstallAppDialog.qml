pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// "Install as app": the artifact gets a window of its own and a place in the app menu (the Start
// menu on Windows), and on the desktop if asked; internet access only if asked (off by default).
// The icon is drawn from the name while it is typed; the launchers get the same picture. `install` asks for it; whoever does it sets `phase` to "busy",
// then "done" or "failed" (with `failure`, what to say).
DialogPopup {
    id: d

    // the artifact
    property string artifactTitle
    property string kindWord: "app"
    property int version: 1
    property int versions: 1
    property string chatTitle
    // where this system keeps apps; whether there is a desktop folder to put one on
    property bool windows: false
    property bool canDesktop: true
    // "ask" | "busy" | "done" | "failed"
    property string phase: "ask"
    property string failure
    property alias name: field.text
    property alias desktop: desk.checked
    property alias internet: net.checked
    readonly property string cleanName: field.text.trim().replace(/\s+/g, " ")
    readonly property string nameError: cleanName === "" ? qsTr("Give it a name.") : cleanName.length > 60 ? qsTr("A name can be 60 characters at most.") : ""
    // the artifact has saved something in the pane
    property bool hasSaved: false
    readonly property string menuWords: windows ? qsTr("the Start menu") : qsTr("your app menu")

    signal install(string name, bool desktop, bool internet)
    signal openApp

    function submit() {
        if (phase === "done")
            openApp();
        else if (phase !== "busy" && nameError === "")
            install(cleanName, desk.checked, net.checked);
    }

    iconName: "app-window"
    title: phase === "done" ? qsTr("Installed") : qsTr("Install as app")
    closePolicy: phase === "busy" ? Popup.NoAutoClose : Popup.CloseOnEscape
    onAboutToShow: {
        if (field.text === "")
            field.text = artifactTitle;
    }
    onOpened: {
        field.forceActiveFocus();
        field.selectAll();
    }

    // the name and the icon it gives
    Item {
        visible: d.phase !== "done"
        width: d.bodyWidth
        height: Math.round(48 * Theme.zoom)

        AppIcon {
            name: d.cleanName !== "" ? d.cleanName : d.artifactTitle
            size: Math.round(48 * Theme.zoom)
        }

        Field {
            id: field

            x: Math.round(60 * Theme.zoom)
            width: parent.width - x
            size: "lg"
            enabled: d.phase !== "busy"
            placeholderText: qsTr("Name")
            error: d.nameError
            Accessible.name: qsTr("The app's name")
            Keys.onReturnPressed: d.submit()
            Keys.onEnterPressed: d.submit()
        }

        Text {
            x: field.x
            y: field.height + Math.round(6 * Theme.zoom)
            width: field.width
            visible: field.error === ""
            text: d.kindWord + " · v" + d.version + " of " + d.versions + (d.chatTitle !== "" ? " · from “" + d.chatTitle + "”" : "")
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }
    }

    Check {
        id: desk

        visible: d.phase !== "done" && d.canDesktop
        enabled: d.phase !== "busy"
        text: qsTr("Also put it on the desktop")
    }

    // internet access: a switch, off unless turned on here or later (in the app's window or the list)
    Item {
        visible: d.phase !== "done"
        width: d.bodyWidth
        height: netText.y + netText.implicitHeight

        Icon {
            y: Math.round((netTitle.implicitHeight - size) / 2)
            name: "globe"
            size: Math.round(13 * Theme.zoom)
            color: net.checked ? Theme.accent : Theme.textMuted
        }

        Text {
            id: netTitle

            x: Math.round(13 * Theme.zoom) + Theme.space8
            text: qsTr("Internet access")
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        Text {
            id: netText

            x: netTitle.x
            y: netTitle.implicitHeight + Theme.space2
            width: net.x - x - Theme.space16
            text: qsTr("Lets it load and send things on the internet. It can never reach this computer or your local network.")
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Theme.textMuted
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }

        Toggle {
            id: net

            anchors.right: parent.right
            y: Math.round((netTitle.implicitHeight - height) / 2)
            enabled: d.phase !== "busy"
            Accessible.name: qsTr("Internet access")
        }
    }

    Text {
        visible: d.phase !== "done"
        width: d.bodyWidth
        text: qsTr("It opens in its own window from %1, even when LocalLM is closed, and keeps its own saved data.").arg(d.menuWords) + (d.hasSaved ? " " + qsTr("It starts with a copy of what's saved here.") : "")
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: Theme.textMuted
        font.family: Theme.fontFamily
        font.pixelSize: Theme.fontSizeSmall
        lineHeight: Math.round(17 * Theme.zoom)
        lineHeightMode: Text.FixedHeight
    }

    // what went wrong, when it did
    Rectangle {
        visible: d.phase === "failed"
        width: d.bodyWidth
        height: why.implicitHeight + 2 * Theme.space8
        radius: Theme.radiusSm
        color: Theme.badSoft
        border.color: Theme.badLine

        Icon {
            x: Theme.space10
            y: Theme.space8 + Theme.space2
            name: "circle-alert"
            size: Math.round(13 * Theme.zoom)
            color: Theme.bad
        }

        Text {
            id: why

            x: Theme.space10 + Math.round(13 * Theme.zoom) + Theme.space8
            y: Theme.space8
            width: parent.width - x - Theme.space10
            text: d.failure
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Theme.bad
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }
    }

    // done: where to find it
    Item {
        visible: d.phase === "done"
        width: d.bodyWidth
        height: Math.max(Math.round(48 * Theme.zoom), doneText.y + doneText.implicitHeight) + Theme.space4

        AppIcon {
            name: d.cleanName
            size: Math.round(48 * Theme.zoom)
        }

        Text {
            id: doneTitle

            x: Math.round(60 * Theme.zoom)
            y: Theme.space2
            width: parent.width - x
            text: qsTr("%1 is installed").arg(d.cleanName)
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
            font.weight: Theme.weightStrong
        }

        Text {
            id: doneText

            x: doneTitle.x
            y: doneTitle.y + doneTitle.implicitHeight + Theme.space4
            width: parent.width - x
            text: (d.desktop ? qsTr("Find it in %1 and on your desktop.") : qsTr("Find it in %1.")).arg(d.menuWords) + " " + qsTr("It runs on its own, without LocalLM or the model.")
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Theme.textDim
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
            lineHeight: Math.round(17 * Theme.zoom)
            lineHeightMode: Text.FixedHeight
        }
    }

    buttons: [
        PushButton {
            size: "lg"
            text: d.phase === "done" ? qsTr("Done") : qsTr("Cancel")
            enabled: d.phase !== "busy"
            onClicked: d.close()
        },
        PushButton {
            size: "lg"
            kind: "primary"
            text: d.phase === "done" ? qsTr("Open it") : d.phase === "busy" ? qsTr("Installing") : qsTr("Install")
            hintIcon: d.phase === "busy" ? "" : "corner-down-left"
            loading: d.phase === "busy"
            enabled: d.phase === "done" || d.nameError === ""
            onClicked: d.submit()
        }
    ]
}
