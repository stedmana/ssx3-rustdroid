//! `RUSTDROID_RACEMAP=N`: print the race map's data (riders, course,
//! paths) every N frames, read from guest RAM only (the run's RAM is the
//! same with it on). `RUSTDROID_RACEMAP_DUMP=path`: also write the paths
//! and every printed snapshot in the `ssx3_racemap::dump` text form, for the
//! map preview (`cargo run -p ssx3-rustdroid --example map_preview`).

use std::io::Write;

use ssx3_racemap::{dump, paths, race, Ram};

pub struct Probe {
    every: u64,
    out: Option<std::fs::File>,
    key: Option<u64>,
    /// The course code last written to the dump.
    course: Option<String>,
}

impl Probe {
    pub fn from_env() -> Option<Self> {
        let every = std::env::var("RUSTDROID_RACEMAP")
            .ok()?
            .parse::<u64>()
            .ok()
            .filter(|n| *n > 0)?;
        let out =
            std::env::var("RUSTDROID_RACEMAP_DUMP")
                .ok()
                .and_then(|p| match std::fs::File::create(&p) {
                    Ok(f) => Some(f),
                    Err(e) => {
                        eprintln!("[racemap] {p}: {e}");
                        None
                    }
                });
        Some(Self {
            every,
            out,
            key: None,
            course: None,
        })
    }

    pub fn frame(&mut self, f: u64, ram: &[u8]) {
        if !f.is_multiple_of(self.every) {
            return;
        }
        let ram = Ram::new(ram);
        let t = std::time::Instant::now();
        let r = race::read(ram);
        let p = paths::read(ram);
        let took = t.elapsed();
        if let Some(p) = &p {
            let key = p.key();
            if self.key != Some(key) {
                self.key = Some(key);
                let course = r.as_ref().and_then(|r| r.course.clone());
                eprintln!(
                    "[racemap] f{f} paths {key:016x} ({:?}): {} track ({} points, {:.0} m), {} ai ({} reset), {} starts, checkpoints {:?}",
                    course.as_ref().map(|c| format!("{} {}", c.code, c.name)),
                    p.track.len(),
                    p.track.iter().map(|t| t.points.len()).sum::<usize>(),
                    p.track.iter().map(|t| t.length()).sum::<f32>() / 100.0,
                    p.ai.len(),
                    p.ai.iter().filter(|a| a.reset).count(),
                    p.starts.len(),
                    p.checkpoints
                );
                for (i, t) in p.track.iter().enumerate() {
                    eprintln!(
                        "[racemap]   track {i}: {} nodes, {:.0} m, base {:.0}, finish {:?}, events {:?}, from {:?} to {:?}",
                        t.points.len(),
                        t.length() / 100.0,
                        t.base,
                        t.finish(),
                        t.events.iter().map(|e| e.0).collect::<Vec<_>>(),
                        t.points.first(),
                        t.points.last()
                    );
                }
                if let Some(out) = self.out.as_mut() {
                    let mut s = String::new();
                    dump::write_paths(&mut s, course.as_ref(), p);
                    let _ = out.write_all(s.as_bytes());
                }
            }
        }
        let Some(r) = r else {
            return;
        };
        eprintln!(
            "[racemap] f{f} {:?} ai frame {} ticks {} mode {} course {:?} ({} us)",
            r.phase,
            r.frame,
            r.race_ticks,
            r.position_mode,
            r.course.as_ref().map(|c| c.code.as_str()),
            took.as_micros()
        );
        for x in &r.riders {
            eprintln!(
                "[racemap]   #{} {:7} {} rank {} fin {} dist {:7.0} pos ({:8.0} {:8.0} {:7.0}) hdg {:6.1} speed {:5.0}",
                x.slot,
                x.name(),
                if x.human { "P" } else { " " },
                x.rank + 1,
                x.finished as u8,
                x.dist_to_finish,
                x.pos[0],
                x.pos[1],
                x.pos[2],
                x.heading().to_degrees(),
                (x.vel[0] * x.vel[0] + x.vel[1] * x.vel[1] + x.vel[2] * x.vel[2]).sqrt()
            );
        }
        if let Some(out) = self.out.as_mut() {
            let mut s = String::new();
            if let Some(c) = r
                .course
                .as_ref()
                .filter(|c| self.course.as_ref() != Some(&c.code))
            {
                self.course = Some(c.code.clone());
                s.push_str(&format!(
                    "course {} {}
",
                    c.code, c.name
                ));
            }
            dump::write_race(&mut s, &r);
            let _ = out.write_all(s.as_bytes());
        }
    }
}
