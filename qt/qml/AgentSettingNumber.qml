import QtQuick
import LlmPanel

// One of the coding agent's numbers, typed: a count, a time in whole seconds or a size ("10",
// "60 s", "64 KB"). A click selects all of it. Enter, or leaving the field, takes what was typed:
// `picked` when it fits and is another number than `value`; when it doesn't fit, nothing is sent,
// the field turns red and `refusal` says what fits. Esc puts back what was there.
Field {
    id: n

    // the number as the engine stores it (a count, ms or bytes), and its unit: "" | "ms" | "bytes"
    property var value
    property string unit: ""
    // the engine's limits, in what it stores; none when not set
    property var min
    property var max
    // what the field shows at rest
    readonly property string rest: words.shown(value, unit)
    // why what was typed isn't taken; "" when nothing is wrong
    property string refusal: ""
    readonly property AgentSettingWords words: AgentSettingWords {}
    readonly property color edge: !enabled ? Theme.line : refusal !== "" ? Theme.bad : activeFocus ? Theme.accent : hovered ? Theme.bg5 : Theme.lineStrong

    signal picked(stored: real)

    // puts the value back, as Esc does
    function restore() {
        n.refusal = "";
        n.text = n.rest;
    }

    // takes what is typed, as Enter does
    function take() {
        if (n.text === n.rest) {
            n.refusal = "";
            return;
        }
        const stored = n.words.read(n.text, n.unit, n.value);
        n.refusal = n.words.refusal(stored, n.unit, n.min, n.max);
        if (n.refusal !== "")
            return;
        if (n.words.has(n.value) && stored === Number(n.value)) {
            n.text = n.rest;
            return;
        }
        n.text = n.words.shown(stored, n.unit);
        n.picked(stored);
    }

    mono: true
    horizontalAlignment: TextInput.AlignRight
    // 72 px, and wider only for a value that needs it (1234.567 KB)
    implicitWidth: Math.max(Math.round(72 * Theme.zoom), Math.ceil(fits.advanceWidth) + 2 * Theme.space8 + 2)
    text: rest
    onRestChanged: restore()
    onEditingFinished: take()
    // after the press that brought the focus has placed the cursor
    onActiveFocusChanged: {
        if (activeFocus)
            Qt.callLater(n.selectAll);
    }
    Keys.onEscapePressed: event => {
        event.accepted = n.text !== n.rest || n.refusal !== "";
        if (event.accepted) {
            n.restore();
            n.selectAll();
        }
    }
    Keys.onReturnPressed: event => {
        n.take();
        if (n.refusal === "")
            n.selectAll();
    }
    Keys.onEnterPressed: event => {
        n.take();
        if (n.refusal === "")
            n.selectAll();
    }

    TextMetrics {
        id: fits

        font: n.font
        text: n.rest
    }

    background: Rectangle {
        radius: Theme.radiusSm
        color: n.enabled ? Theme.inset : Theme.bg1
        border.color: n.edge

        FocusRing {
            visible: n.activeFocus
            tone: n.refusal !== "" ? Theme.tint(Theme.bad, 0.4) : Theme.focusRing
        }
    }
}
