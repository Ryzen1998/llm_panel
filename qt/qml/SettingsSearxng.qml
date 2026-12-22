import QtQuick
import QtQuick.Controls.Basic
import LlmPanel

// The user's own SearXNG server, set up or changed (Settings > Code agent > Web search): its address,
// and the user name and password if the web server in front of it asks for them. Save checks what it
// can and stays open with the reason when it can't be saved.
FormDialog {
    id: ed

    required property AgentPrefs prefs
    // {url, user, password (is one saved)}, or null for a new one
    property var server: null
    // what happens to the saved password: "keep" | "set" | "remove"
    property string answer: "keep"
    readonly property bool hasPassword: !!server && server.password && answer === "keep"
    property bool saving: false

    function edit(now: var) {
        server = now;
        answer = now && now.password ? "keep" : "set";
        error = "";
        saving = false;
        urlField.text = now ? now.url : "";
        userField.text = now ? now.user : "";
        passField.text = "";
        open();
        urlField.forceActiveFocus(Qt.TabFocusReason);
    }

    // Test only: fields filled and Save pressed
    function fill(url: string, user: string, password: string) {
        urlField.text = url;
        userField.text = user;
        if (password !== "") {
            answer = "set";
            passField.text = password;
        }
        act();
    }

    title: server ? qsTr("Your SearXNG server") : qsTr("Use your own SearXNG server")
    iconName: "globe"
    actionEnabled: urlField.text.trim() !== "" && !saving
    onAct: {
        if (!actionEnabled)
            return;
        error = "";
        saving = true;
        prefs.saveSearchServer(urlField.text, userField.text, answer, passField.text);
    }
    onClosed: passField.text = ""

    Connections {
        target: ed.prefs

        function onSearchChanged() {
            const s = JSON.parse(ed.prefs.search);
            if (!ed.saving || s.busy !== "")
                return;
            ed.saving = false;
            if (s.problem)
                ed.error = s.problem.text;
            else
                ed.close();
        }
    }

    FormRow {
        label: qsTr("Address")
        note: qsTr("Its settings.yml must list json under search › formats.")

        Field {
            id: urlField

            width: parent.width
            mono: true
            placeholderText: "https://search.example.com"
            onAccepted: ed.act()
        }
    }

    FormRow {
        label: qsTr("User name")

        Field {
            id: userField

            width: parent.width
            placeholderText: qsTr("Only if it asks for one")
            onAccepted: ed.act()
        }
    }

    FormRow {
        label: qsTr("Password")
        note: (ed.answer === "remove" ? qsTr("Removed when you save. ") : "") + qsTr("Goes only over https, or inside your own network or Tailscale. Kept in a file only you can read. ") + (visible ? Backend.keysNote() : "")

        Field {
            id: passField

            visible: !ed.hasPassword
            width: parent.width - (keep.visible ? keep.width + Theme.space8 : 0)
            mono: true
            echoMode: TextInput.Password
            placeholderText: qsTr("Only if it asks for one")
            onTextEdited: ed.answer = "set"
            onAccepted: ed.act()
        }

        PushButton {
            id: keep

            anchors.right: parent.right
            visible: !!ed.server && ed.server.password && ed.answer !== "keep"
            text: qsTr("Keep the old one")
            onClicked: {
                ed.answer = "keep";
                passField.text = "";
            }
        }

        Row {
            visible: ed.hasPassword
            height: Theme.control
            spacing: Theme.space8

            Icon {
                anchors.verticalCenter: parent.verticalCenter
                name: "circle-check"
                size: Theme.iconSm
                color: Theme.ok
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                rightPadding: Theme.space8
                text: qsTr("A password is set")
                color: Theme.text
                font.family: Theme.fontFamily
                font.pixelSize: Theme.fontSizeSmall
            }

            PushButton {
                text: qsTr("Replace")
                onClicked: {
                    ed.answer = "set";
                    passField.forceActiveFocus(Qt.TabFocusReason);
                }
            }

            PushButton {
                kind: "ghost"
                text: qsTr("Remove")
                onClicked: ed.answer = "remove"
            }
        }
    }
}
