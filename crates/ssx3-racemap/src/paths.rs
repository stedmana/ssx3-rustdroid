//! The course's own path data: the path system `gPaths` (`cPathSys`, a
//! static object at 0x4d33a0) that the AI and the race positions use.
//!
//! Layout (the C++ decompilation's `path/pathsys.h`, `basepath.h`,
//! `trackpath.h`, `aipath.h`; names and offsets from SSX On Tour's DWARF,
//! checked against retail code):
//!
//! ```text
//! cPathSys (0x50) at 0x4d33a0
//!   +0x00 NumStartpoints   +0x04 tPathStartpoint* (0x28 each: Arg, Type, Pos @+8, Dir @+0x14, ...)
//!   +0x08 NumAIPaths       +0x0c cAIPath*    (0x40 each)
//!   +0x10 NumTrackPaths    +0x14 cTrackPath* (0x3c each)
//!   +0x18 tPathCheckpoint[6] {int TimeBonusSec; float DistanceLeft}
//!   +0x48 char* Data       +0x4c bool IsFileLoaded
//! cPath (the base of both)
//!   +0x00 NumEvents  +0x04 tPathEventNode* (0x10: Type, Arg, ParamStart, ParamEnd)
//!   +0x08 NumNodes   +0x0c Start (vec3)   +0x18 tPathNode* (0x10: Dir vec3, Len)
//!   +0x1c MinBound   +0x28 MaxBound       +0x34 vptr
//! cTrackPath +0x38 BaseDistanceLeft (distance to the finish at the path's start)
//! cAIPath    +0x38 PathAttributes, +0x3c IsResetPath
//! ```
//!
//! A path is a polyline: node i goes from the current point along `Dir` for
//! `Len` cm. Track paths are the race line (the finish-distance path, with
//! its branches: forks are events 18/20); event type 1 marks the finish
//! line (its `ParamStart` is the distance along the path). AI paths are the
//! CPU riders' racing lines (more of them, with the alternative routes).

use crate::guest::Ram;

/// `gPaths`.
pub const PATH_SYS: u32 = 0x004d_33a0;
const TRACK_PATH_SIZE: u32 = 0x3c;
const AI_PATH_SIZE: u32 = 0x40;
/// Sanity limits for garbage.
const MAX_PATHS: i32 = 512;
const MAX_NODES: i32 = 20_000;
const MAX_EVENTS: i32 = 4096;

/// Path event types used here.
pub mod event {
    /// The finish line (track paths).
    pub const FINISH: i32 = 1;
}

/// One path as a polyline in world space (cm, Z up).
#[derive(Debug, Clone, PartialEq)]
pub struct Path {
    pub points: Vec<[f32; 3]>,
    /// Path events: (type, arg, start, end) distances along the path.
    pub events: Vec<(i32, i32, f32, f32)>,
    /// Track paths: the distance left to the finish at the path's start.
    /// AI paths: their attribute bits (as a float, for one type).
    pub base: f32,
    /// AI paths: a reset path (where wiped-out riders are put back), not a
    /// racing line.
    pub reset: bool,
}

impl Path {
    /// The polyline's length, cm.
    pub fn length(&self) -> f32 {
        self.points
            .windows(2)
            .map(|w| dist(w[0], w[1]))
            .sum::<f32>()
    }

    /// The point `d` cm along the path (clamped to its ends).
    pub fn point_at(&self, d: f32) -> Option<[f32; 3]> {
        let first = *self.points.first()?;
        if d <= 0.0 {
            return Some(first);
        }
        let mut left = d;
        for w in self.points.windows(2) {
            let l = dist(w[0], w[1]);
            if left <= l && l > 0.0 {
                let t = left / l;
                return Some([
                    w[0][0] + (w[1][0] - w[0][0]) * t,
                    w[0][1] + (w[1][1] - w[0][1]) * t,
                    w[0][2] + (w[1][2] - w[0][2]) * t,
                ]);
            }
            left -= l;
        }
        self.points.last().copied()
    }

