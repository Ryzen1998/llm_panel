import QtQuick
import LlmPanel

// An installed app's icon: its initials on a tile in one of six tones, picked from its name, so a
// name always gets the same icon. The dialog shows it while the name is typed, and the launchers
// get it grabbed at each of artifact_apps::ICON_SIZES, so the app menu shows what the dialog did.
// The tile has the mark's corners (5/18 of its side).
Item {
    id: a

    property string name
    property real size: Math.round(32 * Theme.zoom)
    // room left around the tile: none in the window; the launchers' icons keep 1/16 of their side,
    // as other apps' icons do
    property real margin: 0
    // the terminal palette's six hues: neutral colours, not the meaning colours
    readonly property var tones: [Theme.termBlue, Theme.termCyan, Theme.termGreen, Theme.termYellow, Theme.termRed, Theme.termMagenta]
    readonly property real side: size - 2 * margin
    readonly property string letters: initials(name, side < 24 ? 1 : 2)

    // the first letter or digit of the first `most` words ("Pomodoro Timer" → "PT"); a name with
    // none (CJK, emoji) gives its first character
    function initials(text: string, most: int): string {
        const words = text.trim().split(/\s+/);
        let out = "";
        for (const w of words) {
            for (const ch of w) {
                if (ch.toUpperCase() !== ch.toLowerCase() || (ch >= "0" && ch <= "9")) {
                    out += ch.toUpperCase();
                    break;
                }
            }
            if (out.length >= most)
                break;
        }
        if (out === "") {
            const first = text.trim();
            out = first.length > 0 ? String.fromCodePoint(first.codePointAt(0)) : "?";
        }
        return out;
    }

    // FNV-1a of the name in lower case: names spread evenly over the tones
    function tone(text: string): color {
        let h = 0x811c9dc5;
        const key = text.trim().toLowerCase();
        for (let i = 0; i < key.length; i++)
            h = Math.imul(h ^ key.charCodeAt(i), 16777619) >>> 0;
        return tones[h % tones.length];
    }

    implicitWidth: size
    implicitHeight: size

    Rectangle {
        x: a.margin
        y: a.margin
        width: a.side
        height: a.side
        radius: a.side * 5 / 18
        color: a.tone(a.name)
        antialiasing: true

        Text {
            anchors.centerIn: parent
            // optical centre: capitals sit a touch high in their line box
            anchors.verticalCenterOffset: Math.round(a.side * 0.01)
            text: a.letters
            textFormat: Text.PlainText
            color: Theme.textOnAccent
            font.family: Theme.fontFamily
            font.weight: Theme.weightStrong
            font.pixelSize: Math.max(6, Math.round(a.side * (a.letters.length > 1 ? 0.4 : 0.52)))
            font.letterSpacing: -a.side * 0.012
            renderType: a.side < 48 ? Text.NativeRendering : Text.QtRendering
        }
    }
}
