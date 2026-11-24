//! On-screen controls: layouts, hit-testing, and the pad they make.
//!
//! A [`TouchPad`] is one touch surface's virtual pad: a [`Layout`] of
//! [`Control`]s in surface pixels and the pointers currently on it. Feed it
//! every touch event's *set of pointers down* ([`TouchPad::update`]); it
//! answers with a [`PadState`] ([`TouchPad::pad`]) that is merged with the
//! physical pad by [`super::merge`], and with what to draw
//! ([`TouchPad::is_pressed`], [`TouchPad::knob`]).
//!
//! Two layouts ([`Screen`]):
//! - [`Screen::Overlay`]: over the game on the main screen (landscape),
//!   controls hugging the edges: shoulders top left and right, the left stick
//!   (or the d-pad, a toggle switches) bottom left, ✕○□△ bottom right,
//!   Select/Start bottom centre, pause top centre.
//! - [`Screen::Companion`]: a screen of its own (the AYN Thor's bottom
//!   screen, about 1080×1240): the same controls, larger, the stick *and* the
//!   d-pad, plus L3/R3.
//!
//! How pointers work:
//! - A pointer belongs to what it first touched ([`Grab`]) until it lifts:
//!   the stick keeps following a thumb that leaves its circle, the d-pad
//!   reads the thumb's direction from its centre.
//! - A pointer that went down on a button slides: it presses whichever button
//!   it is over now (rolling a thumb from ✕ to ○ works, as on a real pad).
//! - Pause and the stick/d-pad toggle act once, when touched.
//! - Several pointers at once (multi-touch) each do their own thing; buttons
//!   are ORed.
//!
//! Everything here is plain arithmetic on surface pixels, so it is tested on
//! the host.

use super::mapping::stick_byte;
use super::{pad, PadState};

/// A pointer that is down, in surface pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Touch {
    /// The pointer id (stable while it is down).
    pub id: i32,
    pub x: f32,
    pub y: f32,
}

/// Which kind of surface a layout is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Over the game image (the main screen).
    Overlay,
    /// A whole screen for the pad (a secondary display).
    Companion,
}

/// What the left thumb gets on the overlay (the companion has both).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LeftMode {
    #[default]
    Stick,
    DPad,
}

/// A control's outline, centred on its position.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    Circle {
        r: f32,
    },
    /// A rounded rectangle: half width and half height.
    Rect {
        hw: f32,
        hh: f32,
    },
}

/// What a control does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Presses these pad bits.
    Button(u16),
    /// The left analog stick.
    Stick,
    /// An 8-way d-pad.
    DPad,
    /// Switches the overlay's left control between the stick and the d-pad.
    Toggle,
    /// The front end's pause (menu) button.
    Menu,
    /// The companion screen: show the race map instead of the pad.
    Map,
}

/// What is drawn on a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Label {
    Cross,
    Circle,
    Square,
    Triangle,
    /// Two bars.
    Pause,
    Text(&'static str),
    None,
}

/// One on-screen control.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Control {
    pub role: Role,
    pub x: f32,
    pub y: f32,
    pub shape: Shape,
    pub label: Label,
}

impl Control {
    /// How far `(x, y)` is from the centre in units of the control's size:
    /// 1.0 on the outline, less inside.
    pub fn reach(&self, x: f32, y: f32) -> f32 {
        let (dx, dy) = (x - self.x, y - self.y);
        match self.shape {
            Shape::Circle { r } => (dx * dx + dy * dy).sqrt() / r.max(1e-3),
            Shape::Rect { hw, hh } => (dx.abs() / hw.max(1e-3)).max(dy.abs() / hh.max(1e-3)),
        }
    }

    /// The radius of a round control (half the smaller side of a rectangle).
    pub fn radius(&self) -> f32 {
        match self.shape {
            Shape::Circle { r } => r,
            Shape::Rect { hw, hh } => hw.min(hh),
        }
    }
}

