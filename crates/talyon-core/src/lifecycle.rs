//! Atomic admission gate for native lifecycle pauses. A startup token cannot
//! resume execution after a newer stop/timeout, including two consecutive pauses.
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether an engine may send to its broker right now. A host that runs
/// several engines gives each its own (see `multi_host`).
pub type Admission = std::sync::Arc<dyn Fn() -> bool + Send + Sync>;

pub struct MutationGate {
    state: AtomicU64,
}
impl MutationGate {
    pub const fn new_paused() -> Self {
        Self {
            state: AtomicU64::new(1),
        }
    }
    pub fn start_token(&self) -> u64 {
        self.state.load(Ordering::SeqCst)
    }
    pub fn resume_if_unchanged(&self, token: u64) -> bool {
        self.state
            .compare_exchange(token, token & !1, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
    pub fn pause(&self) {
        let _ = self
            .state
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |state| {
                Some(state.wrapping_add(2) | 1)
            });
    }
    pub fn allows_mutation(&self) -> bool {
        self.state.load(Ordering::SeqCst) & 1 == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn starts_paused_and_requires_a_start_token() {
        let gate = MutationGate::new_paused();
        assert!(!gate.allows_mutation());
        assert!(gate.resume_if_unchanged(gate.start_token()));
        assert!(gate.allows_mutation());
    }
    #[test]
    fn a_timeout_invalidates_an_in_progress_startup() {
        let gate = MutationGate::new_paused();
        let startup = gate.start_token();
        gate.pause();
        assert!(!gate.resume_if_unchanged(startup));
        assert!(!gate.allows_mutation());
    }
    #[test]
    fn repeated_pauses_still_invalidate_old_tokens() {
        let gate = MutationGate::new_paused();
        gate.pause();
        let startup = gate.start_token();
        gate.pause();
        assert!(!gate.resume_if_unchanged(startup));
    }
    #[test]
    fn a_new_explicit_start_can_resume_after_a_pause() {
        let gate = MutationGate::new_paused();
        assert!(gate.resume_if_unchanged(gate.start_token()));
        gate.pause();
        assert!(!gate.allows_mutation());
        assert!(gate.resume_if_unchanged(gate.start_token()));
    }
    #[test]
    fn a_pause_from_another_thread_cannot_be_undone_by_an_old_startup() {
        let gate = std::sync::Arc::new(MutationGate::new_paused());
        let startup = gate.start_token();
        let other = gate.clone();
        std::thread::spawn(move || other.pause()).join().unwrap();
        assert!(!gate.resume_if_unchanged(startup));
        assert!(!gate.allows_mutation());
    }
}
