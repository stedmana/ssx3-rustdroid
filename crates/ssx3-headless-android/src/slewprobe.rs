//! `RUSTDROID_SLEWPROBE=1`: the riders' per-tick quantities, sampled every
//! frame from guest RAM (read only), for comparing game rates
//! (`docs/m8-120fps.md`).
//!
//! - The 19 slewed parameters (`Rider +0x1f0`, `{value, rate, target}`):
//!   `Rider_UpdateSlewedParams` moves each value towards its target by at
//!   most its rate once per update, so the rate is a per-tick amount. At
//!   120 Hz a rate that should keep its speed per second is half its 60 Hz
//!   value; one that is not is a state setting a 60 Hz constant. Printed at
//!   the end: per parameter, every rate seen and on how many frames.
//! - Each rider's finish timer (`+0x470`, set on crossing the line), once.

use std::collections::BTreeMap;

use ssx3_racemap::race::GAME_MODULE;
use ssx3_racemap::Ram;

const SLEWED_FIRST: u32 = 0x1f0;
const SLEWED_STRIDE: u32 = 0xc;
const SLEWED_COUNT: u32 = 19;

pub struct Probe {
    /// (human, param, rate bits) -> frames.
    rates: BTreeMap<(bool, u32, u32), u64>,
    finished: BTreeMap<u32, f32>,
}

impl Probe {
    pub fn from_env() -> Option<Self> {
        let on = std::env::var("RUSTDROID_SLEWPROBE").ok()?;
        (on == "1").then(|| Self {
            rates: BTreeMap::new(),
            finished: BTreeMap::new(),
        })
    }

    pub fn frame(&mut self, f: u64, ram: &[u8]) {
        let ram = Ram::new(ram);
        let Some(game) = ram.ptr(GAME_MODULE) else {
            return;
        };
        let Some(ai) = ram.ptr(game + 0x0c) else {
            return;
        };
        let count = ram.i32(ai + 0x78).unwrap_or(0);
        if !(0..=8).contains(&count) {
            return;
        }
        for i in 0..count as u32 {
            let Some(r) = ram.ptr(ai + 0x28 + 4 * i) else {
                continue;
            };
            if ram.i32(r + 0x880) != Some(7) {
                continue;
            }
            let human = ram.i32(r + 0x874).unwrap_or(0) != 0;
            for p in 0..SLEWED_COUNT {
                if let Some(bits) = ram.u32(r + SLEWED_FIRST + p * SLEWED_STRIDE + 4) {
                    *self.rates.entry((human, p, bits)).or_default() += 1;
                }
            }
            let t = ram.f32(r + 0x470).unwrap_or(-1.0);
            if t >= 0.0 && !self.finished.contains_key(&r) {
                self.finished.insert(r, t);
                eprintln!(
                    "[slewprobe] f{f} rider {i} ({}) finish timer {t:.3}",
                    if human { "player" } else { "ai" }
                );
            }
        }
    }

    pub fn report(&self) {
        for (&(human, p, bits), &n) in &self.rates {
            eprintln!(
                "[slewprobe] {} param {p:2} rate {:12.6} ({bits:#010x}) on {n} frames",
                if human { "player" } else { "ai    " },
                f32::from_bits(bits)
            );
        }
    }
}
