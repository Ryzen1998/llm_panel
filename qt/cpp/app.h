#pragma once
#include <cstdint>

namespace lp {
// Starts Qt, loads LlmPanel/Main.qml and runs until the window closes; returns the exit code.
std::int32_t run();
}
