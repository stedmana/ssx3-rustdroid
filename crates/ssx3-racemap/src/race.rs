//! The riders of the race being played, read from the "AI" race manager.
//!
//! Access path (`ssx3/docs/investigation/structs/world.md`, `rider.md`; the
//! C++ decompilation's `cAI` / `cRider`):
//!
//! ```text
//! *(0x4a2c68)                 GameModule* (g_GameModule; 0 outside the game module)
//!   +0x0c                     AI* (the race manager, "AI")
//!     +0x08                   frame count (the AI's clock)
//!     +0x0c                   race ticks (since the start of the race)
//!     +0x28 + 4i              Rider* of rider i (i < riderCount)
//!     +0x74                   position mode: 0 none, 1 by distance, 2 by score
//!     +0x78 / +0x7c / +0x80   rider / player / CPU count
//!     +0xa0                   char* state name ("PreRace", "Countdown", "Race", "EndRace", ...)
//! Rider (cRider, the virtual base of Player / ComputerActorRider):
//!   +0x0ec  race position (0-based; recomputed every 6th frame)
//!   +0x110  position (cm, world Z up)
//!   +0x1a0  world matrix: rows x (side), y (+0x1b0, forward), z (up), translation
//!   +0x1e0  velocity (cm/s)
//!   +0x364  one-hot character bit
//!   +0x470  finish timer (-1 while racing, >= 0 after the line)
//!   +0x480  did-not-finish / force-finished flag
//!   +0x4d0  distance to the finish along the race path (cm)
//!   +0x86c  rider slot, +0x870 view (0 = P1, -1 CPU), +0x874 human, +0x878 actor
//!   +0x880  load step (7 = loaded), +0x884 visible
//!   +0xac4  puppet (in-game cinematic / replay)
//! ```

use crate::guest::Ram;

/// `g_GameModule` (gp-0x488).
pub const GAME_MODULE: u32 = 0x004a_2c68;
/// The BE "new race" record (`cBENewRaceInterface_newRace`, 0x4c bytes):
/// the course index is at +0x40.
pub const NEW_RACE: u32 = 0x0053_5bc8;
/// The course records (17 × 100 bytes): name at +4 (48 bytes), course code
/// at +0x34 (`ARA1`, `BRA2`, ...).
pub const COURSES: u32 = 0x0043_d950;
pub const COURSE_COUNT: u32 = 17;

/// The characters by id (`BENewPlayerInt` character index).
pub const CHARACTERS: [&str; 10] = [
    "Moby", "Kaori", "Allegra", "Mac", "Zoe", "Griff", "Elise", "Nate", "Psymon", "Viggo",
];
/// `Rider+0x364` for each character id (`Rider_LoadStep`).
const CHARACTER_BITS: [u32; 10] = [1, 4, 0x20, 2, 8, 0x100, 0x200, 0x80, 0x10, 0x40];

/// Where the race manager is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    GameInit,
    Freeride,
    PreRace,
    Countdown,
    Race,
    EndRace,
    Shutdown,
    Other,
}

impl Phase {
    fn from_name(s: &str) -> Self {
        match s {
            "GameInit" => Phase::GameInit,
            "Freeride" => Phase::Freeride,
            "PreRace" => Phase::PreRace,
            "Countdown" => Phase::Countdown,
            "Race" => Phase::Race,
            "EndRace" => Phase::EndRace,
            "Shutdown" => Phase::Shutdown,
            _ => Phase::Other,
        }
    }

    /// Riders are on the course and worth showing.
    pub fn on_course(self) -> bool {
        matches!(
            self,
            Phase::Freeride | Phase::PreRace | Phase::Countdown | Phase::Race | Phase::EndRace
        )
    }
}

/// One rider.
#[derive(Debug, Clone, PartialEq)]
pub struct Rider {
    /// Rider slot (0..5).
    pub slot: u8,
    /// A human player.
    pub human: bool,
    /// Player view (0 = P1); -1 for CPU riders.
    pub view: i32,
    /// A scripted actor rider.
    pub actor: bool,
    /// World position, cm, Z up.
    pub pos: [f32; 3],
    /// The board's forward axis (unit).
    pub forward: [f32; 3],
    /// Velocity, cm/s.
    pub vel: [f32; 3],
    /// 0-based race position (valid when [`Race::ranked`]).
    pub rank: i32,
    /// Distance left to the finish along the race path, cm.
    pub dist_to_finish: f32,
    pub finished: bool,
    /// Character id (index into [`CHARACTERS`]).
    pub character: Option<u8>,
}

impl Rider {
    /// Heading on the map: the angle of the forward axis in the XY plane
    /// (radians, atan2(y, x)); the velocity's when the board is turned
    /// across the slope by a trick and the rider is moving.
    pub fn heading(&self) -> f32 {
        let [vx, vy, _] = self.vel;
        if vx * vx + vy * vy > 300.0 * 300.0 {
            return vy.atan2(vx);
        }
        self.forward[1].atan2(self.forward[0])
    }

    pub fn name(&self) -> &'static str {
        self.character
            .and_then(|c| CHARACTERS.get(c as usize).copied())
            .unwrap_or("Rider")
    }
}

/// The course being played.
#[derive(Debug, Clone, PartialEq)]
pub struct Course {
    /// Index into the course records.
    pub index: u32,
    /// `BRA2` etc.
    pub code: String,
    /// "Metro City" etc. (may be empty).
    pub name: String,
}

/// A snapshot of the race.
#[derive(Debug, Clone, PartialEq)]
pub struct Race {
    pub phase: Phase,
    /// The AI's frame count.
    pub frame: u32,
    /// Frames since the race started.
    pub race_ticks: u32,
    /// Race positions are computed (mode 1: by distance; 2: by score).
    pub position_mode: i32,
    pub riders: Vec<Rider>,
    pub course: Option<Course>,
}