    /// The finish line's distance along the path, if it has one.
    pub fn finish(&self) -> Option<f32> {
        self.events
            .iter()
            .find(|e| e.0 == event::FINISH)
            .map(|e| e.2)
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The loaded paths.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Paths {
    pub track: Vec<Path>,
    pub ai: Vec<Path>,
    /// Race start points (position).
    pub starts: Vec<[f32; 3]>,
    /// Checkpoints: distance left to the finish.
    pub checkpoints: Vec<f32>,
}

impl Paths {
    pub fn is_empty(&self) -> bool {
        self.track.is_empty() && self.ai.is_empty()
    }

    /// A key that tells one loaded path file from another (FNV-1a over the
    /// path counts, node counts and start points, rounded to a metre).
    pub fn key(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut eat = |v: u64| {
            for b in v.to_le_bytes() {
                h ^= b as u64;
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        };
        eat(self.track.len() as u64);
        eat(self.ai.len() as u64);
        for p in self.track.iter().chain(&self.ai) {
            eat(p.points.len() as u64);
            if let Some(s) = p.points.first() {
                for v in s {
                    eat((v / 100.0).round() as i64 as u64);
                }
            }
        }
        h
    }

    /// The main race line: the track path with the finish line, else the
    /// longest track path, else the longest AI racing line.
    pub fn main_line(&self) -> Option<&Path> {
        self.track
            .iter()
            .find(|p| p.finish().is_some())
            .or_else(|| {
                self.track
                    .iter()
                    .max_by(|a, b| a.length().total_cmp(&b.length()))
            })
            .or_else(|| {
                self.ai
                    .iter()
                    .filter(|p| !p.reset)
                    .max_by(|a, b| a.length().total_cmp(&b.length()))
            })
    }
}

/// A cheap check for a new path file: the loaded flag, the counts and the
/// array and data pointers (`None` when nothing is loaded). Read the paths
/// again when it changes.
pub fn signature(ram: Ram<'_>) -> Option<[u32; 6]> {
    let s = PATH_SYS;
    let loaded = ram.u32(s + 0x4c)?;
    if loaded == 0 {
        return None;
    }
    Some([
        loaded,
        ram.u32(s + 0x08)?,
        ram.u32(s + 0x0c)?,
        ram.u32(s + 0x10)?,
        ram.u32(s + 0x14)?,
        ram.u32(s + 0x48)?,
    ])
}

/// Read the path system (`None` when no path file is loaded, or garbage).
pub fn read(ram: Ram<'_>) -> Option<Paths> {
    let s = PATH_SYS;
    if ram.u32(s + 0x4c)? == 0 {
        return None;
    }
    let mut out = Paths::default();
    let n_track = ram.i32(s + 0x10)?;
    let n_ai = ram.i32(s + 0x08)?;
    if !(0..=MAX_PATHS).contains(&n_track) || !(0..=MAX_PATHS).contains(&n_ai) {
        return None;
    }
    if n_track > 0 {
        let base = ram.ptr(s + 0x14)?;
        for i in 0..n_track as u32 {
            let p = base + i * TRACK_PATH_SIZE;
            if let Some(mut path) = read_path(ram, p) {
                path.base = ram.f32(p + 0x38).unwrap_or(0.0);
                out.track.push(path);
            }
        }
    }
    if n_ai > 0 {
        let base = ram.ptr(s + 0x0c)?;
        for i in 0..n_ai as u32 {
            let p = base + i * AI_PATH_SIZE;
            if let Some(mut path) = read_path(ram, p) {
                path.base = ram.i32(p + 0x38).unwrap_or(0) as f32;
                path.reset = ram.i32(p + 0x3c).unwrap_or(0) != 0;
                out.ai.push(path);
            }
        }
    }
    let n_start = ram.i32(s)?;
    if (1..=64).contains(&n_start) {
        if let Some(base) = ram.ptr(s + 4) {
            for i in 0..n_start as u32 {
                if let Some(p) = ram.vec3(base + i * 0x28 + 8) {
                    out.starts.push(p);
                }
            }
        }
    }
    for i in 0..6 {
        match ram.f32(s + 0x18 + 8 * i + 4) {
            Some(d) if d > 0.0 => out.checkpoints.push(d),
            _ => break,
        }
    }
    Some(out)
}

fn read_path(ram: Ram<'_>, p: u32) -> Option<Path> {
    let n = ram.i32(p + 0x08)?;
    if !(1..=MAX_NODES).contains(&n) {
        return None;
    }
    let nodes = ram.ptr(p + 0x18)?;
    let mut at = ram.vec3(p + 0x0c)?;
    let mut points = Vec::with_capacity(n as usize + 1);
    points.push(at);
    for i in 0..n as u32 {
        let dir = ram.vec3(nodes + i * 16)?;
        let len = ram.f32(nodes + i * 16 + 12)?;
        if !(0.0..1.0e6).contains(&len) {
            return None;
        }
        at = [
            at[0] + dir[0] * len,
            at[1] + dir[1] * len,
            at[2] + dir[2] * len,
        ];
        points.push(at);
    }
    let mut events = Vec::new();
    let ne = ram.i32(p).unwrap_or(0);
    if (1..=MAX_EVENTS).contains(&ne) {
        if let Some(ev) = ram.ptr(p + 4) {
            for i in 0..ne as u32 {
                let e = ev + i * 16;
                if let (Some(t), Some(a), Some(s), Some(end)) =
                    (ram.i32(e), ram.i32(e + 4), ram.f32(e + 8), ram.f32(e + 12))
                {
                    events.push((t, a, s, end));
                }
            }
        }
    }
    Some(Path {
        points,
        events,
        base: 0.0,
        reset: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::tests::Fake;

    #[test]
    fn reads_a_track_path() {
        let mut f = Fake::new();
        let s = PATH_SYS;
        let tracks = 0x20_0000;
        let nodes = 0x21_0000;
        let events = 0x22_0000;
        f.w32(s + 0x4c, 1);
        f.w32(s + 0x10, 1);
        f.w32(s + 0x14, tracks);
        f.w32(tracks + 0x08, 2);
        f.wv(tracks + 0x0c, [10.0, 20.0, 30.0]);
        f.w32(tracks + 0x18, nodes);
        f.wv(nodes, [1.0, 0.0, 0.0]);
        f.wf(nodes + 12, 100.0);
        f.wv(nodes + 16, [0.0, -1.0, 0.0]);
        f.wf(nodes + 28, 50.0);
        f.wf(tracks + 0x38, 150.0);
        f.w32(tracks, 1);
        f.w32(tracks + 4, events);
        f.w32(events, 1);
        f.wf(events + 8, 140.0);
        f.wf(s + 0x18 + 4, 75.0);
        let paths = read(f.ram()).unwrap();
        assert_eq!(paths.track.len(), 1);
        let t = &paths.track[0];
        assert_eq!(
            t.points,
            vec![
                [10.0, 20.0, 30.0],
                [110.0, 20.0, 30.0],
                [110.0, -30.0, 30.0]
            ]
        );
        assert_eq!(t.length(), 150.0);
        assert_eq!(t.finish(), Some(140.0));
        assert_eq!(t.point_at(125.0), Some([110.0, -5.0, 30.0]));
        assert_eq!(paths.checkpoints, vec![75.0]);
        assert!(paths.main_line().is_some());
        let k = paths.key();
        assert_eq!(k, read(f.ram()).unwrap().key());
    }

    #[test]
    fn nothing_without_a_file() {
        assert!(read(Fake::new().ram()).is_none());
    }
}
