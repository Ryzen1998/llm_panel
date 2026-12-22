pragma Singleton
import QtQuick

// A stand-in for the app's Tools singleton (qt/cpp/tools.h), for the design galleries only: words
// go into a TextEdit the plain way.
QtObject {
    readonly property bool exposed: true
    readonly property bool desktopDark: true

    function show(edit, doc, html: string) {
        edit.text = html;
    }
    function sideways(area) {
    }
    function aim(edit) {
    }
    function redraw(edit) {
    }
    function copy(text: string) {
    }
}
