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
//! - How long each rider stays in each main state (`Rider_GetMainState`:
//!   `*(*(rider + 0x77c) + 0xde0)`), in seconds of game time: per state,
//!   the number of visits and their mean, median and longest duration.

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
    /// Rider -> (main state, the frame it started).
    state: BTreeMap<u32, (u32, u64)>,
    /// Main state -> durations (frames) of the finished visits.
    visits: BTreeMap<u32, Vec<u64>>,
    hz: f64,
}

impl Probe {
    pub fn from_env() -> Option<Self> {
        let on = std::env::var("RUSTDROID_SLEWPROBE").ok()?;
        (on == "1").then(|| Self {
            rates: BTreeMap::new(),
            finished: BTreeMap::new(),
            state: BTreeMap::new(),
            visits: BTreeMap::new(),
            hz: std::env::var("SSX3_TICK_HZ")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(60.0),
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
            if let Some(st) = ram.ptr(r + 0x77c).and_then(|m| ram.u32(m + 0xde0)) {
                match self.state.get(&r) {
                    Some(&(s0, _)) if s0 == st => {}
                    prev => {
                        if let Some(&(s0, f0)) = prev {
                            self.visits.entry(s0).or_default().push(f - f0);
                        }
                        self.state.insert(r, (st, f));
                    }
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
        for (st, v) in &self.visits {
            let mut v = v.clone();
            v.sort_unstable();
            let secs = |n: u64| n as f64 / self.hz;
            eprintln!(
                "[slewprobe] main state {st}: {} visits, mean {:.2} s, median {:.2} s, max {:.2} s",
                v.len(),
                secs(v.iter().sum::<u64>()) / v.len() as f64,
                secs(v[v.len() / 2]),
                secs(*v.last().unwrap())
            );
        }
        for (&(human, p, bits), &n) in &self.rates {
            eprintln!(
                "[slewprobe] {} param {p:2} rate {:12.6} ({bits:#010x}) on {n} frames",
                if human { "player" } else { "ai    " },
                f32::from_bits(bits)
            );
        }
    }
}
