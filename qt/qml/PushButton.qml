import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// A button with words on it.
//   kind: "default" (outlined), "primary" (the one main action of a place), "danger" (destructive),
//         "ghost" (no outline until the pointer is on it), "ghost-danger" (a ghost in red: a dialog's Delete)
//   size: "sm" 22 px (in headers and rows), "md" 24 px, "lg" 28 px (approvals, dialogs)
AbstractButton {
    id: b

    property string kind: "default"
    property string size: "md"
    property string iconName: ""
    // a key hint after the label: "Y", "Ctrl N"
    property string hint: ""
    // or an icon as the hint: "corner-down-left" for Enter
    property string hintIcon: ""
    // the work it started is under way: a spinner takes the icon's place and clicks do nothing
    property bool loading: false
    readonly property bool filled: kind === "primary" || kind === "danger"
    readonly property color ink: {
        if (!enabled)
            return Theme.textFaint;
        if (kind === "primary")
            return Theme.textOnAccent;
        if (kind === "danger")
            return Theme.textOnBad;
        if (kind === "ghost-danger")
            return Theme.bad;
        if (loading || (kind === "ghost" && !hovered && !down))
            return Theme.textDim;
        return Theme.text;
    }
    readonly property color fill: {
        if (!enabled)
            return kind === "ghost" || kind === "ghost-danger" ? "transparent" : kind === "default" ? Theme.bg2 : Theme.bg3;
        if (kind === "primary")
            return down || loading ? Theme.accentPressed : hovered ? Theme.accentHover : Theme.accent;
        if (kind === "danger")
            return down ? Theme.badPressed : hovered ? Theme.badHover : Theme.bad;
        if (kind === "ghost" || kind === "ghost-danger")
            return down ? Theme.pressTint : hovered ? Theme.hoverTint : "transparent";
        return down ? Theme.bg5 : hovered ? Theme.bg4 : Theme.bg3;
    }
    readonly property color edge: {
        if (kind === "ghost" || kind === "ghost-danger")
            return "transparent";
        if (!enabled)
            return kind === "default" ? Theme.line : Theme.lineStrong;
        if (filled)
            return fill;
        if (visualFocus)
            return Theme.accent;
        return down || hovered ? Theme.lineHover : Theme.lineStrong;
    }

    implicitHeight: size === "sm" ? Theme.controlSm : size === "lg" ? Theme.controlLg : Theme.control
    implicitWidth: row.implicitWidth + 2 * (size === "sm" ? Theme.space8 : size === "lg" ? Theme.space12 : Theme.space10)
    hoverEnabled: true
    focusPolicy: Qt.TabFocus

    background: Rectangle {
        radius: Theme.radiusSm
        color: b.fill
        border.color: b.edge

        FocusRing {
            visible: b.visualFocus
            gap: b.filled ? 1 : 0
            tone: b.kind === "danger" ? Theme.tint(Theme.bad, 0.45) : Theme.focusRing
        }

        Behavior on color {
            ColorAnimation {
                duration: Theme.durFast
            }
        }
    }

    contentItem: Item {
        Row {
            id: row

            anchors.centerIn: parent
            spacing: Theme.space6

            Spinner {
                anchors.verticalCenter: parent.verticalCenter
                visible: b.loading
                color: b.filled ? b.ink : Theme.textDim
                track: b.filled ? Theme.tint(b.ink, 0.25) : Theme.bg5
            }

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                visible: b.iconName !== "" && !b.loading
                name: b.iconName
                size: Math.round(13 * Theme.zoom)
                color: b.filled || !b.enabled || b.kind === "ghost-danger" ? b.ink : Theme.textDim
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                visible: b.text !== ""
                text: b.text
                color: b.ink
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
                font.weight: b.filled ? Theme.weightStrong : Theme.weightRegular
            }

            Item {
                // the hint sits 4 px nearer the button's edge than a label does
                anchors.verticalCenter: parent.verticalCenter
                visible: b.hint !== "" || b.hintIcon !== ""
                implicitWidth: key.implicitWidth - Theme.space4
                implicitHeight: key.implicitHeight

                Kbd {
                    id: key

                    text: b.hint
                    iconName: b.hintIcon
                    fill: !b.enabled ? Theme.bg3 : b.filled ? Theme.tint(b.ink, 0.16) : Theme.tint("#ffffff", 0.08)
                    ink: !b.enabled ? Theme.textFaint : b.filled ? Theme.tint(b.ink, 0.75) : Theme.textDim
                }
            }
        }
    }

    // nothing happens while it is busy
    MouseArea {
        anchors.fill: parent
        visible: b.loading
    }
}