/// How far outside its outline a control still takes a touch (in its own
/// size): thumbs are imprecise and nobody aims at the edge.
pub const SLOP: f32 = 1.2;
/// The stick and the d-pad take touches from further out.
pub const THUMB_SLOP: f32 = 1.5;
/// The stick reaches full deflection this far out (in its radius).
pub const STICK_TRAVEL: f32 = 0.75;
/// The d-pad's dead centre (in its radius).
pub const DPAD_DEAD: f32 = 0.25;

/// A surface's controls.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub screen: Screen,
    /// Surface size in pixels.
    pub size: (f32, f32),
    /// Pixels per design unit (the design is 1080 units tall, scaled).
    pub unit: f32,
    pub controls: Vec<Control>,
}

impl Layout {
    /// The layout for a `w`×`h` surface. `scale` sizes the controls (1.0 the
    /// default; the companion never grows past its screen).
    pub fn new(screen: Screen, w: u32, h: u32, scale: f32, left: LeftMode) -> Self {
        let (w, h) = (w.max(1) as f32, h.max(1) as f32);
        let scale = if scale.is_finite() {
            scale.clamp(0.5, 2.0)
        } else {
            1.0
        };
        match screen {
            Screen::Overlay => Self::overlay(w, h, scale, left),
            Screen::Companion => Self::companion(w, h, scale.min(1.0)),
        }
    }

    /// Over the game: anchored to the corners and edges of a landscape
    /// screen, sized from its short side (1080 units).
    fn overlay(w: f32, h: f32, scale: f32, left: LeftMode) -> Self {
        let u = w.min(h) / 1080.0 * scale;
        let mut c = Vec::new();
        let (lx, ly) = (260.0 * u, h - 280.0 * u);
        match left {
            LeftMode::Stick => c.push(Control {
                role: Role::Stick,
                x: lx,
                y: ly,
                shape: Shape::Circle { r: 150.0 * u },
                label: Label::None,
            }),
            LeftMode::DPad => c.push(Control {
                role: Role::DPad,
                x: lx,
                y: ly,
                shape: Shape::Circle { r: 150.0 * u },
                label: Label::None,
            }),
        }
        c.push(Control {
            role: Role::Toggle,
            x: lx - 145.0 * u,
            y: ly - 205.0 * u,
            shape: Shape::Rect {
                hw: 70.0 * u,
                hh: 30.0 * u,
            },
            label: Label::Text(match left {
                LeftMode::Stick => "DPAD",
                LeftMode::DPad => "STICK",
            }),
        });
        face(&mut c, w - 260.0 * u, h - 280.0 * u, 66.0 * u, 125.0 * u);
        let shoulder = |role, x, y, text| Control {
            role: Role::Button(role),
            x,
            y,
            shape: Shape::Rect {
                hw: 125.0 * u,
                hh: 48.0 * u,
            },
            label: Label::Text(text),
        };
        c.push(shoulder(pad::L2, 175.0 * u, 80.0 * u, "L2"));
        c.push(shoulder(pad::L1, 175.0 * u, 195.0 * u, "L1"));
        c.push(shoulder(pad::R2, w - 175.0 * u, 80.0 * u, "R2"));
        c.push(shoulder(pad::R1, w - 175.0 * u, 195.0 * u, "R1"));
        let small = |role, x, text| Control {
            role: Role::Button(role),
            x,
            y: h - 58.0 * u,
            shape: Shape::Rect {
                hw: 85.0 * u,
                hh: 32.0 * u,
            },
            label: Label::Text(text),
        };
        c.push(small(pad::SELECT, w / 2.0 - 120.0 * u, "SELECT"));
        c.push(small(pad::START, w / 2.0 + 120.0 * u, "START"));
        c.push(Control {
            role: Role::Menu,
            x: w / 2.0,
            y: 58.0 * u,
            shape: Shape::Circle { r: 40.0 * u },
            label: Label::Pause,
        });
        Self {
            screen: Screen::Overlay,
            size: (w, h),
            unit: u,
            controls: c,
        }
    }

