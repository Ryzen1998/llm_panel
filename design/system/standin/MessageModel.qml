import QtQuick

// A stand-in for the app's MessageModel (qt/src/messages.rs), for the design galleries only: what a
// Composer reads (the attachments, the held message) and the calls it makes, which do nothing here.
// design/src/qt_gallery.py adds it to the gallery's LlmPanel module; the app never sees it.
QtObject {
    // JSON: [{name, kind, size}]
    property string attachments: "[]"
    property bool attaching: false
    property string held: ""
    property bool streaming: false
    // the message being edited, or -1
    property int editing: -1

    function attach(urls: string) {
    }
    function unhold() {
        held = "";
    }
    function attachmentPreview(index: int): string {
        return "";
    }
    function removeAttachment(index: int) {
    }
    function pasteAttachments(): bool {
        return false;
    }
}
