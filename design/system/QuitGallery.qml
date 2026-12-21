pragma ComponentBehavior: Bound
import QtQuick
import LlmPanel

// The quit prompt (qt/qml/QuitPrompt.qml) in a window of its own, drawn by Qt itself:
// design/src/qt_quit.py opens it scene by scene, presses its buttons and takes its pictures. Not
// part of the app. Behind the prompt is the design's own picture of the screen it opens over
// (design/screens/*.png), so a picture shows it in its place; the prompt and its scrim are Qt's.
// The clock stands still at `t0`, as the Running list's gallery has it.
Window {
    id: win

    // 21 Dec 2026, 15:46:04, the Running list's gallery's moment
    readonly property real t0: new Date(2026, 11, 21, 15, 46, 4).getTime()
    // for qt_quit.py
    readonly property QtObject tokens: Theme
    // what the prompt answered, in order
    property var answers: []
    property string scene: ""
    property string backdrop: "code-running"

    // the processes the scenes draw from: the Running list's own rows (design/screens/code-running.png)
    readonly property var site: proc("p1", "background", "npm run dev --prefix site", "tollbooth", 724, "localhost:5173")
    readonly property var watchTests: proc("p2", "background", "cargo watch -x \"test --test bucket\"", "tollbooth", 721, "")
    readonly property var notes: proc("p3", "background", "npm run dev", "fieldnotes", 7380, "localhost:3000")
    readonly property var shell: proc("p4", "terminal", "zsh", "tollbooth", 2472, "")
    readonly property var docs: proc("p5", "process", "python3 -m http.server 8000 --bind 127.0.0.1 --directory target/doc", "tollbooth", 1600, "localhost:8000")
    readonly property var oldSite: proc("l1", "leftover", "npm run dev --prefix site", "tollbooth", 86400 + 3720, "localhost:5173")
    readonly property var oldWatch: proc("l2", "leftover", "cargo watch -x \"test --test bucket\"", "tollbooth", 86400 + 3700, "")
    readonly property var model: ({
            label: "Qwen4 35B Unbound",
            detail: "local model · localhost:8080"
        })
    readonly property var opencode: ({
            label: "OpenCode",
            detail: "tool · fieldnotes"
        })
    readonly property var tools: [model, opencode,
        {
            label: "Aider",
            detail: "tool · 2 running"
        },
        {
            label: "Hermes Agent",
            detail: "dashboard · localhost:9119"
        },
        {
            label: "DeepSeek Harness",
            detail: "tool · tollbooth"
        },
        {
            label: "OpenCode",
            detail: "tool · tollbooth"
        }
    ]

    function proc(key: string, kind: string, label: string, folder: string, ranSeconds: real, addresses: string): var {
        return {
            key: key,
            kind: kind,
            label: label,
            project: "/home/you/code/" + folder,
            status: "running",
            exitCode: -1,
            startedMs: t0 - ranSeconds * 1000,
            endedMs: 0,
            addresses: addresses
        };
    }

    // Opens the prompt as a scene has it.
    function openScene(name) {
        const task = {
            task: true,
            taskTitle: "Add try_take_n to the bucket",
            taskProject: "/home/you/code/tollbooth"
        };
        const scenes = {
            // a task, two processes and two MCP servers stop; the model and a tool can stay
            both: ["code-running", Object.assign({
                    processes: [site, watchTests],
                    servers: ["github", "fetch"],
                    keeps: [model, opencode]
                }, task)],
            // the model is on another computer: nothing can be left
            agent: ["code-running", Object.assign({
                    processes: [site, watchTests],
                    servers: ["fetch"]
                }, task)],
            // seven processes (two from last time), three servers, six programs
            many: ["code-running", Object.assign({
                    processes: [notes, shell, docs, site, watchTests, oldSite, oldWatch],
                    servers: ["github", "fetch", "filesystem"],
                    keeps: tools
                }, task)],
            // Chat: a reply on its way, and the model
            reply: ["chat-streaming",
                {
                    generating: true,
                    replyChat: "Pomodoro timer for deep work",
                    keeps: [model]
                }
            ],
            // the Code screen just opened after a crash: two rows from last time, one of today's
            lasttime: ["code-running",
                {
                    processes: [oldSite, oldWatch, site],
                    keeps: [model]
                }
            ],
            // for the sheet: each group alone, and one thing alone
            replyonly: ["chat-streaming",
                {
                    generating: true,
                    replyChat: "Pomodoro timer for deep work"
                }
            ],
            keepsonly: ["chat-streaming",
                {
                    keeps: [model, opencode]
                }
            ],
            one: ["code-running",
                {
                    processes: [site]
                }
            ],
            // the foundation's Backend.running(): names only
            plain: ["chat-streaming",
                {
                    items: ["Local model (Qwen4 35B Unbound)", "OpenCode — fieldnotes"],
                    generating: false
                }
            ],
            nothing: ["chat-streaming",
                {}
            ]
        };
        const s = scenes[name];
        scene = name;
        backdrop = s[0];
        prompt.ask(s[1]);
    }

    width: 1440
    height: 900
    visible: true
    color: Theme.bg0
    title: "LLM Panel: the quit prompt"

    Image {
        anchors.fill: parent
        source: Qt.resolvedUrl("../screens/" + win.backdrop + ".png")
        fillMode: Image.Pad
        horizontalAlignment: Image.AlignLeft
        verticalAlignment: Image.AlignTop
        smooth: false
    }

    RunningWatch {
        id: stillClock

        ticking: false
        now: win.t0
    }

    QuitPrompt {
        id: prompt

        objectName: "prompt"
        watch: stillClock
        onAnswered: choice => win.answers = win.answers.concat([choice])
    }
}
