//! The touch controls as a whole: the overlay on the main screen, the pad on
//! the companion screen, when each shows, and the front end's pause.
//!
//! [`OnScreen`] lives on the engine thread, which knows both surfaces' sizes
//! and draws both. It takes the touches of each surface (the main screen's
//! from the session pump, the companion's from Kotlin over JNI) and gives
//! the two touch pads' states to [`crate::input::merge`].
//!
//! The overlay's visibility (`TOUCH_CONTROLS=auto`, [`crate::options`]):
//! - shown at start, unless the companion screen has the pad;
//! - hidden when a gamepad or keyboard is used (what it held is let go);
//! - shown again by a touch, which only reveals it (it presses nothing until
//!   it lifts).
//!
//! The pause button (on either pad) pauses the engine: the game image stays,
//! dimmed, with "PAUSED" over it, until it is touched again.

use crate::input::touch::{Event, Screen, Touch, TouchPad};
use crate::input::PadState;
use crate::options::{Options, TouchMode};
use crate::ui::{self, Quad, Style};

#[derive(Debug)]
pub struct OnScreen {
    opts: Options,
    main: Option<TouchPad>,
    companion: Option<TouchPad>,
    /// `auto`: the overlay is not hidden by gamepad use.
    shown: bool,
    paused: bool,
    /// What the companion screen shows changed since it was last drawn.
    companion_dirty: bool,
    /// The same for the overlay (it is drawn every frame anyway; this is
    /// for while the game does not present, i.e. paused).
    main_dirty: bool,
}

impl OnScreen {
    pub fn new(opts: Options) -> Self {
        Self {
            opts,
            main: None,
            companion: None,
            shown: true,
            paused: false,
            companion_dirty: true,
            main_dirty: true,
        }
    }

    /// The main surface's size (at start and on every resize).
    pub fn main_size(&mut self, w: u32, h: u32) {
        match self.main.as_mut() {
            Some(p) => p.resize(w, h),
            None => self.main = Some(TouchPad::new(Screen::Overlay, w, h, self.opts.scale)),
        }
        self.main_dirty = true;
    }

    /// The companion surface's size, or `None` when it went.
    pub fn companion_size(&mut self, size: Option<(u32, u32)>) {
        match (size, self.companion.as_mut()) {
            (None, _) => self.companion = None,
            (Some((w, h)), Some(p)) => p.resize(w, h),
            (Some((w, h)), None) => {
                self.companion = Some(TouchPad::new(Screen::Companion, w, h, self.opts.scale))
            }
        }
        self.companion_dirty = true;
        self.main_dirty = true;
    }

    /// Whether the companion screen has the pad.
    pub fn has_companion(&self) -> bool {
        self.companion.is_some()
    }

    /// Whether the overlay is drawn and takes touches.
    pub fn overlay_visible(&self) -> bool {
        match self.opts.touch {
            TouchMode::Off => false,
            TouchMode::On => true,
            TouchMode::Auto => self.shown && self.companion.is_none(),
        }
    }

    /// The main screen's pointers down now.
    pub fn main_touches(&mut self, touches: &[Touch]) {
        if self.opts.touch == TouchMode::Off
            || (self.opts.touch == TouchMode::Auto && self.companion.is_some())
        {
            return;
        }
        let reveal = !self.overlay_visible() && !touches.is_empty();
        let Some(p) = self.main.as_mut() else { return };
        if reveal {
            // This touch only brings the overlay back.
            self.shown = true;
            p.ignore(touches);
        } else {
            let events = p.update(touches);
            self.events(&events);
        }
        self.main_dirty = true;
    }

    /// The companion screen's pointers down now.
    pub fn companion_touches(&mut self, touches: &[Touch]) {
        let Some(p) = self.companion.as_mut() else {
            return;
        };
        let events = p.update(touches);
        self.events(&events);
        self.companion_dirty = true;
    }

    fn events(&mut self, events: &[Event]) {
        for e in events {
            match e {
                Event::Menu => {
                    self.paused = !self.paused;
                    log::info!(
                        "{} (pause button)",
                        if self.paused { "paused" } else { "resumed" }
                    );
                    self.companion_dirty = true;
                    self.main_dirty = true;
                }
            }
        }
    }

    /// A gamepad or keyboard was used: hide the overlay (`auto`).
    pub fn physical_input(&mut self) {
        if self.opts.touch == TouchMode::Auto && self.shown {
            self.shown = false;
            if let Some(p) = self.main.as_mut() {
                p.ignore_current();
            }
            self.main_dirty = true;
        }
    }

    /// The touch pads' states (a hidden overlay holds nothing).
    pub fn pads(&self) -> [PadState; 2] {
        let main = match (&self.main, self.overlay_visible()) {
            (Some(p), true) => p.pad(),
            _ => PadState::default(),
        };
        let companion = self
            .companion
            .as_ref()
            .map(TouchPad::pad)
            .unwrap_or_default();
        [main, companion]
    }

