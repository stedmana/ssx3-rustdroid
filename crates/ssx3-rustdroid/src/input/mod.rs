//! Controls: Android input events → PS2 pad 1.
//!
//! The engine takes a pad as libpad button bits ([`pad`], pressed = 1) and
//! four stick bytes (`[rx, ry, lx, ly]`, 0 = left/up, 0x80 centre, 0xFF =
//! right/down). [`Controls`] keeps what each kind of source holds and merges
//! them:
//!
//! - **Keys** (gamepad buttons and keyboards alike arrive as key events):
//!   [`mapping::key_bit`]. Gamepad buttons map by *position*, as on the
//!   desktop: Android's `BUTTON_A` is the bottom face button on every
//!   standard pad, so it is ✕; `B` (right) ○, `X` (left) □, `Y` (top) △.
//!   The keyboard uses the desktop bindings: arrows, X/S/Z/A = ✕/○/□/△, Q/W =
//!   L1/R1, 1/2 = L2/R2, Enter = Start, Right Shift = Select.
//! - **Joystick motion** (sticks, the hat, analog triggers):
//!   [`mapping::Axes`], one per device. The hat is the d-pad; analog
//!   triggers press L2/R2 past half travel (with hysteresis).
//! - **Touch** ([`touch`]): the on-screen pad on the main screen and the
//!   companion pad on a second screen (AYN Thor). Those are hit-tested on the
//!   engine thread, which owns their layouts, and merged there with the
//!   physical pad ([`merge`]).
//!
//! `docs/controls.md` has the whole mapping.
//!
//! The pad is sampled by the game once per VSync, so a press that is released
//! before the next VSync (a tap, `adb shell input keyevent`) would be lost:
//! the engine thread holds every new press for a few VSyncs
//! ([`PressLatch`]).

pub mod mapping;
pub mod script;
pub mod touch;

/// libpad button bits (pressed = 1), as `Engine::set_pad` takes them.
pub mod pad {
    pub const SELECT: u16 = 1 << 0;
    pub const L3: u16 = 1 << 1;
    pub const R3: u16 = 1 << 2;
    pub const START: u16 = 1 << 3;
    pub const UP: u16 = 1 << 4;
    pub const RIGHT: u16 = 1 << 5;
    pub const DOWN: u16 = 1 << 6;
    pub const LEFT: u16 = 1 << 7;
    pub const L2: u16 = 1 << 8;
    pub const R2: u16 = 1 << 9;
    pub const L1: u16 = 1 << 10;
    pub const R1: u16 = 1 << 11;
    pub const TRIANGLE: u16 = 1 << 12;
    pub const CIRCLE: u16 = 1 << 13;
    pub const CROSS: u16 = 1 << 14;
    pub const SQUARE: u16 = 1 << 15;
}

/// The stick bytes of a centred pad.
pub const CENTRED: [u8; 4] = [0x80; 4];

/// One pad's state as the engine takes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadState {
    pub buttons: u16,
    /// `[rx, ry, lx, ly]`.
    pub sticks: [u8; 4],
}

impl Default for PadState {
    fn default() -> Self {
        Self {
            buttons: 0,
            sticks: CENTRED,
        }
    }
}

/// What the physical sources hold (keys and joysticks), merged into one
/// pad. Touch is merged on top of it by [`merge`].
#[derive(Debug, Default, Clone)]
pub struct Controls {
    /// Buttons held through key events (gamepad buttons, keyboard).
    keys: u16,
    /// Each joystick's axes (sticks, hat, triggers), by Android device id:
    /// a second controller does not overwrite the built-in one's state.
    axes: Vec<(i32, mapping::Axes)>,
}

/// Whether an event was used (Android then skips its fallback handling,
/// e.g. `BUTTON_B` → Back).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Used {
    Yes,
    No,
}

impl Controls {
    /// A key went down or up (`repeat`: an auto-repeat of a held key).
    pub fn key(&mut self, keycode: u32, down: bool) -> Used {
        match mapping::key_bit(keycode) {
            Some(bit) => {
                if down {
                    self.keys |= bit;
                } else {
                    self.keys &= !bit;
                }
                Used::Yes
            }
            None => Used::No,
        }
    }

    /// A joystick motion event's axis values from device `device`
    /// (`value(axis)` for the Android `AXIS_*` numbers).
    pub fn joystick(&mut self, device: i32, value: impl Fn(u32) -> f32) {
        match self.axes.iter_mut().find(|(d, _)| *d == device) {
            Some((_, a)) => a.update(value),
            None => self.axes.push((device, mapping::Axes::read(value))),
        }
    }

    /// Everything released (focus lost, a controller unplugged).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The physical pad: every key and joystick button ORed; each stick from
    /// the first joystick that deflects it.
    pub fn pad(&self) -> PadState {
        let mut p = PadState {
            buttons: self.keys,
            sticks: CENTRED,
        };
        for (_, a) in &self.axes {
            p.buttons |= a.buttons();
            p.sticks = merge_sticks(p.sticks, a.sticks());
        }
        p
    }
}