    /// A screen of its own, centred and scaled to fit: a 1080×1240-unit
    /// design for a tall screen (the Thor's bottom screen in its natural
    /// orientation), a 1240×1080 one for a wide screen.
    fn companion(w: f32, h: f32, scale: f32) -> Self {
        let design = if w > h {
            &COMPANION_WIDE
        } else {
            &COMPANION_TALL
        };
        let (dw, dh) = design.size;
        let u = (w / dw).min(h / dh) * scale;
        let at = |(x, y): (f32, f32)| (w / 2.0 + (x - dw / 2.0) * u, h / 2.0 + (y - dh / 2.0) * u);
        let mut c = Vec::new();
        let rect = |role, p: (f32, f32), (hw, hh): (f32, f32), text| {
            let (x, y) = at(p);
            Control {
                role,
                x,
                y,
                shape: Shape::Rect {
                    hw: hw * u,
                    hh: hh * u,
                },
                label: Label::Text(text),
            }
        };
        let circle = |role, p: (f32, f32), r: f32, label| {
            let (x, y) = at(p);
            Control {
                role,
                x,
                y,
                shape: Shape::Circle { r: r * u },
                label,
            }
        };
        let d = design;
        c.push(rect(Role::Button(pad::L2), d.l2, d.shoulder, "L2"));
        c.push(rect(Role::Button(pad::L1), d.l1, d.shoulder, "L1"));
        c.push(rect(Role::Button(pad::R2), d.r2, d.shoulder, "R2"));
        c.push(rect(Role::Button(pad::R1), d.r1, d.shoulder, "R1"));
        c.push(circle(Role::Menu, d.menu.0, d.menu.1, Label::Pause));
        c.push(rect(Role::Map, d.map, d.map_half, "MAP"));
        c.push(circle(Role::Stick, d.stick.0, d.stick.1, Label::None));
        c.push(circle(Role::DPad, d.dpad.0, d.dpad.1, Label::None));
        let (fx, fy) = at(d.face.0);
        face(&mut c, fx, fy, d.face.1 * u, d.face.2 * u);
        c.push(rect(Role::Button(pad::SELECT), d.select, d.small, "SELECT"));
        c.push(rect(Role::Button(pad::START), d.start, d.small, "START"));
        c.push(rect(Role::Button(pad::L3), d.l3, d.small, "L3"));
        c.push(rect(Role::Button(pad::R3), d.r3, d.small, "R3"));
        Self {
            screen: Screen::Companion,
            size: (w, h),
            unit: u,
            controls: c,
        }
    }

