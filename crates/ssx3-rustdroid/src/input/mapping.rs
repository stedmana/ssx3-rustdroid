//! Android key codes and joystick axes → libpad bits and stick bytes.
//!
//! Plain numbers (the SDK's `KeyEvent.KEYCODE_*` and `MotionEvent.AXIS_*`), so
//! this is testable on the host and independent of the glue crate.

use super::pad;

/// `android.view.KeyEvent` key codes used here.
pub mod keycode {
    pub const BACK: u32 = 4;
    pub const KEY_1: u32 = 8;
    pub const KEY_2: u32 = 9;
    pub const DPAD_UP: u32 = 19;
    pub const DPAD_DOWN: u32 = 20;
    pub const DPAD_LEFT: u32 = 21;
    pub const DPAD_RIGHT: u32 = 22;
    pub const DPAD_CENTER: u32 = 23;
    pub const KEY_A: u32 = 29;
    pub const KEY_Q: u32 = 45;
    pub const KEY_S: u32 = 47;
    pub const KEY_W: u32 = 51;
    pub const KEY_X: u32 = 52;
    pub const KEY_Z: u32 = 54;
    pub const SHIFT_RIGHT: u32 = 60;
    pub const ENTER: u32 = 66;
    pub const BUTTON_A: u32 = 96;
    pub const BUTTON_B: u32 = 97;
    pub const BUTTON_X: u32 = 99;
    pub const BUTTON_Y: u32 = 100;
    pub const BUTTON_L1: u32 = 102;
    pub const BUTTON_R1: u32 = 103;
    pub const BUTTON_L2: u32 = 104;
    pub const BUTTON_R2: u32 = 105;
    pub const BUTTON_THUMBL: u32 = 106;
    pub const BUTTON_THUMBR: u32 = 107;
    pub const BUTTON_START: u32 = 108;
    pub const BUTTON_SELECT: u32 = 109;
    pub const NUMPAD_ENTER: u32 = 160;
}

/// `android.view.MotionEvent` axes used here.
pub mod axis {
    pub const X: u32 = 0;
    pub const Y: u32 = 1;
    pub const Z: u32 = 11;
    pub const RX: u32 = 12;
    pub const RY: u32 = 13;
    pub const RZ: u32 = 14;
    pub const HAT_X: u32 = 15;
    pub const HAT_Y: u32 = 16;
    pub const LTRIGGER: u32 = 17;
    pub const RTRIGGER: u32 = 18;
    pub const GAS: u32 = 22;
    pub const BRAKE: u32 = 23;
}

/// The pad bit for a key (gamepad button or keyboard key), if it has one.
pub fn key_bit(code: u32) -> Option<u16> {
    use keycode::*;
    Some(match code {
        // Gamepad buttons, by position.
        BUTTON_A => pad::CROSS,
        BUTTON_B => pad::CIRCLE,
        BUTTON_X => pad::SQUARE,
        BUTTON_Y => pad::TRIANGLE,
        BUTTON_L1 => pad::L1,
        BUTTON_R1 => pad::R1,
        BUTTON_L2 => pad::L2,
        BUTTON_R2 => pad::R2,
        BUTTON_THUMBL => pad::L3,
        BUTTON_THUMBR => pad::R3,
        BUTTON_START => pad::START,
        BUTTON_SELECT => pad::SELECT,
        // D-pads that send keys, and the keyboard's arrows.
        DPAD_UP => pad::UP,
        DPAD_DOWN => pad::DOWN,
        DPAD_LEFT => pad::LEFT,
        DPAD_RIGHT => pad::RIGHT,
        DPAD_CENTER => pad::CROSS,
        // The keyboard: the desktop bindings.
        KEY_X => pad::CROSS,
        KEY_S => pad::CIRCLE,
        KEY_Z => pad::SQUARE,
        KEY_A => pad::TRIANGLE,
        KEY_Q => pad::L1,
        KEY_W => pad::R1,
        KEY_1 => pad::L2,
        KEY_2 => pad::R2,
        ENTER | NUMPAD_ENTER => pad::START,
        SHIFT_RIGHT => pad::SELECT,
        _ => return None,
    })
}

/// Stick values within this of centre read as centred.
pub const DEADZONE: f32 = 0.10;

/// Analog triggers press L2/R2 past this...
pub const TRIGGER_PRESS: f32 = 0.5;

/// ...and release them below this (hysteresis: a trigger resting near the
/// threshold does not chatter).
pub const TRIGGER_RELEASE: f32 = 0.35;

/// A digital trigger from an analog one, with hysteresis: `held` is its
/// previous state.
pub fn trigger(held: bool, v: f32) -> bool {
    if held {
        v > TRIGGER_RELEASE
    } else {
        v > TRIGGER_PRESS
    }
}

/// A joystick's axes, as of its latest motion event.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Axes {
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub hat_x: f32,
    pub hat_y: f32,
    pub l2: f32,
    pub r2: f32,
    /// L2/R2 as pressed (see [`trigger`]).
    pub l2_held: bool,
    pub r2_held: bool,
}

impl Axes {
    /// Read the axes of a motion event (`value(AXIS_*)`). The right stick is
    /// `AXIS_Z`/`AXIS_RZ` on standard pads; some report it as
    /// `AXIS_RX`/`AXIS_RY` instead (taken when Z/RZ rest). The triggers are
    /// `LTRIGGER`/`RTRIGGER`, or `BRAKE`/`GAS`.
    pub fn read(value: impl Fn(u32) -> f32) -> Self {
        let mut a = Self::default();
        a.update(value);
        a
    }

