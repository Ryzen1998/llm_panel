import QtQuick
import QtQuick.Controls.Basic
import QtQml.Models
import LlmPanel

// One chat's messages, a row per block. Only the rows in view (and a screen's worth around them)
// exist; rows of the same kind are reused as the list scrolls. While the end is in view the list
// follows it, so a reply that grows stays visible; scrolling up stops that until the end is
// reached again.
ListView {
    id: view

    property bool follow: true
    // the message under the pointer (its reply shows its actions), or -1
    property int hoveredMsg: -1
    // the row of the artifact the pane shows, or -1
    property int openRow: -1

    signal openArtifact(int row)
    signal openArtifactCode(int row)

    function hover(msg: int, inside: bool) {
        if (inside)
            hoveredMsg = msg;
        else if (hoveredMsg === msg)
            hoveredMsg = -1;
    }

    clip: true
    reuseItems: true
    cacheBuffer: 1600
    boundsBehavior: Flickable.StopAtBounds
    onMovementStarted: follow = false
    onAtYEndChanged: if (atYEnd)
        follow = true
    onContentHeightChanged: if (follow)
        Qt.callLater(positionViewAtEnd)

    Connections {
        function onModelReset() {
            view.follow = true;
            view.hoveredMsg = -1;
            Qt.callLater(view.positionViewAtEnd);
        }

        target: view.model
    }

    delegate: DelegateChooser {
        role: "kind"

        DelegateChoice {
            roleValue: "user"

            UserBlock {
                width: view.width
                hot: view.hoveredMsg === msg
                onHover: inside => view.hover(msg, inside)
            }
        }

        DelegateChoice {
            roleValue: "text"

            TextBlock {
                width: view.width
                hot: view.hoveredMsg === msg
                onHover: inside => view.hover(msg, inside)
            }
        }

        DelegateChoice {
            roleValue: "code"

            CodeBlock {
                width: view.width
                hot: view.hoveredMsg === msg
                onHover: inside => view.hover(msg, inside)
            }
        }

        DelegateChoice {
            roleValue: "artifact"

            ArtifactCard {
                width: view.width
                hot: view.hoveredMsg === msg
                shown: view.openRow === index
                onHover: inside => view.hover(msg, inside)
                onOpen: row => view.openArtifact(row)
                onOpenCode: row => view.openArtifactCode(row)
            }
        }
    }

    ScrollBar.vertical: Scroller {
        atEdge: true
        // taking the thumb is scrolling too: without this the list would pull back to the end
        onPressedChanged: if (pressed)
            view.follow = false
    }
}