    /// The control a touch at `(x, y)` lands on among those `wanted`: the one
    /// it is deepest inside (within each control's slop).
    pub fn hit(&self, x: f32, y: f32, wanted: impl Fn(&Role) -> bool) -> Option<usize> {
        self.controls
            .iter()
            .enumerate()
            .filter(|(_, c)| wanted(&c.role))
            .map(|(i, c)| (i, c.reach(x, y)))
            .filter(|&(i, reach)| {
                let slop = match self.controls[i].role {
                    Role::Stick | Role::DPad => THUMB_SLOP,
                    _ => SLOP,
                };
                reach <= slop
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    /// The first control with this role.
    pub fn find(&self, role: Role) -> Option<usize> {
        self.controls.iter().position(|c| c.role == role)
    }
}

/// Where the companion screen's controls go, in design units.
struct CompanionDesign {
    size: (f32, f32),
    /// Shoulder buttons' half size, and their centres.
    shoulder: (f32, f32),
    l2: (f32, f32),
    l1: (f32, f32),
    r2: (f32, f32),
    r1: (f32, f32),
    /// Centre and radius.
    menu: ((f32, f32), f32),
    /// The race map chip: centre and half size.
    map: (f32, f32),
    map_half: (f32, f32),
    stick: ((f32, f32), f32),
    dpad: ((f32, f32), f32),
    /// ✕○□△: the diamond's centre, a button's radius, its distance from
    /// the centre.
    face: ((f32, f32), f32, f32),
    /// Select, Start, L3, R3: half size and centres.
    small: (f32, f32),
    select: (f32, f32),
    start: (f32, f32),
    l3: (f32, f32),
    r3: (f32, f32),
}

/// A tall screen: shoulders on top, the stick and ✕○□△ side by side, the
/// d-pad below the stick, the small buttons below ✕○□△.
const COMPANION_TALL: CompanionDesign = CompanionDesign {
    size: (1080.0, 1240.0),
    shoulder: (160.0, 58.0),
    l2: (190.0, 85.0),
    l1: (190.0, 220.0),
    r2: (890.0, 85.0),
    r1: (890.0, 220.0),
    menu: ((540.0, 150.0), 66.0),
    map: (540.0, 290.0),
    map_half: (78.0, 40.0),
    stick: ((270.0, 560.0), 195.0),
    dpad: ((270.0, 960.0), 165.0),
    face: ((810.0, 560.0), 88.0, 165.0),
    small: (100.0, 46.0),
    select: (700.0, 900.0),
    start: (920.0, 900.0),
    l3: (700.0, 1030.0),
    r3: (920.0, 1030.0),
};

/// A wide screen, laid out like a DualShock: the d-pad top left, the stick
/// below and inwards, ✕○□△ top right, Select/Start between them.
const COMPANION_WIDE: CompanionDesign = CompanionDesign {
    size: (1240.0, 1080.0),
    shoulder: (140.0, 55.0),
    l2: (170.0, 80.0),
    l1: (170.0, 205.0),
    r2: (1070.0, 80.0),
    r1: (1070.0, 205.0),
    menu: ((620.0, 110.0), 62.0),
    map: (620.0, 240.0),
    map_half: (78.0, 40.0),
    stick: ((470.0, 830.0), 170.0),
    dpad: ((220.0, 500.0), 150.0),
    face: ((1000.0, 500.0), 78.0, 145.0),
    small: (90.0, 42.0),
    select: (480.0, 470.0),
    start: (670.0, 470.0),
    l3: (800.0, 860.0),
    r3: (1010.0, 860.0),
};

/// ✕○□△ in a diamond around `(x, y)`, by position (✕ bottom).
fn face(c: &mut Vec<Control>, x: f32, y: f32, r: f32, off: f32) {
    for (role, dx, dy, label) in [
        (pad::CROSS, 0.0, off, Label::Cross),
        (pad::CIRCLE, off, 0.0, Label::Circle),
        (pad::SQUARE, -off, 0.0, Label::Square),
        (pad::TRIANGLE, 0.0, -off, Label::Triangle),
    ] {
        c.push(Control {
            role: Role::Button(role),
            x: x + dx,
            y: y + dy,
            shape: Shape::Circle { r },
            label,
        });
    }
}

/// What a pointer holds, from when it went down until it lifts.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Grab {
    /// The stick (control index).
    Stick(usize),
    /// A d-pad (control index).
    DPad(usize),
    /// The button it is over now, if any (it slides between buttons).
    Button(Option<usize>),
    /// Went down on nothing, a one-shot control, or while ignored.
    Nothing,
}

/// Something a touch did besides pressing the pad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The pause (menu) button was touched.
    Menu,
    /// The map chip was touched (companion screen).
    Map,
}

/// One surface's virtual pad.
#[derive(Debug, Clone)]
pub struct TouchPad {
    layout: Layout,
    scale: f32,
    left: LeftMode,
    /// Pointers down and what they hold.
    grabs: Vec<(i32, Grab)>,
    /// Where the pointers down are.
    positions: Vec<(i32, f32, f32)>,
}

impl TouchPad {
    /// A pad for a `w`×`h` surface of kind `screen`.
    pub fn new(screen: Screen, w: u32, h: u32, scale: f32) -> Self {
        Self {
            layout: Layout::new(screen, w, h, scale, LeftMode::default()),
            scale,
            left: LeftMode::default(),
            grabs: Vec::new(),
            positions: Vec::new(),
        }
    }

    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// The surface changed size: lay out again (pointers down are dropped).
    pub fn resize(&mut self, w: u32, h: u32) {
        if self.layout.size != (w.max(1) as f32, h.max(1) as f32) {
            self.layout = Layout::new(self.layout.screen, w, h, self.scale, self.left);
            self.ignore_current();
        }
    }

