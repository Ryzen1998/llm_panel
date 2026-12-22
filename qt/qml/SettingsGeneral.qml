import QtQuick
import LlmPanel

// Settings › General (design/screens/settings-general.png): the theme, the text size, the send key, the
// notification and the chats' titles; where the data is.
SettingsSheet {
    id: pg

    // the text sizes: Theme.zoom, and the egui app's text_size is 14.5 px at 100 %
    readonly property var zooms: [0.9, 1, 1.1, 1.25]
    readonly property int step: {
        const z = (pg.s.text_size || 14.5) / 14.5;
        let best = 1;
        for (let i = 0; i < zooms.length; i++)
            if (Math.abs(zooms[i] - z) < Math.abs(zooms[best] - z))
                best = i;
        return best;
    }
    property var chats: ({
            count: 0,
            bytes: 0
        })

    function refresh() {
        chats = JSON.parse(Backend.chatsSize());
    }

    function size(bytes: real): string {
        return bytes >= 1048576 ? qsTr("%1 MB").arg((bytes / 1048576).toFixed(1)) : qsTr("%1 KB").arg(Math.max(1, Math.round(bytes / 1024)));
    }

    key: "general"
    onVisibleChanged: if (visible)
        refresh()

    SettingSection {
        title: qsTr("Theme")
        caption: qsTr("applies at once, everywhere")
        first: true

        SettingRow {
            label: qsTr("Go with the desktop")
            desc: qsTr("Follows the desktop's light or dark setting, with a theme for each.")
            words: qsTr("theme appearance system light dark automatic night")

            Toggle {
                objectName: "followDesktop"
                checkable: false
                checked: pg.s.theme === "system"
                // turned off, the theme on show stays; turned on, it's the one for its own half
                onClicked: {
                    if (checked) {
                        pg.set("theme", Theme.key);
                        return;
                    }
                    pg.set(Theme.dark ? "theme_dark" : "theme_light", Theme.key);
                    pg.set("theme", "system");
                }
            }
        }

        Item {
            // (as SettingRow's: found by its words)
            readonly property bool hit: SettingsSearch.shows(this, [qsTr("theme appearance colours light dark"), ...Theme.list.map(t => t.name)])

            visible: hit
            width: parent ? parent.width : 0
            implicitHeight: picker.height + Theme.space16 + Theme.space12

            ThemePicker {
                id: picker

                y: Theme.space16
                width: parent.width
                settings: pg.s
                onChanged: (name, value) => pg.set(name, value)
            }
        }
    }

    SettingSection {
        title: qsTr("General")
        caption: qsTr("how LocalLM looks and behaves")

        SettingRow {
            label: qsTr("Text size")
            desc: qsTr("Scales everything together: text, rows and spacing.")
            words: qsTr("zoom font scale bigger smaller")

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: Math.round(pg.zooms[pg.step] * 100) + " %"
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            Segmented {
                objectName: "textSize"
                options: [qsTr("Small"), qsTr("Default"), qsTr("Large"), qsTr("Larger")]
                current: pg.step
                onPicked: i => pg.set("text_size", Math.round(14.5 * pg.zooms[i] * 1000) / 1000)
            }
        }

        SettingRow {
            label: qsTr("Enter sends the message")
            desc: qsTr("When off, Enter starts a new line and Ctrl+Enter sends.")
            words: qsTr("keyboard return send")

            Toggle {
                objectName: "enterSends"
                checkable: false
                checked: pg.s.enter_sends === true
                onClicked: pg.set("enter_sends", !checked)
            }
        }

        SettingRow {
            label: qsTr("Tell me when a reply is done")
            desc: qsTr("A desktop notification, only while LocalLM isn't in front.")
            words: qsTr("notify notification")

            Toggle {
                checkable: false
                checked: pg.s.notify_done === true
                onClicked: pg.set("notify_done", !checked)
            }
        }

        SettingRow {
            label: qsTr("Name new chats")
            desc: qsTr("Asks the model for a short title after the first reply.")
            words: qsTr("title auto rename")

            Toggle {
                checkable: false
                checked: pg.s.auto_title === true
                onClicked: pg.set("auto_title", !checked)
            }
        }
    }

    SettingSection {
        title: qsTr("Your data")
        caption: qsTr("everything stays on this computer")

        SettingRow {
            label: qsTr("Data folder")
            desc: qsTr("Chats, settings, the memory note, the engine and the model.")
            words: qsTr("files folder local-llm")

            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: Backend.dataFolder()
                color: Theme.textDim
                font.family: Theme.monoFamily
                font.pixelSize: Theme.monoSizeSmall
                font.wordSpacing: Theme.monoWordSpacing
            }

            PushButton {
                iconName: "folder-open"
                text: qsTr("Open folder")
                onClicked: Backend.openFolder("data", "")
            }
        }

        SettingRow {
            label: qsTr("Chats")
            desc: {
                const folders = (pg.s.folders || []).length;
                const n = pg.chats.count === 1 ? qsTr("1 chat") : qsTr("%1 chats").arg(pg.chats.count.toLocaleString(Qt.locale("en_GB"), "f", 0));
                const where = folders === 0 ? "" : folders === 1 ? qsTr(" in 1 folder") : qsTr(" in %1 folders").arg(folders);
                return qsTr("%1%2, %3. Each chat is one JSON file.").arg(n).arg(where).arg(pg.size(pg.chats.bytes));
            }

            PushButton {
                iconName: "folder-open"
                text: qsTr("Show chats")
                onClicked: Backend.openFolder("chats", "")
            }
        }
    }
}