    /// The front end's pause (the pause button).
    pub fn paused(&self) -> bool {
        self.paused
    }

    /// What to draw over the game.
    pub fn main_quads(&self, out: &mut Vec<Quad>) {
        let Some(p) = self.main.as_ref() else { return };
        if self.paused {
            let (w, h) = p.layout().size;
            ui::banner(out, w, h, "PAUSED", "TAP PAUSE TO RESUME");
        }
        if self.overlay_visible() {
            ui::pad(out, p, self.style(), self.paused);
        }
    }

    /// What the companion screen shows.
    pub fn companion_quads(&self, out: &mut Vec<Quad>) {
        if let Some(p) = self.companion.as_ref() {
            ui::pad(out, p, self.style(), self.paused);
        }
    }

    fn style(&self) -> Style {
        Style {
            opacity: self.opts.opacity,
        }
    }

    /// Whether the companion screen needs drawing (and mark it drawn).
    pub fn take_companion_dirty(&mut self) -> bool {
        std::mem::take(&mut self.companion_dirty)
    }

    /// The same for the overlay.
    pub fn take_main_dirty(&mut self) -> bool {
        std::mem::take(&mut self.main_dirty)
    }

    /// Redraw the companion (a new surface).
    pub fn companion_redraw(&mut self) {
        self.companion_dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::pad;
    use crate::input::touch::Role;

    fn centre_of(p: &TouchPad, role: Role) -> Touch {
        let l = p.layout();
        let c = l.controls[l.find(role).unwrap()];
        Touch {
            id: 1,
            x: c.x,
            y: c.y,
        }
    }

    #[test]
    fn auto_hides_on_gamepad_and_a_touch_reveals_without_pressing() {
        let mut o = OnScreen::new(Options::default());
        o.main_size(1920, 1080);
        assert!(o.overlay_visible());
        let cross = centre_of(o.main.as_ref().unwrap(), Role::Button(pad::CROSS));
        o.main_touches(&[cross]);
        assert_eq!(o.pads()[0].buttons, pad::CROSS);
        o.physical_input();
        assert!(!o.overlay_visible());
        assert_eq!(o.pads()[0].buttons, 0, "a hidden overlay holds nothing");
        o.main_touches(&[]);
        o.main_touches(&[cross]);
        assert!(o.overlay_visible(), "a touch shows it again");
        assert_eq!(o.pads()[0].buttons, 0, "...without pressing");
        o.main_touches(&[]);
        o.main_touches(&[cross]);
        assert_eq!(o.pads()[0].buttons, pad::CROSS);
        // A revealing touch on the stick/d-pad chip does not switch it.
        o.main_touches(&[]);
        o.physical_input();
        let chip = centre_of(o.main.as_ref().unwrap(), Role::Toggle);
        o.main_touches(&[chip]);
        o.main_touches(&[]);
        assert_eq!(
            o.main.as_ref().unwrap().left_mode(),
            crate::input::touch::LeftMode::Stick
        );
    }

    #[test]
    fn the_companion_takes_the_pad_off_the_main_screen() {
        let mut o = OnScreen::new(Options::default());
        o.main_size(1920, 1080);
        o.companion_size(Some((1080, 1240)));
        assert!(!o.overlay_visible());
        let cross = centre_of(o.main.as_ref().unwrap(), Role::Button(pad::CROSS));
        o.main_touches(&[cross]);
        assert_eq!(o.pads()[0], PadState::default());
        let c = o.companion.as_ref().unwrap();
        let l1 = centre_of(c, Role::Button(pad::L1));
        o.companion_touches(&[l1]);
        assert_eq!(o.pads()[1].buttons, pad::L1);
        // The bottom screen goes: the overlay is back.
        o.companion_size(None);
        assert!(o.overlay_visible());
        assert_eq!(o.pads()[1], PadState::default());
        // ...unless the setting says otherwise.
        let mut off = OnScreen::new(Options {
            touch: TouchMode::Off,
            ..Options::default()
        });
        off.main_size(1920, 1080);
        assert!(!off.overlay_visible());
    }

    #[test]
    fn pause_button_toggles() {
        let mut o = OnScreen::new(Options::default());
        o.companion_size(Some((1080, 1240)));
        let m = centre_of(o.companion.as_ref().unwrap(), Role::Menu);
        o.companion_touches(&[m]);
        assert!(o.paused());
        o.companion_touches(&[m]);
        assert!(o.paused(), "held: no second toggle");
        o.companion_touches(&[]);
        o.companion_touches(&[m]);
        assert!(!o.paused());
        assert!(o.take_companion_dirty());
        assert!(!o.take_companion_dirty());
    }
}
