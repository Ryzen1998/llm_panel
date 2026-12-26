//! Builds the QML module `LlmPanel` (the QML files, compiled ahead of time by qmlcachegen), the
//! QObjects the Rust side gives QML (cxx-qt), and the C++ start (`cpp/`), and links Qt.
use cxx_qt_build::{CxxQtBuilder, QmlFile, QmlModule};

include!("../packaging/windows/resource.rs");

/// The libraries of `vendor/more/`, compressed, as a table for `src/assets.rs`.
fn pack_libraries() {
    use std::io::Write;
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if e.is_dir() { walk(&e, out) } else { out.push(e) }
        }
    }
    println!("cargo::rerun-if-changed=vendor/more");
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let root = std::path::Path::new("vendor/more");
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort();
    let mut table = String::from("&[\n");
    for (i, f) in files.iter().enumerate() {
        let name = f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        z.write_all(&std::fs::read(f).unwrap()).unwrap();
        let to = out.join(format!("lib-{i}.gz"));
        std::fs::write(&to, z.finish().unwrap()).unwrap();
        table.push_str(&format!("({name:?}, include_bytes!({to:?}) as &[u8]),\n"));
    }
    table.push(']');
    std::fs::write(out.join("more.rs"), table).unwrap();
}

fn main() {
    pack_libraries();
    windows_resource("LocalLM", "locallm-app.exe");
    let webengine = std::env::var_os("CARGO_FEATURE_WEBENGINE").is_some();

    // Singletons: the design's tokens and icons (both written by design/src), how the Rust side's
    // rich text gets its look, the values the backend doesn't give yet, and Settings' search.
    let mut qml: Vec<QmlFile> = ["Theme", "Icons", "Prose", "SettingsSearch"]
        .map(|f| QmlFile::from(format!("qml/{f}.qml")).singleton(true))
        .into();
    for f in [
        // the kit (design/system/SPEC.md)
        "Icon", "Spinner", "FocusRing", "Kbd", "Tag", "StatusDot", "Tip", "Floating", "PushButton", "IconButton", "Chip",
        "Field", "Toggle", "Check", "Radio", "Segmented", "Meter", "MenuRow", "MenuRule", "PopupMenu", "AskDialog",
        "ListRow", "Mark", "Scroller", "ValueSlider", "NumberField", "Dropdown", "FormDialog", "FormRow", "DialogPopup",
        // the window
        "Main", "TitleBar", "WindowButton", "ResizeEdges", "Sidebar", "SidebarTabs", "ModelCard", "StatusBar", "Toast",
        // Chat
        "Avatar", "ThoughtPill", "ThoughtText", "ProseText", "CodeBox", "MessageBody", "ChatList", "ChatHeader", "ChatView", "CompactingRow", "EmptyChat", "BlockFrame", "UserBlock", "TextBlock", "CodeBlock",
        "ArtifactCard", "Composer", "ChatMenu", "CommandPalette", "FindBar", "TestSteps", "ServerLog", "ContextMenu",
        // Settings (design/screens/settings-*.png)
        "SettingsPage", "SettingsSheet", "SettingSection", "SettingHead", "SettingRow", "SettingsGeneral", "ThemeCard", "ThemePicker", "SettingsChat",
        "SettingsModel", "SettingsMemory", "SettingsShortcuts", "SettingsAbout", "SettingsCode", "SettingsSearxng", "ProfileEditor",
        "PresetEditor",
        // Tools, and the quit prompt while something runs
        "ToolsMenu", "QuitPrompt",
        // artifacts installed as apps (CLAUDE.md, "Artifact apps"): their dialogs, Settings › Apps,
        // and the app's own window
        "AppIcon", "MenuPopup", "ArtifactBanner", "PickButton", "InstallAppDialog", "AppTitleBar", "AppFrame",
        "InstalledAppRow", "InstalledApps", "AppUpdateOffer", "AppInstallButton", "SettingsApps",
        // the MCP page and the setup wizard
        "McpPage", "McpEditor", "McpPaste", "McpInstall", "SetupPage", "SetupNeeds", "AgentInstall", "ProgressLine", "StepMark", "TabFence",
        // the Code screen (design/screens/code*.png)
        "CodeScreen", "CodeSide", "CodeRow", "WebResults", "DiffLine", "CodeDiff", "CodeCompare", "CodeCard", "CodeModelMenu", "CodeComposer", "CodePane", "CodeConsole",
    ] {
        qml.push(format!("qml/{f}.qml").into());
    }
    if webengine {
        qml.push("qml/ArtifactPane.qml".into());
        qml.push("qml/AppMain.qml".into());
        qml.push("qml/PageAsks.qml".into());
        qml.push("qml/ArtifactSaves.qml".into());
        qml.push("qml/PageZoom.qml".into());
    }
    // What the coding agent left running (design/components/running.png): the Running list, the
    // status bar's item, its popover and the quit prompt, on the engine's list (src/running.rs).
    // The design gallery's stand-in for that list is design/system/RunningStandIn.qml.
    for f in [
        "CountPill", "RunningWatch", "RunningStop", "RunningRow", "RunningList", "RunningPane", "RunningChip",
        "RunningPopover",
    ] {
        qml.push(format!("qml/{f}.qml").into());
    }
    // The coding agent's own settings (design/components/settings.png): the Limits tab of Settings ›
    // Code agent (SettingsCode), on AgentPrefs (src/agent_prefs.rs). The design gallery's stand-in
    // for the engine's settings is design/system/AgentSettingsStandIn.qml.
    for f in ["AgentSettingWords", "AgentSettingNumber", "AgentSettingChoice", "AgentSettingModels", "AgentSettingRow", "AgentSettings"] {
        qml.push(format!("qml/{f}.qml").into());
    }

    // A chat's instructions, a picture or a file large, a folder's menu.
    for f in ["InstructionsDialog", "PictureView", "TextView", "FolderMenu"] {
        qml.push(format!("qml/{f}.qml").into());
    }

    let mut files = vec!["src/start.rs", "src/app.rs", "src/chats.rs", "src/messages.rs", "src/apps.rs", "src/app_window.rs", "src/mcp_page.rs", "src/setup_page.rs", "src/code.rs", "src/running.rs", "src/agent_prefs.rs", "src/terminal.rs"];
    if webengine {
        files.push("src/artifacts.rs");
    }

    let mut builder = CxxQtBuilder::new_qml_module(QmlModule::new("LlmPanel").qml_files(qml))
        .files(files)
        .qt_module("Gui")
        // the desktop portal, asked whether the desktop is dark (Tools.desktopDark)
        .qt_module("DBus")
        .qt_module("Quick")
        .qt_module("QuickControls2")
        // the fonts (the same text on Linux and Windows) and the icon
        .qrc("resources.qrc")
        .cpp_file("cpp/tools.h")
        .cpp_file("cpp/tools.cpp")
        .cpp_file("cpp/app.cpp")
        .cpp_file("cpp/richtext.cpp")
        // which line of a text the pointer means
        .cpp_file("cpp/aim.cpp")
        .cpp_file("cpp/desktop.cpp")
        // the Code screen's terminal (TermView)
        .cpp_file("cpp/terminal.h")
        .cpp_file("cpp/terminal.cpp");
    if webengine {
        builder = builder
            .qt_module("WebEngineCore")
            .qt_module("WebEngineQuick")
            .cpp_file("cpp/artifacts.h")
            .cpp_file("cpp/artifacts.cpp");
    }
    // GCC takes the constructors cxx writes for a list of shared structs (src/terminal.rs) for reads
    // of the list they make
    // SAFETY: only turns a warning off
    builder = unsafe { builder.cc_builder(|cc| {
        cc.flag_if_supported("-Wno-maybe-uninitialized");
    }) };
    // MSVC reads sources in the computer's own code page unless told: the QML's texts, compiled ahead
    // of time, are UTF-8 ("Ready · 128K" would show as "Ready Â· 128K")
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        // SAFETY: only says how the sources are written
        builder = unsafe { builder.cc_builder(|cc| {
            cc.flag("/utf-8");
        }) };
    }
    if webengine {
        // SAFETY: only adds a preprocessor define, which cxx-qt's own setup doesn't touch
        builder = unsafe { builder.cc_builder(|cc| {
            cc.define("LP_WEBENGINE", None);
        }) };
    }
    for p in ["cpp", "qml", "resources.qrc", "src/artifact-frame.html"] {
        println!("cargo::rerun-if-changed={p}");
    }
    builder.build();
}
