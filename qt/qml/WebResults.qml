pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// What a web search found, in the Code screen's open step: the queries when there were several, then
// each page's title, site, day and a few of its words. A click opens the page in the browser. All of
// it comes from the web, so it is only ever drawn as plain text.
Rectangle {
    id: w

    // {queries, missed, more, sources: [{title, url, host, snippet, date}]} (code_rows.rs, step_text)
    property var found: ({})

    signal showAll

    implicitHeight: col.implicitHeight + 2 * Theme.space8
    radius: Theme.radiusSm
    color: Theme.inset
    border.color: Theme.line

    Column {
        id: col

        x: Theme.space10
        y: Theme.space8
        width: parent.width - 2 * Theme.space10
        spacing: Theme.space8

        Column {
            visible: (w.found.queries || []).length > 0
            width: parent.width
            spacing: Theme.space2

            Repeater {
                model: w.found.queries || []

                Row {
                    id: query

                    required property string modelData

                    width: parent.width
                    spacing: Theme.space6

                    Icon {
                        anchors.verticalCenter: parent.verticalCenter
                        name: "search"
                        size: Math.round(11 * Theme.zoom)
                        color: Theme.textMuted
                    }

                    Text {
                        width: parent.width - x
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: query.modelData
                        color: Theme.textCode
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                    }
                }
            }
        }

        Text {
            visible: !!w.found.missed
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: w.found.missed ? qsTr("Not everything was searched: %1").arg(w.found.missed) : ""
            color: Theme.warn
            font.family: Theme.fontFamily
            font.pixelSize: Theme.fontSizeSmall
        }

        Repeater {
            model: w.found.sources || []

            Item {
                id: page

                required property var modelData

                width: parent.width
                height: words.implicitHeight
                activeFocusOnTab: true
                Accessible.role: Accessible.Link
                Accessible.name: page.modelData.title || page.modelData.host
                Keys.onReturnPressed: Backend.openLink(page.modelData.url)

                FocusRing {
                    visible: page.activeFocus
                }

                Column {
                    id: words

                    width: parent.width
                    spacing: Theme.space2

                    Item {
                        width: parent.width
                        height: title.implicitHeight

                        Text {
                            id: title

                            width: Math.min(implicitWidth, parent.width - site.width - Theme.space12)
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: page.modelData.title || page.modelData.host
                            color: over.hovered ? Theme.accent : Theme.text
                            font.family: Theme.fontFamily
                            font.pixelSize: Theme.fontSizeSmall
                            font.weight: Theme.weightStrong
                        }

                        Text {
                            id: site

                            anchors.right: parent.right
                            anchors.baseline: title.baseline
                            width: Math.min(implicitWidth, Math.round(parent.width * 0.45))
                            elide: Text.ElideMiddle
                            textFormat: Text.PlainText
                            text: page.modelData.host + (page.modelData.date ? " · " + page.modelData.date : "")
                            color: Theme.textMuted
                            font.family: Theme.monoFamily
                            font.pixelSize: Theme.monoSizeSmall
                            font.wordSpacing: Theme.monoWordSpacing
                        }
                    }

                    Text {
                        visible: text !== ""
                        width: parent.width
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: page.modelData.snippet || ""
                        color: Theme.textDim
                        font.family: Theme.fontFamily
                        font.pixelSize: Theme.fontSizeSmall
                    }
                }

                HoverHandler {
                    id: over

                    cursorShape: Qt.PointingHandCursor
                }

                TapHandler {
                    onTapped: Backend.openLink(page.modelData.url)
                }
            }
        }

        PushButton {
            visible: (w.found.more || 0) > 0
            size: "sm"
            kind: "ghost"
            text: qsTr("Show %1 more").arg(w.found.more || 0)
            onClicked: w.showAll()
        }
    }
}
