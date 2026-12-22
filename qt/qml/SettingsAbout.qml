pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// Settings › About (design/screens/settings-about.png): the app and its version, what runs now,
// and the open-source parts shipped inside it, with their licences. The Code screen's agent is
// DeepSeek Harness (a later step); the design's jcode isn't part of the Qt app.
SettingsSheet {
    id: pg

    readonly property var info: JSON.parse(Backend.about())
    readonly property var running: [[qsTr("LocalLM"), info.version], [qsTr("Model"), Backend.modelName], [qsTr("Engine"), Backend.engine], [qsTr("Coding agent"), qsTr("DeepSeek Harness · with the Code screen")], ["Qt", info.qt], [qsTr("Graphics card"), info.gpu !== "" ? info.gpu : qsTr("none found")]]
    readonly property var parts: [["Qt 6", "LGPL v3"], ["Inter", "SIL Open Font License 1.1"], ["Adwaita Mono", "SIL Open Font License 1.1"], ["JetBrains Mono", "SIL Open Font License 1.1"], [qsTr("Lucide icons"), "ISC"], [qsTr("Phosphor icons"), "MIT"], ["Alpine.js", "MIT"], ["anime.js", "MIT"], ["Apache ECharts", "Apache 2.0"], ["Babel", "MIT"], ["Bootstrap", "MIT"], ["cannon-es", "MIT"], ["canvas-confetti", "ISC"], ["Chart.js", "MIT"], ["D3", "ISC"], ["date-fns", "MIT"], ["dayjs", "MIT"], ["DOMPurify", "Apache 2.0"], ["EasyMDE", "MIT"], ["FileSaver", "MIT"], ["Font Awesome Free", "CC BY 4.0, SIL OFL 1.1, MIT"], ["github-markdown-css", "MIT"], ["highlight.js", "BSD 3-Clause"], ["Howler", "MIT"], ["html2canvas", "MIT"], ["jQuery", "MIT"], ["jsPDF", "MIT"], ["JSZip", "MIT"], ["KaTeX", "MIT"], ["Leaflet", "BSD 2-Clause"], ["lodash", "MIT"], ["markdown-it", "MIT"], ["marked", "MIT"], ["mathjs", "Apache 2.0"], ["Matter.js", "MIT"], ["Mermaid", "MIT"], ["Moment.js", "MIT"], ["Motion", "MIT"], ["p5.js", "LGPL 2.1"], ["PapaParse", "MIT"], ["Phaser", "MIT"], ["PixiJS", "MIT"], ["Plotly.js", "MIT"], ["React", "MIT"], ["React Markdown, remark, rehype", "MIT"], ["React Router", "MIT"], ["React Three Fiber, drei", "MIT"], ["Recharts", "MIT"], ["SheetJS", "Apache 2.0"], ["SortableJS", "MIT"], ["Tailwind CSS", "MIT"], ["three.js", "MIT"], ["Tone.js", "MIT"], ["Vue", "MIT"], ["zustand", "MIT"]]

    signal setupAsked

    // a line of a table: a name, and its value in mono at the right
    component Line: Item {
        id: line

        required property var modelData
        readonly property bool hit: SettingsSearch.shows(line, [modelData[0], modelData[1]])

        visible: hit
        width: parent ? parent.width : 0
        height: Math.round(31 * Theme.zoom) + 1

        Text {
            height: parent.height - 1
            verticalAlignment: Text.AlignVCenter
            text: line.modelData[0]
            color: Theme.text
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSize
        }

        Text {
            anchors.right: parent.right
            width: parent.width - Math.round(130 * Theme.zoom)
            height: parent.height - 1
            verticalAlignment: Text.AlignVCenter
            horizontalAlignment: Text.AlignRight
            elide: Text.ElideRight
            text: line.modelData[1]
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeSmall
            font.wordSpacing: Theme.monoWordSpacing
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: 1
            color: Theme.line
        }
    }

    key: "about"

    Item {
        width: parent ? parent.width : 0
        height: Math.round(61 * Theme.zoom)
        visible: !SettingsSearch.active

        Rectangle {
            id: logo

            y: Math.round(16 * Theme.zoom)
            width: Math.round(36 * Theme.zoom)
            height: width
            radius: Theme.radiusLg
            color: Theme.accent

            Icon {
                anchors.centerIn: parent
                name: "mark"
                size: Math.round(22 * Theme.zoom)
                color: Theme.textOnAccent
            }
        }

        Column {
            x: logo.width + Theme.space16
            anchors.verticalCenter: logo.verticalCenter
            spacing: Theme.space2

            Text {
                text: "LocalLM"
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Math.round(20 * Theme.zoom)
                font.weight: Theme.weightStrong
            }

            Text {
                text: qsTr("version %1 · %2").arg(pg.info.version).arg(pg.info.system)
                color: Theme.textMuted
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }
        }

        Row {
            anchors.right: parent.right
            anchors.verticalCenter: logo.verticalCenter
            spacing: Theme.space16

            PushButton {
                iconName: "external-link"
                text: qsTr("Source on GitHub")
                onClicked: Backend.openLink("https://github.com/Ryzen1998/llm_panel")
            }

            // (the list at the left has it too: it goes where there is no room)
            PushButton {
                visible: pg.width >= Math.round(460 * Theme.zoom)
                iconName: "wand-sparkles"
                text: qsTr("Run setup again…")
                onClicked: pg.setupAsked()
            }
        }
    }

    SettingSection {
        title: qsTr("What's running")
        first: SettingsSearch.active

        Repeater {
            model: pg.running

            Line {}
        }
    }

    SettingSection {
        title: qsTr("Open-source parts")
        caption: qsTr("shipped inside the app")

        Repeater {
            model: pg.parts

            Line {}
        }
    }
}
