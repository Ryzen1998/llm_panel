pragma Singleton
import QtQuick

// What the window shows that the backend doesn't give yet. Every value here is a stand-in, and
// nothing else in qt/qml invents data: when the Chat port brings the real value (each comment says
// where the egui app has it), the name here goes. The numbers are the ones in the design pictures.
QtObject {
    id: p

    // The model and its server (egui: the profile, server::Info, /props)
    readonly property string modelName: "Qwen4 35B Unbound" // the model card
    readonly property string modelShort: "Qwen4" // over a reply, and in "Message Qwen4"
    readonly property string modelId: "qwen4-unbound" // the status bar
    readonly property string serverState: "ready" // "ready" | "loading" | "stopped" | "failed"
    readonly property string serverAddress: "127.0.0.1:8080"
    readonly property string engine: "Basalt 0.8.0"
    readonly property string contextSize: "256K"
    readonly property int contextTokens: 262144

    // Memory in GB, with the totals the meters are filled against (egui: server::Info::ram, nvidia-smi)
    readonly property real ramUsed: 13.5
    readonly property real ramTotal: 31.1
    readonly property real vramUsed: 14.9
    readonly property real vramTotal: 15.9

    // The open chat's size in tokens, for the meter in its header (egui: the chat's token count)
    readonly property int chatTokens: 5700

    // The composer's chips and the status bar (egui: Settings::think_effort, Settings::memory)
    readonly property string thinkLevel: "High"
    readonly property bool memory: true
    readonly property bool artifacts: true

    // Speeds in the status bar (egui: the last reply's tokens per second; the running one's)
    readonly property string lastSpeed: "74 tok/s"
    readonly property string liveSpeed: "71 tok/s"

    // A control that is drawn but not wired yet says so; Main shows it as a toast.
    signal notWired(string what)

    function todo(what: string) {
        notWired(what);
    }
}
