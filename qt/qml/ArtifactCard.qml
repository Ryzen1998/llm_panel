import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts
import LlmPanel

// An artifact in a reply: its title and kind, "Writing" while it streams, and Open.
BlockFrame {
    id: b

    required property string title
    required property string lang
    required property string artState
    required property int lines
    readonly property string kindName: ({ html: "Web page", react: "React", svg: "SVG", mermaid: "Diagram", markdown: "Document" })[lang] || "Artifact"

    signal open(int row)

    Rectangle {
        width: Math.min(parent.width, 480)
        height: 64
        radius: Theme.radius
        color: Theme.surface
        border.color: Theme.border

        RowLayout {
            anchors.fill: parent
            anchors.margins: 12
            spacing: 12

            Rectangle {
                Layout.preferredWidth: 40
                Layout.preferredHeight: 40
                radius: 8
                color: Theme.accentSoft

                Label {
                    anchors.centerIn: parent
                    text: ({ html: "</>", react: "JSX", svg: "SVG", mermaid: "⇄", markdown: "MD" })[b.lang] || "?"
                    color: Theme.accent
                    font.family: Theme.monoFamily
                    font.pixelSize: Theme.fontSizeSmall
                    font.weight: Font.DemiBold
                }
            }

            Column {
                Layout.fillWidth: true
                spacing: 2

                Label {
                    width: parent.width
                    text: b.title !== "" ? b.title : b.kindName
                    color: Theme.text
                    font.weight: Font.DemiBold
                    elide: Text.ElideRight
                }

                Label {
                    width: parent.width
                    text: b.artState === "done" ? b.kindName + " · " + qsTr("%n line(s)", "", b.lines) : qsTr("Writing · %n line(s)", "", b.lines)
                    color: Theme.textDim
                    font.pixelSize: Theme.fontSizeSmall
                    elide: Text.ElideRight
                }
            }

            Button {
                objectName: "open"
                text: qsTr("Open")
                enabled: b.artState === "done"
                onClicked: b.open(b.index)
            }
        }
    }
}
