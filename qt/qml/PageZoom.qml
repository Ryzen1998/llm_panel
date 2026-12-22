import QtQuick
import QtQuick.Controls.Basic
import QtWebEngine
import LlmPanel

// How large an artifact's page is shown, the same in the pane and in an installed app's window
// (feature `webengine`). A drawing (an SVG image, a diagram) changes its size itself, round the
// pointer (`zoom.js`), and says so here; its buttons stand in the corner over it: smaller, its size
// (100 % with a click), larger, all of it, and Save as PNG or SVG. Any other page has the web
// engine's zoom, and the buttons only while it isn't at 100 %. Ctrl and the wheel, Ctrl + - 0 and 9.
// Plain wheel turns never stop here: they are the page's.
Item {
    id: zoom

    required property WebEngineView web
    // the artifact's kind
    property string kind
    // its keys count: the keyboard is in the pane, or it's an app's window
    property bool keys: false
    readonly property bool drawing: kind === "svg" || kind === "mermaid"
    // of its own size; 0: there's no drawing (one with an error, or none yet)
    property int percent: drawing ? 0 : 100
    // "fit" while all of it is shown
    property string mode: ""
    readonly property bool usable: visible && percent > 0
    property real wheelTurn: 0

    // a file of the drawing is asked for: "png", "png-clear" (no background), "svg"
    signal exportAsked(string what)

    readonly property var steps: [25, 33, 50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400, 500]

    // Another page is on its way.
    function reset() {
        percent = drawing ? 0 : 100;
        mode = "";
        wheelTurn = 0;
        web.zoomFactor = 1;
    }

    onDrawingChanged: reset()

    // what a drawing's page says of its size; true if this was that
    function message(m): bool {
        if (m.t !== "zoom")
            return false;
        if (drawing) {
            percent = Math.max(0, Math.min(1000000, Number(m.z) || 0));
            mode = String(m.mode);
        }
        return true;
    }

    // "in", "out", "full" (100 %), "fit"
    function go(what: string) {
        if (!usable)
            return;
        if (drawing) {
            web.runJavaScript("window.lpView && lpView(" + JSON.stringify(what) + ")");
            return;
        }
        const up = steps.find(s => s > percent), down = steps.slice().reverse().find(s => s < percent);
        setPage(what === "in" ? up || percent : what === "out" ? down || percent : 100);
    }

    function setPage(to: real) {
        percent = Math.round(Math.max(25, Math.min(500, to)));
        web.zoomFactor = percent / 100;
    }

    function exportAs(what: string) {
        if (!usable || !drawing)
            return;
        exportAsked(what);
        web.runJavaScript("window.lpExport && lpExport(" + JSON.stringify(what) + ")");
    }

    anchors.fill: parent

    WheelHandler {
        enabled: !zoom.drawing
        acceptedModifiers: Qt.ControlModifier
        acceptedDevices: PointerDevice.AllDevices
        onWheel: event => {
            zoom.wheelTurn += event.angleDelta.y;
            // (a touchpad's small turns add up to a step one can see)
            if (Math.abs(zoom.wheelTurn) < 30)
                return;
            zoom.setPage(zoom.percent * Math.pow(1.1, Math.max(-2, Math.min(2, zoom.wheelTurn / 120))));
            zoom.wheelTurn = 0;
        }
    }

    Shortcut {
        sequences: ["Ctrl+=", "Ctrl++"]
        enabled: zoom.keys && zoom.usable
        onActivated: zoom.go("in")
    }

    Shortcut {
        sequence: "Ctrl+-"
        enabled: zoom.keys && zoom.usable
        onActivated: zoom.go("out")
    }

    Shortcut {
        sequence: "Ctrl+0"
        enabled: zoom.keys && zoom.usable
        onActivated: zoom.go("full")
    }

    Shortcut {
        sequence: "Ctrl+9"
        enabled: zoom.keys && zoom.usable && zoom.drawing
        onActivated: zoom.go("fit")
    }

    Floating {
        id: bar

        objectName: "zoomBar"
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.margins: Theme.space12
        visible: zoom.percent > 0 && (zoom.drawing || zoom.percent !== 100)
        inset: Theme.space2 + 1

        // (nothing between the buttons gets through to the page)
        Item {
            implicitWidth: row.implicitWidth
            implicitHeight: row.implicitHeight
            width: implicitWidth
            height: implicitHeight

            MouseArea {
                anchors.fill: parent
                acceptedButtons: Qt.AllButtons
            }

            Row {
                id: row

                spacing: Theme.space2

                IconButton {
                    iconName: "minus"
                    text: qsTr("Smaller")
                    hint: "Ctrl −"
                    onClicked: zoom.go("out")
                }

                AbstractButton {
                    id: size

                    objectName: "zoomPercent"
                    implicitHeight: Theme.control
                    implicitWidth: Math.max(Math.round(50 * Theme.zoom), words.implicitWidth + 2 * Theme.space6)
                    hoverEnabled: true
                    focusPolicy: Qt.TabFocus
                    text: qsTr("Its own size, 100 %")
                    onClicked: zoom.go("full")

                    background: Rectangle {
                        radius: Theme.radiusSm
                        color: size.down ? Theme.pressTint : size.hovered ? Theme.hoverTint : "transparent"

                        FocusRing {
                            visible: size.visualFocus
                        }
                    }

                    contentItem: Text {
                        id: words

                        horizontalAlignment: Text.AlignHCenter
                        verticalAlignment: Text.AlignVCenter
                        text: qsTr("%1 %").arg(zoom.percent)
                        color: size.hovered || size.visualFocus ? Theme.text : Theme.textDim
                        font.family: Theme.monoFamily
                        font.pixelSize: Theme.monoSizeSmall
                        font.wordSpacing: Theme.monoWordSpacing
                    }

                    Tip {
                        text: size.text
                        hint: "Ctrl 0"
                        visible: size.hovered && !size.down
                    }
                }

                IconButton {
                    iconName: "plus"
                    text: qsTr("Larger")
                    hint: "Ctrl +"
                    onClicked: zoom.go("in")
                }

                IconButton {
                    visible: zoom.drawing
                    iconName: "maximize"
                    text: qsTr("Show all of it")
                    hint: "Ctrl 9"
                    checked: zoom.mode === "fit"
                    onClicked: zoom.go("fit")
                }

                Rectangle {
                    visible: zoom.drawing
                    anchors.verticalCenter: parent.verticalCenter
                    width: 1
                    height: Math.round(14 * Theme.zoom)
                    color: Theme.line
                }

                IconButton {
                    id: exports

                    objectName: "exportDrawing"
                    visible: zoom.drawing
                    iconName: "download"
                    text: qsTr("Save as a picture…")
                    checked: menu.opened
                    onClicked: menu.openUnder(exports, true)
                }
            }
        }
    }

    PopupMenu {
        id: menu

        MenuRow {
            text: qsTr("PNG")
            onClicked: {
                menu.close();
                zoom.exportAs("png");
            }
        }

        MenuRow {
            text: qsTr("PNG without background")
            onClicked: {
                menu.close();
                zoom.exportAs("png-clear");
            }
        }

        MenuRow {
            text: qsTr("SVG")
            onClicked: {
                menu.close();
                zoom.exportAs("svg");
            }
        }
    }
}
