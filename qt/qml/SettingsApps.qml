import QtQuick
import LlmPanel

// Settings › Apps: the artifacts installed as apps (InstalledApps), from `Apps`. A search shows
// the page when its words are about apps. What Apps reports done or failed goes to the toast.
Item {
    id: pg

    property string key: "apps"
    property string current
    readonly property bool found: SettingsSearch.matches([qsTr("Apps"), qsTr("installed apps"), qsTr("internet access"), qsTr("app menu"), qsTr("desktop")])
    readonly property var apps: JSON.parse(Apps.list)
    readonly property alias list: installed

    signal toast(string words, bool bad)

    visible: SettingsSearch.active ? found : current === key
    width: parent ? parent.width : 0
    height: installed.implicitHeight
    onVisibleChanged: if (visible)
        Apps.refresh()

    InstalledApps {
        id: installed

        width: parent.width
        apps: pg.apps
        windows: Apps.windows
        folder: Apps.folder
        onOpen: id => Apps.open(id)
        onUpdate: id => Apps.updateFromChat(id)
        onRemove: id => Apps.remove(id)
        onSetDesktop: (id, on) => Apps.setDesktop(id, on)
        onSetInternet: (id, on) => Apps.setInternet(id, on)
        onShowFolder: id => Apps.showFolder(id)
    }

    Connections {
        target: Apps

        function onFinished(op, id, error) {
            if (!pg.visible || op === "refresh" || op === "install")
                return;
            if (error !== "")
                pg.toast(error, true);
            else if (op === "remove")
                pg.toast(qsTr("Removed"), false);
            else if (op === "update")
                pg.toast(qsTr("Updated. What it saved stays."), false);
        }
    }
}
