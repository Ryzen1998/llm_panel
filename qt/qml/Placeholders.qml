pragma Singleton
import QtQuick

// What the window shows that the backend doesn't give yet. Every value here is a stand-in, and
// nothing else in qt/qml invents data: when the backend brings the real value, the name here goes.
// The rest of the design's stand-ins are wired to `Backend` now (design/system/SPEC.md, section 9).
QtObject {
    id: p

    // A control that is drawn but not wired yet says so; Main shows it as a toast.
    signal notWired(string what)

    function todo(what: string) {
        notWired(what);
    }
}
