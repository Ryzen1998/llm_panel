pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// Settings › General, the theme: a row of dark ones and a row of light ones (ThemeCard). With one
// theme for always, one of the six is picked; going with the desktop, one of each row. The arrows
// move the pick while the keyboard is here, as in any group of choices, and it applies at once.
Column {
    id: pick

    // the settings' `theme`, `theme_light`, `theme_dark`
    property var settings: ({})
    readonly property bool follows: settings.theme === "system"

    signal changed(string name, string value)

    function known(key: var, other: string): string {
        return Theme.palettes[key] !== undefined ? key : other;
    }

    function choose(row: Item, index: int) {
        const t = row.themes[index];
        changed(!follows ? "theme" : row.dark ? "theme_dark" : "theme_light", t.key);
        row.forceActiveFocus(Qt.OtherFocusReason);
    }

    // `by` cards along; over the end of a row the other row goes on, unless each has its own pick
    function move(row: Item, by: int) {
        const to = Math.max(row.at, 0) + by;
        const other = row === darks ? lights : darks;
        if (to >= 0 && to < row.themes.length)
            choose(row, to);
        else if (!follows)
            choose(other, to < 0 ? other.themes.length - 1 : 0);
    }

    function cross(from: Item, to: Item) {
        if (follows)
            to.forceActiveFocus(Qt.TabFocusReason);
        else
            choose(to, Math.max(from.at, 0));
    }

    component Shelf: Item {
        id: shelf

        property bool dark: true
        property string title
        readonly property var themes: Theme.list.filter(t => t.dark === dark)
        // the one picked here, or -1
        readonly property int at: themes.findIndex(t => t.key === (!pick.follows ? pick.known(pick.settings.theme, "graphite") : dark ? pick.known(pick.settings.theme_dark, "graphite") : pick.known(pick.settings.theme_light, "chalk")))

        width: pick.width
        implicitHeight: caps.height + cards.height
        // one stop for Tab in a group: the row with the pick, or each row when each has one
        activeFocusOnTab: at >= 0
        Accessible.role: Accessible.Grouping
        Accessible.name: title
        Keys.onLeftPressed: pick.move(shelf, -1)
        Keys.onRightPressed: pick.move(shelf, 1)
        Keys.onUpPressed: event => {
            event.accepted = !dark;
            if (!dark)
                pick.cross(shelf, darks);
        }
        Keys.onDownPressed: event => {
            event.accepted = dark;
            if (dark)
                pick.cross(shelf, lights);
        }

        Text {
            id: caps

            bottomPadding: Theme.space8
            text: shelf.title
            color: Theme.textMuted
            font.family: Theme.monoFamily
            font.pixelSize: Theme.monoSizeCaps
            font.capitalization: Font.AllUppercase
            font.letterSpacing: Theme.capsTracking
            font.wordSpacing: Theme.monoWordSpacing
        }

        Row {
            id: cards

            y: caps.height
            spacing: Theme.space20

            Repeater {
                model: shelf.themes

                ThemeCard {
                    required property int index
                    required property var modelData

                    objectName: "theme-" + modelData.key
                    width: Math.floor((shelf.width - (shelf.themes.length - 1) * cards.spacing) / shelf.themes.length)
                    theme: modelData
                    picked: index === shelf.at
                    showing: pick.follows && picked && modelData.key === Theme.key
                    ring: shelf.activeFocus
                    onChosen: pick.choose(shelf, index)
                }
            }
        }
    }

    spacing: Theme.space20

    Shelf {
        id: darks

        title: pick.follows ? qsTr("While the desktop is dark") : qsTr("Dark")
    }

    Shelf {
        id: lights

        dark: false
        title: pick.follows ? qsTr("While the desktop is light") : qsTr("Light")
    }
}
