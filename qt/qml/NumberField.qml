import QtQuick
import LlmPanel

// A number to type, in mono at the right of its field, with its unit after it ("85 %", "30 min").
// It takes the value on Enter or when it loses the focus, kept within from–to and rounded to its
// decimals; an empty field is "none" (its placeholder says what that means: "random", "unlimited")
// where `noneOk`.
Field {
    id: f

    property real value: 0
    property real from: 0
    property real to: 100
    property int decimals: 0
    property string unit: ""
    property bool noneOk: false
    property bool none: false
    property string noneWord: ""

    // a number, or null for none
    signal committed(var v)

    function shown() {
        return f.none ? "" : f.value.toFixed(f.decimals) + (f.unit !== "" ? " " + f.unit : "");
    }

    function commit() {
        const t = f.text.replace(f.unit, "").trim();
        if (t === "" && f.noneOk) {
            f.committed(null);
        } else {
            const n = parseFloat(t);
            if (!isNaN(n)) {
                const k = Math.pow(10, f.decimals);
                f.committed(Math.round(Math.min(f.to, Math.max(f.from, n)) * k) / k);
            }
        }
        f.text = Qt.binding(f.shown);
    }

    mono: true
    horizontalAlignment: TextInput.AlignRight
    implicitWidth: Math.round(72 * Theme.zoom)
    text: shown()
    placeholderText: noneWord
    onAccepted: commit()
    onActiveFocusChanged: if (!activeFocus)
        commit()
}