impl Race {
    /// Race positions are by distance to the finish (a race, not a
    /// freestyle event).
    pub fn ranked(&self) -> bool {
        self.position_mode == 1
    }

    /// The first local human player (P1).
    pub fn player(&self) -> Option<&Rider> {
        self.riders.iter().filter(|r| r.human).min_by_key(|r| {
            if r.view < 0 {
                i32::MAX
            } else {
                r.view
            }
        })
    }
}

/// Read the race, or `None` when there is none (front end, loading, garbage).
pub fn read(ram: Ram<'_>) -> Option<Race> {
    let game = ram.ptr(GAME_MODULE)?;
    let ai = ram.ptr(game + 0x0c)?;
    let phase = ram
        .ptr(ai + 0xa0)
        .and_then(|p| ram.cstr(p, 16))
        .map(|s| Phase::from_name(&s))
        .unwrap_or(Phase::Other);
    let count = ram.i32(ai + 0x78)?;
    if !(0..=8).contains(&count) {
        return None;
    }
    let mut riders = Vec::new();
    for i in 0..count as u32 {
        let Some(r) = ram.ptr(ai + 0x28 + 4 * i) else {
            continue;
        };
        if let Some(rider) = read_rider(ram, r) {
            riders.push(rider);
        }
    }
    Some(Race {
        phase,
        frame: ram.u32(ai + 0x08)?,
        race_ticks: ram.u32(ai + 0x0c)?,
        position_mode: ram.i32(ai + 0x74)?,
        riders,
        course: course(ram),
    })
}

fn read_rider(ram: Ram<'_>, r: u32) -> Option<Rider> {
    // Loaded (7) riders only: a rider still loading has no position yet.
    if ram.i32(r + 0x880)? != 7 {
        return None;
    }
    let pos = ram.vec3(r + 0x110)?;
    // Positions beyond 10 km are garbage (courses are a few km).
    if pos.iter().any(|v| v.abs() > 1.0e6) {
        return None;
    }
    let bit = ram.u32(r + 0x364)?;
    let character = CHARACTER_BITS
        .iter()
        .position(|b| *b == bit)
        .map(|i| i as u8);
    let finish_timer = ram.f32(r + 0x470).unwrap_or(-1.0);
    Some(Rider {
        slot: ram.i32(r + 0x86c)?.clamp(0, 255) as u8,
        human: ram.i32(r + 0x874)? != 0,
        view: ram.i32(r + 0x870)?,
        actor: ram.i32(r + 0x878)? != 0,
        pos,
        forward: ram.vec3(r + 0x1b0)?,
        vel: ram.vec3(r + 0x1e0).unwrap_or([0.0; 3]),
        rank: ram.i32(r + 0xec)?,
        dist_to_finish: ram.f32(r + 0x4d0).unwrap_or(0.0),
        finished: finish_timer >= 0.0 || ram.i32(r + 0x480).unwrap_or(0) != 0,
        character,
    })
}

/// The course the race record names.
pub fn course(ram: Ram<'_>) -> Option<Course> {
    let index = ram.u32(NEW_RACE + 0x40)?;
    if index >= COURSE_COUNT {
        return None;
    }
    let rec = COURSES + index * 100;
    let code = ram.cstr(rec + 0x34, 16)?;
    if code.len() < 3 || !code.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(Course {
        index,
        code,
        name: ram.cstr(rec + 4, 48).unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::tests::Fake;

    #[test]
    fn reads_a_race() {
        let mut f = Fake::new();
        let (game, ai, r0, r1) = (0x10_0000, 0x11_0000, 0x12_0000, 0x13_0000);
        f.w32(GAME_MODULE, game);
        f.w32(game + 0x0c, ai);
        f.w32(ai + 0x08, 750);
        f.w32(ai + 0x0c, 569);
        f.w32(ai + 0x74, 1);
        f.w32(ai + 0x78, 2);
        f.w32(ai + 0xa0, 0x14_0000);
        f.wstr(0x14_0000, "Race");
        f.w32(ai + 0x28, r0);
        f.w32(ai + 0x2c, r1);
        for (i, r) in [r0, r1].into_iter().enumerate() {
            f.w32(r + 0x880, 7);
            f.wv(r + 0x110, [100.0 * i as f32, -50.0, 3.0]);
            f.wv(r + 0x1b0, [0.0, 1.0, 0.0]);
            f.w32(r + 0xec, 1 - i as u32);
            f.w32(r + 0x86c, i as u32);
            f.w32(r + 0x874, (i == 0) as u32);
            f.w32(r + 0x870, if i == 0 { 0 } else { u32::MAX });
            f.wf(r + 0x470, -1.0);
        }
        f.w32(r0 + 0x364, 1);
        f.w32(r1 + 0x364, 0x40);
        f.w32(NEW_RACE + 0x40, 1);
        f.wstr(COURSES + 100 + 0x34, "BRA2");
        f.wstr(COURSES + 100 + 4, "Metro City");
        let race = read(f.ram()).unwrap();
        assert_eq!(race.phase, Phase::Race);
        assert_eq!(race.riders.len(), 2);
        assert!(race.ranked());
        let p = race.player().unwrap();
        assert_eq!(p.slot, 0);
        assert_eq!(p.name(), "Moby");
        assert_eq!(race.riders[1].name(), "Viggo");
        assert_eq!(race.riders[1].rank, 0);
        assert!((p.heading() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(race.course.unwrap().code, "BRA2");
    }

    #[test]
    fn nothing_outside_the_game() {
        let f = Fake::new();
        assert!(read(f.ram()).is_none());
    }
}
