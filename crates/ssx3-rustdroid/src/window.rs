//! Handing the Activity's native window to the engine thread and taking it
//! back.
//!
//! Android owns the window: after `onNativeWindowDestroyed` returns (the
//! `TerminateWindow` event), nothing may draw to it, so every
//! `wgpu::Surface` made from it must be gone by then. The session pump and the
//! engine thread meet in a [`WindowSlot`]:
//!
//! - the pump [`offer`](WindowSlot::offer)s a window on `InitWindow` and
//!   [`revoke`](WindowSlot::revoke)s it on `TerminateWindow`, which waits until
//!   the engine thread has let go of it;
//! - the engine thread [`lease`](WindowSlot::lease)s the current window to make
//!   its surface, keeps the [`Lease`] next to the surface, and drops both when
//!   it sees a newer [`generation`](WindowSlot::generation). Dropping a lease
//!   (also while unwinding from a panic) wakes the waiting pump.
//!
//! A window that is offered and revoked before the engine thread looks (while
//! it boots, say) is never leased, and revoking it does not wait.
//!
//! The slot is generic over the window type, so the protocol is tested on the
//! host with plain values.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// The window the Activity currently has, shared by the session pump and the
/// engine thread.
pub struct WindowSlot<W> {
    state: Mutex<State<W>>,
    released: Condvar,
}

struct State<W> {
    window: Option<W>,
    /// Bumped on every offer and revoke.
    generation: u64,
    /// The engine thread holds a lease (a surface may exist).
    leased: bool,
}

/// The engine thread's claim on the window it made its surface from. Drop it
/// after the surface.
pub struct Lease<W> {
    slot: Arc<WindowSlot<W>>,
    generation: u64,
}

impl<W> Lease<W> {
    /// The slot generation this lease was taken at.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Whether the window has been revoked or replaced since.
    pub fn stale(&self) -> bool {
        self.slot.generation() != self.generation
    }
}

impl<W> Drop for Lease<W> {
    fn drop(&mut self) {
        self.slot.lock().leased = false;
        self.slot.released.notify_all();
    }
}

impl<W> WindowSlot<W> {
    fn lock(&self) -> MutexGuard<'_, State<W>> {
        // A panic while holding this short lock cannot leave it inconsistent.
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The current generation (changes on every offer and revoke).
    pub fn generation(&self) -> u64 {
        self.lock().generation
    }
}

impl<W: Clone> WindowSlot<W> {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State {
                window: None,
                generation: 0,
                leased: false,
            }),
            released: Condvar::new(),
        })
    }

    /// Session pump, `InitWindow`: the Activity has a window.
    pub fn offer(&self, window: W) {
        let mut s = self.lock();
        s.window = Some(window);
        s.generation += 1;
    }

    /// Session pump, `TerminateWindow`: the window goes away. Waits (at most
    /// `timeout`) until the engine thread has dropped its lease; returns false
    /// if it did not in time.
    pub fn revoke(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut s = self.lock();
        s.window = None;
        s.generation += 1;
        while s.leased {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            s = self
                .released
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        true
    }

    /// Engine thread: lease the current window, if there is one. Only one
    /// lease exists at a time: drop the previous one first.
    pub fn lease(self: &Arc<Self>) -> Option<(W, Lease<W>)> {
        let mut s = self.lock();
        debug_assert!(!s.leased, "one lease at a time");
        let window = s.window.clone()?;
        s.leased = true;
        Some((
            window,
            Lease {
                slot: self.clone(),
                generation: s.generation,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoke_without_a_lease_does_not_wait() {
        let slot = WindowSlot::new();
        slot.offer(1u32);
        assert!(slot.revoke(Duration::ZERO));
        assert!(slot.lease().is_none());
    }

    #[test]
    fn revoke_waits_for_the_lease() {
        let slot = WindowSlot::new();
        slot.offer(7u32);
        let (w, lease) = slot.lease().unwrap();
        assert_eq!(w, 7);
        assert!(!lease.stale());
        assert!(!slot.revoke(Duration::from_millis(10)), "still leased");
        assert!(lease.stale());
        let s2 = slot.clone();
        let t = std::thread::spawn(move || s2.revoke(Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(20));
        drop(lease);
        assert!(t.join().unwrap());
    }

    #[test]
    fn a_new_window_makes_the_lease_stale() {
        let slot = WindowSlot::new();
        slot.offer(1u32);
        let (_, lease) = slot.lease().unwrap();
        slot.offer(2);
        assert!(lease.stale());
        drop(lease);
        assert_eq!(slot.lease().unwrap().0, 2);
    }
}
