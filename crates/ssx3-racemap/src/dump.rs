//! A plain-text form of [`Paths`] and [`Race`] snapshots: written by the
//! headless runner (`RUSTDROID_RACEMAP_DUMP`), read back by the map preview
//! (`ssx3-rustdroid`'s `map_preview` example) and the trajectory cache.
//!
//! ```text
//! course BRA2 Metro City
//! track <base> <reset 0|1> <events: t:a:s:e,...|-> x,y,z x,y,z ...
//! ai <base> <reset> <events> x,y,z ...
//! start x,y,z
//! checkpoint <distance>
//! race <frame> <phase> <ticks> <mode>
//! rider <slot> <human> <view> <rank> <finished> <char|-> <dist> x,y,z fx,fy,fz vx,vy,vz
//! ```

use std::fmt::Write;

use crate::paths::{Path, Paths};
use crate::race::{Course, Phase, Race, Rider};

fn v3(out: &mut String, v: [f32; 3]) {
    let _ = write!(out, "{:.1},{:.1},{:.1}", v[0], v[1], v[2]);
}

fn path(out: &mut String, kind: &str, p: &Path) {
    let _ = write!(out, "{kind} {} {} ", p.base, p.reset as u8);
    if p.events.is_empty() {
        out.push('-');
    }
    for (i, e) in p.events.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{}:{}:{}:{}", e.0, e.1, e.2, e.3);
    }
    for pt in &p.points {
        out.push(' ');
        v3(out, *pt);
    }
    out.push('\n');
}

/// The course and its paths.
pub fn write_paths(out: &mut String, course: Option<&Course>, paths: &Paths) {
    if let Some(c) = course {
        let _ = writeln!(out, "course {} {}", c.code, c.name);
    }
    for p in &paths.track {
        path(out, "track", p);
    }
    for p in &paths.ai {
        path(out, "ai", p);
    }
    for s in &paths.starts {
        out.push_str("start ");
        v3(out, *s);
        out.push('\n');
    }
    for c in &paths.checkpoints {
        let _ = writeln!(out, "checkpoint {c}");
    }
}

/// One race snapshot.
pub fn write_race(out: &mut String, r: &Race) {
    let _ = writeln!(
        out,
        "race {} {:?} {} {}",
        r.frame, r.phase, r.race_ticks, r.position_mode
    );
    for x in &r.riders {
        let _ = write!(
            out,
            "rider {} {} {} {} {} {} {:.0} ",
            x.slot,
            x.human as u8,
            x.view,
            x.rank,
            x.finished as u8,
            x.character.map(|c| c.to_string()).unwrap_or("-".into()),
            x.dist_to_finish
        );
        v3(out, x.pos);
        out.push(' ');
        let _ = write!(
            out,
            "{:.3},{:.3},{:.3} ",
            x.forward[0], x.forward[1], x.forward[2]
        );
        v3(out, x.vel);
        out.push('\n');
    }
}

fn parse_v3(s: &str) -> Option<[f32; 3]> {
    let mut it = s.split(',').map(|v| v.parse::<f32>().ok());
    Some([it.next()??, it.next()??, it.next()??])
}

fn parse_path(rest: &str) -> Option<Path> {
    let mut f = rest.split_whitespace();
    let base = f.next()?.parse().ok()?;
    let reset = f.next()? == "1";
    let ev = f.next()?;
    let events = if ev == "-" {
        Vec::new()
    } else {
        ev.split(',')
            .filter_map(|e| {
                let mut p = e.split(':');
                Some((
                    p.next()?.parse().ok()?,
                    p.next()?.parse().ok()?,
                    p.next()?.parse().ok()?,
                    p.next()?.parse().ok()?,
                ))
            })
            .collect()
    };
    let points = f.filter_map(parse_v3).collect();
    Some(Path {
        points,
        events,
        base,
        reset,
    })
}

fn phase(s: &str) -> Phase {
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

/// Everything in a dump: the course, its paths and every race snapshot.
#[derive(Debug, Default)]
pub struct Parsed {
    pub course: Option<Course>,
    pub paths: Paths,
    pub races: Vec<Race>,
}

pub fn parse(text: &str) -> Parsed {
    let mut out = Parsed::default();
    for line in text.lines() {
        let (head, rest) = line.split_once(' ').unwrap_or((line, ""));
        match head {
            "course" => {
                let (code, name) = rest.split_once(' ').unwrap_or((rest, ""));
                out.course = Some(Course {
                    index: 0,
                    code: code.into(),
                    name: name.into(),
                });
            }
            "track" => out.paths.track.extend(parse_path(rest)),
            "ai" => out.paths.ai.extend(parse_path(rest)),
            "start" => out.paths.starts.extend(parse_v3(rest)),
            "checkpoint" => out.paths.checkpoints.extend(rest.parse::<f32>().ok()),
            "race" => {
                let f: Vec<&str> = rest.split_whitespace().collect();
                if f.len() >= 4 {
                    out.races.push(Race {
                        frame: f[0].parse().unwrap_or(0),
                        phase: phase(f[1]),
                        race_ticks: f[2].parse().unwrap_or(0),
                        position_mode: f[3].parse().unwrap_or(0),
                        riders: Vec::new(),
                        course: out.course.clone(),
                    });
                }
            }
            "rider" => {
                let f: Vec<&str> = rest.split_whitespace().collect();
                let (Some(race), true) = (out.races.last_mut(), f.len() >= 10) else {
                    continue;
                };
                let rider = (|| {
                    Some(Rider {
                        slot: f[0].parse().ok()?,
                        human: f[1] == "1",
                        view: f[2].parse().ok()?,
                        rank: f[3].parse().ok()?,
                        finished: f[4] == "1",
                        character: f[5].parse().ok(),
                        dist_to_finish: f[6].parse().ok()?,
                        pos: parse_v3(f[7])?,
                        forward: parse_v3(f[8])?,
                        vel: parse_v3(f[9])?,
                        actor: false,
                    })
                })();
                race.riders.extend(rider);
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let paths = Paths {
            track: vec![Path {
                points: vec![[0.0, 0.0, 0.0], [100.0, 0.0, -10.0]],
                events: vec![(1, 0, 90.0, 90.0)],
                base: 100.0,
                reset: false,
            }],
            ai: vec![],
            starts: vec![[1.0, 2.0, 3.0]],
            checkpoints: vec![50.0],
        };
        let race = Race {
            phase: Phase::Race,
            frame: 10,
            race_ticks: 5,
            position_mode: 1,
            riders: vec![Rider {
                slot: 0,
                human: true,
                view: 0,
                actor: false,
                pos: [1.0, 2.0, 3.0],
                forward: [0.0, 1.0, 0.0],
                vel: [0.0, 100.0, 0.0],
                rank: 2,
                dist_to_finish: 1234.0,
                finished: false,
                character: Some(0),
            }],
            course: None,
        };
        let mut s = String::new();
        let course = Course {
            index: 0,
            code: "BRA2".into(),
            name: "Metro City".into(),
        };
        write_paths(&mut s, Some(&course), &paths);
        write_race(&mut s, &race);
        let p = parse(&s);
        assert_eq!(p.paths, paths);
        assert_eq!(p.course.unwrap().name, "Metro City");
        assert_eq!(p.races.len(), 1);
        assert_eq!(p.races[0].riders, race.riders);
    }
}
