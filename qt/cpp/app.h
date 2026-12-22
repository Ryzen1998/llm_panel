#pragma once
#include <cstdint>

namespace lp {
struct AppStart;
// Starts Qt, loads LlmPanel/Main.qml and runs until the window closes; returns the exit code.
std::int32_t run();
// Starts Qt for one installed app (`--app <id>`), loads LlmPanel/AppMain.qml and runs until its
// window closes; returns the exit code.
std::int32_t run_app(const AppStart &app);
// The style, the bundled fonts and how text is drawn: what every window needs first.
void setLook();
}