    /// The next motion event from the same device: as [`Axes::read`], with
    /// the triggers' hysteresis carried over.
    pub fn update(&mut self, value: impl Fn(u32) -> f32) {
        let (l2_held, r2_held) = (self.l2_held, self.r2_held);
        *self = Self::read_raw(value);
        self.l2_held = trigger(l2_held, self.l2);
        self.r2_held = trigger(r2_held, self.r2);
    }

    fn read_raw(value: impl Fn(u32) -> f32) -> Self {
        let either = |a: u32, b: u32| {
            let v = value(a);
            if v.abs() > DEADZONE {
                v
            } else {
                value(b)
            }
        };
        Self {
            lx: value(axis::X),
            ly: value(axis::Y),
            rx: either(axis::Z, axis::RX),
            ry: either(axis::RZ, axis::RY),
            hat_x: value(axis::HAT_X),
            hat_y: value(axis::HAT_Y),
            l2: value(axis::LTRIGGER).max(value(axis::BRAKE)),
            r2: value(axis::RTRIGGER).max(value(axis::GAS)),
            l2_held: false,
            r2_held: false,
        }
    }

    /// The d-pad (hat) and digital L2/R2.
    pub fn buttons(&self) -> u16 {
        let mut b = 0;
        if self.hat_x < -0.5 {
            b |= pad::LEFT;
        }
        if self.hat_x > 0.5 {
            b |= pad::RIGHT;
        }
        if self.hat_y < -0.5 {
            b |= pad::UP;
        }
        if self.hat_y > 0.5 {
            b |= pad::DOWN;
        }
        if self.l2_held {
            b |= pad::L2;
        }
        if self.r2_held {
            b |= pad::R2;
        }
        b
    }

    /// `[rx, ry, lx, ly]` stick bytes. Android's Y axes are already down-positive.
    pub fn sticks(&self) -> [u8; 4] {
        [
            stick_byte(self.rx),
            stick_byte(self.ry),
            stick_byte(self.lx),
            stick_byte(self.ly),
        ]
    }
}

/// -1..1 → 0..0xFF, centre 0x80 (within [`DEADZONE`]).
pub fn stick_byte(v: f32) -> u8 {
    if !v.is_finite() || v.abs() <= DEADZONE {
        return 0x80;
    }
    ((v.clamp(-1.0, 1.0) * 127.5) + 127.5).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_buttons_by_position() {
        assert_eq!(key_bit(keycode::BUTTON_A), Some(pad::CROSS));
        assert_eq!(key_bit(keycode::BUTTON_B), Some(pad::CIRCLE));
        assert_eq!(key_bit(keycode::BUTTON_X), Some(pad::SQUARE));
        assert_eq!(key_bit(keycode::BUTTON_Y), Some(pad::TRIANGLE));
        assert_eq!(key_bit(keycode::BACK), None);
    }

    #[test]
    fn stick_bytes() {
        assert_eq!(stick_byte(0.0), 0x80);
        assert_eq!(stick_byte(0.05), 0x80);
        assert_eq!(stick_byte(-1.0), 0x00);
        assert_eq!(stick_byte(1.0), 0xFF);
        assert_eq!(stick_byte(2.0), 0xFF);
    }

    #[test]
    fn axes_to_pad() {
        let a = Axes::read(|ax| match ax {
            axis::X => -1.0,
            axis::RY => 1.0,
            axis::HAT_Y => -1.0,
            axis::GAS => 0.9,
            _ => 0.0,
        });
        assert_eq!(a.sticks(), [0x80, 0xFF, 0x00, 0x80]);
        assert_eq!(a.buttons(), pad::UP | pad::R2);
    }

    #[test]
    fn triggers_have_hysteresis() {
        let mut a = Axes::default();
        let mut set = |l2: f32| {
            a.update(|ax| if ax == axis::LTRIGGER { l2 } else { 0.0 });
            a.buttons() & pad::L2 != 0
        };
        assert!(!set(0.45), "below the press point");
        assert!(set(0.55), "pressed");
        assert!(set(0.4), "still held above the release point");
        assert!(!set(0.3), "released");
        assert!(!set(0.45), "not pressed again until past the press point");
    }

    #[test]
    fn brake_and_gas_are_triggers_too() {
        let a = Axes::read(|ax| match ax {
            axis::BRAKE => 1.0,
            axis::GAS => 1.0,
            _ => 0.0,
        });
        assert_eq!(a.buttons(), pad::L2 | pad::R2);
    }

    #[test]
    fn right_stick_from_z_rz_or_rx_ry() {
        let zrz = Axes::read(|ax| match ax {
            axis::Z => 1.0,
            axis::RZ => -1.0,
            _ => 0.0,
        });
        assert_eq!(zrz.sticks(), [0xFF, 0x00, 0x80, 0x80]);
        let rxry = Axes::read(|ax| match ax {
            axis::RX => -1.0,
            axis::RY => 1.0,
            _ => 0.0,
        });
        assert_eq!(rxry.sticks(), [0x00, 0xFF, 0x80, 0x80]);
    }

    #[test]
    fn hat_diagonals() {
        let a = Axes::read(|ax| match ax {
            axis::HAT_X => 1.0,
            axis::HAT_Y => 1.0,
            _ => 0.0,
        });
        assert_eq!(a.buttons(), pad::RIGHT | pad::DOWN);
    }
}
