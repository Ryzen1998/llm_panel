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

    signal openArtifact(int row)

    clip: true
    reuseItems: true
    cacheBuffer: 1600
    boundsBehavior: Flickable.StopAtBounds
    topMargin: 18
    bottomMargin: 18
    onMovementStarted: follow = false
    onAtYEndChanged: if (atYEnd)
        follow = true
    onContentHeightChanged: if (follow)
        Qt.callLater(positionViewAtEnd)

    Connections {
        function onModelReset() {
            view.follow = true;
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
            }
        }

        DelegateChoice {
            roleValue: "text"

            TextBlock {
                width: view.width
            }
        }

        DelegateChoice {
            roleValue: "code"

            CodeBlock {
                width: view.width
            }
        }

        DelegateChoice {
            roleValue: "artifact"

            ArtifactCard {
                width: view.width
                onOpen: row => view.openArtifact(row)
            }
        }
    }

    ScrollBar.vertical: ScrollBar {}
}
