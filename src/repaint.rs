//! How the engine tells a window that something changed (a streamed piece of a reply, the model
//! server's state, an event from the coding agent): the egui app asks for a repaint, the Qt app
//! queues a call on its UI thread, and the daemon and the tests pass one that does nothing.
use std::sync::Arc;

/// Cheap to clone and to call from any thread. `Repaint::default()` does nothing.
#[derive(Clone, Default)]
pub struct Repaint(Option<Arc<dyn Fn() + Send + Sync>>);

impl Repaint {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Self {
        Repaint(Some(Arc::new(f)))
    }

    /// Tells the window to look again.
    pub fn request_repaint(&self) {
        if let Some(f) = &self.0 {
            f();
        }
    }
}

impl std::fmt::Debug for Repaint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() { "Repaint" } else { "Repaint(none)" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_repaint_calls_its_window_and_the_default_calls_nothing() {
        let n = Arc::new(AtomicUsize::new(0));
        let r = Repaint::new({
            let n = n.clone();
            move || {
                n.fetch_add(1, Ordering::Relaxed);
            }
        });
        let r2 = r.clone();
        std::thread::spawn(move || r2.request_repaint()).join().unwrap();
        r.request_repaint();
        Repaint::default().request_repaint();
        assert_eq!(n.load(Ordering::Relaxed), 2);
    }
}
