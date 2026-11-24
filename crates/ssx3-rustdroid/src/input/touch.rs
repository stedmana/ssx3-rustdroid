//! On-screen controls (milestone M3): the boundary only, for now.
//!
//! Touch events (`SOURCE_TOUCHSCREEN` motion events) arrive at the session
//! pump next to gamepad events. M3 turns them into a [`PadState`] here (a
//! layout of buttons and a stick in surface coordinates, hidden while a
//! gamepad is in use) and the pump merges it into pad 1 with
//! [`Controls::set_touch`](super::Controls::set_touch). On the AYN Thor the
//! pad moves to the bottom screen (`docs/dual-screen.md`); the same layout
//! code then runs against that display's surface instead.
//!
//! Until then touches are not used, so Android handles them as usual.

use super::PadState;

/// A touch pointer in surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    pub id: i32,
    pub x: f32,
    pub y: f32,
}

/// The on-screen pad: which pointers press what.
#[derive(Debug, Default)]
pub struct TouchPad;

impl TouchPad {
    /// The pointers down now (`surface` = `(width, height)`); `None` while
    /// touch controls are off (no change to the pad).
    pub fn update(&mut self, _touches: &[Touch], _surface: (u32, u32)) -> Option<PadState> {
        None
    }
}
