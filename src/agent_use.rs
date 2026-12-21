//! Whether the coding agent uses the local model: the Code screen says so here, and the core
//! ([`crate::core`]) never unloads the model for idleness while it does. The two run on threads of
//! their own, so "is it idle" and "unload it" happen under one lock: a task that starts at the
//! same moment either keeps the model or is told that it has just gone ([`AgentUse::begin`]).
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct AgentUse(Arc<Mutex<State>>);

struct State {
    /// A task is on its way, also while it waits for the user.
    task: bool,
    /// The model works for it, or may at any moment.
    works: bool,
    /// The last moment it worked.
    last: Instant,
    /// Unloaded for idleness, and not seen running since.
    unloaded: bool,
}

impl Default for AgentUse {
    fn default() -> Self {
        AgentUse(Arc::new(Mutex::new(State { task: false, works: false, last: Instant::now(), unloaded: false })))
    }
}

impl AgentUse {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the agent does now. `works`: a turn, a subagent or a compaction is on its way; not while
    /// it only waits for the user's answer.
    pub fn set(&self, task: bool, works: bool) {
        let mut s = self.state();
        if works || s.works {
            s.last = Instant::now();
        }
        (s.task, s.works) = (task, works);
    }

    /// A task is about to start on a model that looked ready. `false`: the model was unloaded just
    /// now, so there's nothing to start it on.
    pub fn begin(&self) -> bool {
        let mut s = self.state();
        if s.unloaded {
            return false;
        }
        (s.task, s.works, s.last) = (true, true, Instant::now());
        true
    }

    /// A task is on its way (or waits for the user).
    pub fn task(&self) -> bool {
        self.state().task
    }

    /// The model is ready (again).
    pub fn ready(&self) {
        self.state().unloaded = false;
    }

    /// The agent hasn't used the model for `limit`.
    pub fn idle_for(&self, limit: Duration) -> bool {
        let s = self.state();
        !s.works && s.last.elapsed() >= limit
    }

    /// Runs `stop` (which stops the model) unless a task began meanwhile; whether it ran.
    pub fn unload(&self, limit: Duration, stop: impl FnOnce()) -> bool {
        let mut s = self.state();
        if s.works || s.last.elapsed() < limit {
            return false;
        }
        s.unloaded = true;
        stop();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_and_the_unload_never_cross() {
        let limit = Duration::from_millis(40);
        let u = AgentUse::default();
        let gone = |u: &AgentUse| u.unload(limit, || {});
        assert!(!gone(&u), "the time counts from the start");
        // while it works, however long
        assert!(u.begin());
        std::thread::sleep(limit * 2);
        assert!(!u.idle_for(limit) && !gone(&u));
        // a card is up: the time counts from now
        u.set(true, false);
        assert!(u.task() && !u.idle_for(limit) && !gone(&u));
        std::thread::sleep(limit * 2);
        assert!(u.idle_for(limit) && gone(&u));
        // a task that comes a moment later hears of it, until the model is up again
        assert!(!u.begin());
        u.ready();
        assert!(u.begin() && !gone(&u));
    }

    #[test]
    fn at_the_same_moment_one_of_them_wins() {
        for _ in 0..200 {
            let u = AgentUse::default();
            let (a, b) = (u.clone(), u.clone());
            let t = std::thread::spawn(move || a.begin());
            let unloaded = b.unload(Duration::ZERO, || {});
            assert_ne!(t.join().unwrap(), unloaded, "the task started on a model that was going");
        }
    }
}