    /// The pointers down now (all of them, after every touch event). Returns
    /// what happened besides the pad (the pause button).
    pub fn update(&mut self, touches: &[Touch]) -> Vec<Event> {
        let mut events = Vec::new();
        // Lifted pointers let go.
        self.grabs
            .retain(|(id, _)| touches.iter().any(|t| t.id == *id));
        for t in touches {
            match self.grabs.iter().position(|(id, _)| *id == t.id) {
                Some(i) => {
                    // A sliding thumb presses the button it is over now.
                    if let Grab::Button(_) = self.grabs[i].1 {
                        self.grabs[i].1 = Grab::Button(self.layout.hit(t.x, t.y, is_button));
                    }
                }
                None => {
                    let grab = match self.layout.hit(t.x, t.y, |_| true) {
                        Some(i) => match self.layout.controls[i].role {
                            Role::Stick => Grab::Stick(i),
                            Role::DPad => Grab::DPad(i),
                            Role::Button(_) => Grab::Button(Some(i)),
                            Role::Menu => {
                                events.push(Event::Menu);
                                Grab::Nothing
                            }
                            Role::Toggle => {
                                self.toggle_left();
                                Grab::Nothing
                            }
                            Role::Map => {
                                events.push(Event::Map);
                                Grab::Nothing
                            }
                        },
                        None => Grab::Nothing,
                    };
                    self.grabs.push((t.id, grab));
                }
            }
        }
        self.positions = touches.iter().map(|t| (t.id, t.x, t.y)).collect();
        events
    }

    /// Let go of everything; the pointers that are down stay ignored until
    /// they lift (the pad was hidden, or a touch only revealed it).
    pub fn ignore_current(&mut self) {
        for (_, g) in &mut self.grabs {
            *g = Grab::Nothing;
        }
    }

    /// Take these pointers without touching anything: each is ignored until
    /// it lifts (a touch that only reveals the pad).
    pub fn ignore(&mut self, touches: &[Touch]) {
        self.ignore_current();
        for t in touches {
            if !self.grabs.iter().any(|(id, _)| *id == t.id) {
                self.grabs.push((t.id, Grab::Nothing));
            }
        }
        self.positions = touches.iter().map(|t| (t.id, t.x, t.y)).collect();
    }

    /// Whether any pointer is down.
    pub fn touched(&self) -> bool {
        !self.grabs.is_empty()
    }

    /// The overlay's left control: stick ⇄ d-pad.
    pub fn toggle_left(&mut self) {
        self.left = match self.left {
            LeftMode::Stick => LeftMode::DPad,
            LeftMode::DPad => LeftMode::Stick,
        };
        let (w, h) = self.layout.size;
        self.layout = Layout::new(
            self.layout.screen,
            w as u32,
            h as u32,
            self.scale,
            self.left,
        );
        // The thumb on the old control lets go; other pointers keep theirs
        // (indices of the other controls do not move: the left control is
        // first in the overlay layout).
        for (_, g) in &mut self.grabs {
            if matches!(g, Grab::Stick(_) | Grab::DPad(_)) {
                *g = Grab::Nothing;
            }
        }
    }

    pub fn left_mode(&self) -> LeftMode {
        self.left
    }

    /// The pad these touches make.
    pub fn pad(&self) -> PadState {
        let mut p = PadState::default();
        let (kx, ky) = self.knob();
        if (kx, ky) != (0.0, 0.0) {
            p.sticks[2] = stick_byte(kx);
            p.sticks[3] = stick_byte(ky);
        }
        for (id, g) in &self.grabs {
            match *g {
                Grab::Button(Some(i)) => {
                    if let Role::Button(bits) = self.layout.controls[i].role {
                        p.buttons |= bits;
                    }
                }
                Grab::DPad(i) => {
                    if let Some((x, y)) = self.position(*id) {
                        p.buttons |= dpad_bits(&self.layout.controls[i], x, y);
                    }
                }
                _ => {}
            }
        }
        p
    }

