//! The C++ start (`cpp/app.cpp`): Qt, the QML engine and the event loop.

#[cxx::bridge(namespace = "lp")]
pub mod ffi {
    unsafe extern "C++" {
        include!("llm-panel-qt/cpp/app.h");
        /// Starts Qt, loads `LlmPanel/Main.qml` and runs until the window closes; the exit code.
        fn run() -> i32;
    }
}