/// Each stick (`[rx, ry]`, `[lx, ly]`) from `first` unless it is centred
/// there, else from `second`.
pub fn merge_sticks(first: [u8; 4], second: [u8; 4]) -> [u8; 4] {
    let right = if first[..2] != CENTRED[..2] {
        &first
    } else {
        &second
    };
    let left = if first[2..] != CENTRED[2..] {
        &first
    } else {
        &second
    };
    [right[0], right[1], left[2], left[3]]
}

/// Pad 1 from the physical pad and the touch pads: buttons ORed; a deflected
/// physical stick wins over a touch stick (each stick on its own), then the
/// touch pads in order.
pub fn merge(physical: PadState, touch: &[PadState]) -> PadState {
    touch.iter().fold(physical, |p, t| PadState {
        buttons: p.buttons | t.buttons,
        sticks: merge_sticks(p.sticks, t.sticks),
    })
}

/// Holds new presses for at least [`PressLatch::HOLD`] VSyncs, so taps shorter
/// than a frame reach the game. Lives on the engine thread.
#[derive(Debug, Default, Clone)]
pub struct PressLatch {
    held: u16,
    /// Per bit: the VSync count until which a press is shown.
    until: [u64; 16],
}

impl PressLatch {
    /// VSyncs a press is shown at least (4 ≈ 67 ms).
    pub const HOLD: u64 = 4;

    /// A new state from the pump at VSync `frame`.
    pub fn update(&mut self, buttons: u16, frame: u64) {
        let new = buttons & !self.held;
        for (i, until) in self.until.iter_mut().enumerate() {
            if new & (1 << i) != 0 {
                *until = frame + Self::HOLD;
            }
        }
        self.held = buttons;
    }

    /// The buttons to show at VSync `frame`.
    pub fn buttons(&self, frame: u64) -> u16 {
        let mut b = self.held;
        for (i, until) in self.until.iter().enumerate() {
            if frame < *until {
                b |= 1 << i;
            }
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::mapping::keycode as k;
    use super::*;

    #[test]
    fn keys_merge_and_release() {
        let mut c = Controls::default();
        assert_eq!(c.key(k::BUTTON_A, true), Used::Yes);
        assert_eq!(c.key(k::KEY_Q, true), Used::Yes);
        assert_eq!(c.pad().buttons, pad::CROSS | pad::L1);
        c.key(k::BUTTON_A, false);
        assert_eq!(c.pad().buttons, pad::L1);
        assert_eq!(c.key(k::BACK, true), Used::No);
        c.clear();
        assert_eq!(c.pad(), PadState::default());
    }

    #[test]
    fn two_joysticks_do_not_overwrite_each_other() {
        use super::mapping::axis;
        let mut c = Controls::default();
        c.joystick(1, |a| if a == axis::X { -1.0 } else { 0.0 });
        c.joystick(2, |a| if a == axis::HAT_Y { 1.0 } else { 0.0 });
        let p = c.pad();
        assert_eq!(p.sticks, [0x80, 0x80, 0x00, 0x80]);
        assert_eq!(p.buttons, pad::DOWN);
        // Device 1 centres its stick: nothing deflects it any more.
        c.joystick(1, |_| 0.0);
        assert_eq!(c.pad().sticks, CENTRED);
    }

    #[test]
    fn a_deflected_physical_stick_wins_over_touch() {
        let physical = PadState {
            buttons: pad::CROSS,
            sticks: [0x80, 0x80, 0xFF, 0x80],
        };
        let touch = PadState {
            buttons: pad::L1,
            sticks: [0x10, 0x20, 0x00, 0x00],
        };
        let p = merge(physical, &[touch]);
        assert_eq!(p.buttons, pad::CROSS | pad::L1);
        // Left stick: physical (deflected); right stick: touch (physical centred).
        assert_eq!(p.sticks, [0x10, 0x20, 0xFF, 0x80]);
        // A centred physical stick lets the touch stick through.
        assert_eq!(merge(PadState::default(), &[touch]).sticks, touch.sticks);
        // Nothing from touch: the physical pad unchanged.
        assert_eq!(merge(physical, &[PadState::default()]), physical);
    }

    #[test]
    fn a_tap_shorter_than_a_frame_is_held() {
        let mut l = PressLatch::default();
        l.update(pad::CROSS, 10);
        l.update(0, 10);
        assert_eq!(l.buttons(10), pad::CROSS);
        assert_eq!(l.buttons(13), pad::CROSS);
        assert_eq!(l.buttons(14), 0);
        // A held button stays held, and pressing it again later re-latches.
        l.update(pad::START, 20);
        assert_eq!(l.buttons(100), pad::START);
        l.update(0, 100);
        assert_eq!(l.buttons(100), 0);
    }
}