    /// The stick's deflection (-1..1 each way, within the unit circle).
    pub fn knob(&self) -> (f32, f32) {
        for (id, g) in &self.grabs {
            if let Grab::Stick(i) = *g {
                if let Some((x, y)) = self.position(*id) {
                    return deflection(&self.layout.controls[i], x, y);
                }
            }
        }
        (0.0, 0.0)
    }

    /// Whether control `i` is held (for drawing it pressed).
    pub fn is_pressed(&self, i: usize) -> bool {
        self.grabs.iter().any(|(_, g)| match *g {
            Grab::Button(Some(j)) | Grab::Stick(j) | Grab::DPad(j) => j == i,
            _ => false,
        })
    }

    /// The d-pad directions held on control `i` (for drawing).
    pub fn dpad_held(&self, i: usize) -> u16 {
        let mut b = 0;
        for (id, g) in &self.grabs {
            if *g == Grab::DPad(i) {
                if let Some((x, y)) = self.position(*id) {
                    b |= dpad_bits(&self.layout.controls[i], x, y);
                }
            }
        }
        b
    }

    fn position(&self, id: i32) -> Option<(f32, f32)> {
        self.positions
            .iter()
            .find(|(i, _, _)| *i == id)
            .map(|&(_, x, y)| (x, y))
    }
}

fn is_button(r: &Role) -> bool {
    matches!(r, Role::Button(_))
}

/// The stick's deflection for a thumb at `(x, y)`.
fn deflection(c: &Control, x: f32, y: f32) -> (f32, f32) {
    let travel = c.radius() * STICK_TRAVEL;
    let (dx, dy) = ((x - c.x) / travel, (y - c.y) / travel);
    let len = (dx * dx + dy * dy).sqrt();
    if len > 1.0 {
        (dx / len, dy / len)
    } else {
        (dx, dy)
    }
}

/// The directions a thumb at `(x, y)` presses on a d-pad: 8 sectors of 45°.
fn dpad_bits(c: &Control, x: f32, y: f32) -> u16 {
    let (dx, dy) = (x - c.x, y - c.y);
    let len = (dx * dx + dy * dy).sqrt();
    if len < c.radius() * DPAD_DEAD {
        return 0;
    }
    // sin 22.5°: the sector boundaries.
    const EDGE: f32 = 0.382_683_43;
    let (nx, ny) = (dx / len, dy / len);
    let mut b = 0;
    if nx > EDGE {
        b |= pad::RIGHT;
    }
    if nx < -EDGE {
        b |= pad::LEFT;
    }
    if ny > EDGE {
        b |= pad::DOWN;
    }
    if ny < -EDGE {
        b |= pad::UP;
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::CENTRED;

    fn centre(p: &TouchPad, role: Role) -> (f32, f32) {
        let c = &p.layout().controls[p.layout().find(role).expect("control")];
        (c.x, c.y)
    }

    fn at(id: i32, (x, y): (f32, f32)) -> Touch {
        Touch { id, x, y }
    }

    #[test]
    fn layouts_fit_their_surfaces() {
        for (screen, w, h) in [
            (Screen::Overlay, 1920, 1080),
            (Screen::Overlay, 2400, 1080),
            (Screen::Overlay, 1280, 720),
            (Screen::Companion, 1080, 1240),
            (Screen::Companion, 1240, 1080),
        ] {
            for scale in [0.7, 1.0, 1.3] {
                let l = Layout::new(screen, w, h, scale, LeftMode::Stick);
                for c in &l.controls {
                    let (hw, hh) = match c.shape {
                        Shape::Circle { r } => (r, r),
                        Shape::Rect { hw, hh } => (hw, hh),
                    };
                    assert!(
                        c.x - hw >= -0.5 && c.x + hw <= w as f32 + 0.5,
                        "{screen:?} {w}x{h} x{scale}: {c:?}"
                    );
                    assert!(
                        c.y - hh >= -0.5 && c.y + hh <= h as f32 + 0.5,
                        "{screen:?} {w}x{h} x{scale}: {c:?}"
                    );
                }
            }
        }
    }

    /// Whether two controls' outlines intersect (circles exactly, a circle
    /// against a rectangle by the nearest point).
    fn overlap(a: &Control, b: &Control) -> bool {
        match (a.shape, b.shape) {
            (Shape::Circle { r: ra }, Shape::Circle { r: rb }) => {
                (a.x - b.x).hypot(a.y - b.y) < ra + rb
            }
            (Shape::Rect { hw: aw, hh: ah }, Shape::Rect { hw: bw, hh: bh }) => {
                (a.x - b.x).abs() < aw + bw && (a.y - b.y).abs() < ah + bh
            }
            (Shape::Circle { r }, Shape::Rect { hw, hh }) => {
                let nx = a.x.clamp(b.x - hw, b.x + hw);
                let ny = a.y.clamp(b.y - hh, b.y + hh);
                (a.x - nx).hypot(a.y - ny) < r
            }
            (Shape::Rect { .. }, Shape::Circle { .. }) => overlap(b, a),
        }
    }

    #[test]
    fn controls_do_not_overlap() {
        for (screen, w, h) in [
            (Screen::Overlay, 1920, 1080),
            (Screen::Companion, 1080, 1240),
            (Screen::Companion, 1240, 1080),
        ] {
            let l = Layout::new(screen, w, h, 1.0, LeftMode::Stick);
            for (i, a) in l.controls.iter().enumerate() {
                for b in &l.controls[i + 1..] {
                    assert!(!overlap(a, b), "{screen:?} {w}x{h}: {a:?} / {b:?}");
                }
            }
        }
    }

    #[test]
    fn face_buttons_by_position() {
        let p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let (cx, cy) = centre(&p, Role::Button(pad::CROSS));
        let (ox, oy) = centre(&p, Role::Button(pad::CIRCLE));
        let (sx, sy) = centre(&p, Role::Button(pad::SQUARE));
        let (tx, ty) = centre(&p, Role::Button(pad::TRIANGLE));
        assert!(cy > oy && cy > sy && cy > ty, "cross at the bottom");
        assert!(ox > cx && ox > sx && ox > tx, "circle on the right");
        assert!(sx < cx && sx < ox && sx < tx, "square on the left");
        assert!(ty < cy && ty < oy && ty < sy, "triangle on top");
    }

    #[test]
    fn buttons_press_release_and_slide() {
        let mut p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let cross = centre(&p, Role::Button(pad::CROSS));
        let circle = centre(&p, Role::Button(pad::CIRCLE));
        p.update(&[at(0, cross)]);
        assert_eq!(p.pad().buttons, pad::CROSS);
        // Roll onto circle.
        p.update(&[at(0, circle)]);
        assert_eq!(p.pad().buttons, pad::CIRCLE);
        // Off every button: nothing.
        p.update(&[at(0, (960.0, 540.0))]);
        assert_eq!(p.pad().buttons, 0);
        p.update(&[]);
        assert_eq!(p.pad(), PadState::default());
    }

    #[test]
    fn multitouch_ors_buttons_and_keeps_the_stick() {
        let mut p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let (sx, sy) = centre(&p, Role::Stick);
        let l1 = centre(&p, Role::Button(pad::L1));
        let cross = centre(&p, Role::Button(pad::CROSS));
        p.update(&[at(3, (sx + 500.0, sy)), at(4, l1), at(5, cross)]);
        // The thumb started far outside the stick: not the stick.
        assert_eq!(p.pad().sticks, CENTRED);
        p.update(&[at(4, l1), at(5, cross)]);
        p.update(&[at(6, (sx, sy)), at(4, l1), at(5, cross)]);
        p.update(&[at(6, (sx + 1000.0, sy)), at(4, l1), at(5, cross)]);
        let pad_ = p.pad();
        assert_eq!(pad_.buttons, pad::L1 | pad::CROSS);
        // Full right, centred vertically; the right stick untouched.
        assert_eq!(pad_.sticks, [0x80, 0x80, 0xFF, 0x80]);
        assert_eq!(p.knob(), (1.0, 0.0));
    }

    #[test]
    fn stick_deflection_is_proportional_and_clamped() {
        let mut p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let (sx, sy) = centre(&p, Role::Stick);
        let travel = 150.0 * STICK_TRAVEL;
        p.update(&[at(1, (sx, sy))]);
        assert_eq!(p.pad().sticks, CENTRED);
        p.update(&[at(1, (sx, sy - travel / 2.0))]);
        let (kx, ky) = p.knob();
        assert!(kx.abs() < 1e-6 && (ky + 0.5).abs() < 1e-4, "{kx} {ky}");
        assert_eq!(p.pad().sticks[3], 0x40);
        p.update(&[at(1, (sx - 3000.0, sy + 3000.0))]);
        let (kx, ky) = p.knob();
        assert!(((kx * kx + ky * ky).sqrt() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn dpad_eight_ways() {
        let mut p = TouchPad::new(Screen::Companion, 1080, 1240, 1.0);
        let (dx, dy) = centre(&p, Role::DPad);
        let r = 100.0;
        for (ang, want) in [
            (0.0f32, pad::RIGHT),
            (45.0, pad::RIGHT | pad::DOWN),
            (90.0, pad::DOWN),
            (135.0, pad::DOWN | pad::LEFT),
            (180.0, pad::LEFT),
            (225.0, pad::LEFT | pad::UP),
            (270.0, pad::UP),
            (315.0, pad::UP | pad::RIGHT),
            (20.0, pad::RIGHT),
            (25.0, pad::RIGHT | pad::DOWN),
        ] {
            let a = ang.to_radians();
            p.update(&[at(1, (dx + r * a.cos(), dy + r * a.sin()))]);
            assert_eq!(p.pad().buttons, want, "{ang}°");
            p.update(&[]);
        }
        // The dead centre presses nothing.
        p.update(&[at(1, (dx + 5.0, dy))]);
        assert_eq!(p.pad().buttons, 0);
    }

    #[test]
    fn menu_fires_once_per_touch() {
        let mut p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let m = centre(&p, Role::Menu);
        assert_eq!(p.update(&[at(1, m)]), vec![Event::Menu]);
        assert_eq!(p.update(&[at(1, m)]), vec![]);
        assert_eq!(p.pad(), PadState::default());
        p.update(&[]);
        assert_eq!(p.update(&[at(2, m)]), vec![Event::Menu]);
    }

    #[test]
    fn toggle_switches_stick_and_dpad() {
        let mut p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let (sx, sy) = centre(&p, Role::Stick);
        let t = centre(&p, Role::Toggle);
        p.update(&[at(1, t)]);
        p.update(&[]);
        assert_eq!(p.left_mode(), LeftMode::DPad);
        assert!(p.layout().find(Role::Stick).is_none());
        p.update(&[at(2, (sx, sy - 100.0))]);
        assert_eq!(p.pad().buttons, pad::UP);
        assert_eq!(p.pad().sticks, CENTRED);
        p.update(&[]);
        p.update(&[at(3, t)]);
        assert_eq!(p.left_mode(), LeftMode::Stick);
    }

    #[test]
    fn ignored_pointers_press_nothing_until_lifted() {
        let mut p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let cross = centre(&p, Role::Button(pad::CROSS));
        p.update(&[at(1, cross)]);
        p.ignore_current();
        assert_eq!(p.pad().buttons, 0);
        p.update(&[at(1, cross)]);
        assert_eq!(p.pad().buttons, 0, "still the same, ignored, pointer");
        p.update(&[]);
        p.update(&[at(2, cross)]);
        assert_eq!(p.pad().buttons, pad::CROSS);
    }

    #[test]
    fn slop_takes_near_misses_but_not_far_ones() {
        let p = TouchPad::new(Screen::Overlay, 1920, 1080, 1.0);
        let l = p.layout();
        let i = l.find(Role::Button(pad::TRIANGLE)).unwrap();
        let c = l.controls[i];
        let r = c.radius();
        assert_eq!(l.hit(c.x, c.y - r * 1.1, |_| true), Some(i));
        assert_eq!(l.hit(c.x, c.y - r * 1.6, |_| true), None);
    }
}
