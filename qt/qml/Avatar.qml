import QtQuick
import LlmPanel

// The square beside a message: grey for you, the soft accent for the model.
Rectangle {
    id: a

    property bool user: false

    width: Theme.avatar
    height: Theme.avatar
    radius: Theme.radius
    color: user ? Theme.bg4 : Theme.accentSoft

    Icon {
        anchors.centerIn: parent
        name: a.user ? "user" : "sparkles"
        size: Math.round(13 * Theme.zoom)
        color: a.user ? Theme.textDim : Theme.accent
    }
}
