pragma Singleton
import QtQuick

// What the window shows that the backend doesn't give yet. Every value here is a stand-in, and
// nothing else in qt/qml invents data: when the backend brings the real value, the name here goes.
// The rest of the design's stand-ins are wired to `Backend` now (design/system/SPEC.md, section 9).
QtObject {
    id: p

    // The engine and its version (egui: the server's /props). The backend doesn't ask the server
    // for it yet: that comes with the model's own controls.
    readonly property string engine: "Basalt 0.8.0"

    // A control that is drawn but not wired yet says so; Main shows it as a toast.
    signal notWired(string what)

    function todo(what: string) {
        notWired(what);
    }
}
