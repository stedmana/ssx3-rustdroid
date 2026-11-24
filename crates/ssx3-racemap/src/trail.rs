//! Trajectory outlines: the fallback map for events without path data.
//!
//! While riders are on the course, their positions are recorded as
//! polylines (a point every [`STEP`] cm). Ground already covered (a grid of
//! [`CELL`] cm cells) is not recorded twice, so the outline grows with new
//! ground only, across runs. The front end keeps it per course in app
//! storage (user data derived from the game, never in the repository).

use std::collections::HashMap;

use crate::race::Race;

/// Distance between recorded points, cm.
pub const STEP: f32 = 400.0;
/// A rider that moved further than this in one sample was reset (a wipeout
/// put back on the course, a restart): the line breaks.
pub const JUMP: f32 = 6000.0;
/// Coverage grid cell, cm.
pub const CELL: f32 = 1000.0;
/// At most this many points are kept.
pub const MAX_POINTS: usize = 40_000;

#[derive(Debug, Default, Clone)]
pub struct Trails {
    pub lines: Vec<Vec<[f32; 3]>>,
    /// Covered cells and the line that covered them.
    covered: HashMap<(i32, i32), usize>,
    /// Per rider slot: the last recorded point and the line it extends
    /// (`None`: on covered ground).
    last: [Option<([f32; 3], Option<usize>)>; 8],
    points: usize,
    /// Changed since [`Trails::take_changed`].
    changed: bool,
}

fn cell(p: [f32; 3]) -> (i32, i32) {
    ((p[0] / CELL).floor() as i32, (p[1] / CELL).floor() as i32)
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

impl Trails {
    pub fn is_empty(&self) -> bool {
        self.points == 0
    }

    pub fn points(&self) -> usize {
        self.points
    }

    /// Record the riders of `race` (every frame is fine: points are spaced
    /// by distance).
    pub fn record(&mut self, race: &Race) {
        if !race.phase.on_course() {
            self.last = Default::default();
            return;
        }
        for r in &race.riders {
            let slot = r.slot as usize;
            if slot >= self.last.len() {
                continue;
            }
            self.sample(slot, r.pos);
        }
    }

    fn sample(&mut self, slot: usize, p: [f32; 3]) {
        let Some((prev, line)) = self.last[slot] else {
            self.last[slot] = Some((p, None));
            return;
        };
        let d = dist(prev, p);
        if d > JUMP {
            self.last[slot] = Some((p, None));
            return;
        }
        if d < STEP || self.points >= MAX_POINTS {
            return;
        }
        let c = cell(p);
        // New ground: not covered, or covered by this very line.
        let new_ground = match (self.covered.get(&c), line) {
            (None, _) => true,
            (Some(owner), Some(l)) => *owner == l,
            (Some(_), None) => false,
        };
        let line = match (line, new_ground) {
            (Some(i), _) => {
                self.lines[i].push(p);
                self.points += 1;
                self.changed = true;
                // Back on covered ground: this line ends here.
                new_ground.then_some(i)
            }
            (None, true) => {
                self.lines.push(vec![prev, p]);
                self.points += 2;
                self.changed = true;
                Some(self.lines.len() - 1)
            }
            (None, false) => None,
        };
        // Cover the cell the segment left too, so a rider and the riders
        // following close behind share one line.
        if let Some(l) = line {
            self.covered.entry(c).or_insert(l);
            self.covered.entry(cell(prev)).or_insert(l);
        }
        self.last[slot] = Some((p, line));
    }

    /// Whether anything was recorded since the last call.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// One line per polyline: `x,y,z x,y,z ...` (whole cm).
    pub fn to_text(&self) -> String {
        let mut s = String::from("# ssx3-rustdroid race map trails v1\n");
        for l in &self.lines {
            let pts: Vec<String> = l
                .iter()
                .map(|p| format!("{:.0},{:.0},{:.0}", p[0], p[1], p[2]))
                .collect();
            s.push_str(&pts.join(" "));
            s.push('\n');
        }
        s
    }

    pub fn from_text(text: &str) -> Self {
        let mut t = Trails::default();
        for line in text.lines() {
            if line.starts_with('#') {
                continue;
            }
            let pts: Vec<[f32; 3]> = line
                .split_whitespace()
                .filter_map(|v| {
                    let mut it = v.split(',').map(|x| x.parse::<f32>().ok());
                    Some([it.next()??, it.next()??, it.next()??])
                })
                .collect();
            if pts.len() >= 2 && t.points + pts.len() <= MAX_POINTS {
                for p in &pts {
                    t.covered.entry(cell(*p)).or_insert(t.lines.len());
                }
                t.points += pts.len();
                t.lines.push(pts);
            }
        }
        t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_new_ground_once() {
        let mut t = Trails::default();
        // A rider going down a straight line.
        for i in 0..100 {
            t.sample(0, [0.0, -(i as f32) * 100.0, 0.0]);
        }
        assert_eq!(t.lines.len(), 1);
        let n = t.points();
        assert!(n > 20);
        // A second rider on the same line adds nothing.
        for i in 0..100 {
            t.sample(1, [50.0, -(i as f32) * 100.0, 0.0]);
        }
        assert_eq!(t.points(), n);
        // A jump breaks the line, new ground starts a new one.
        t.sample(0, [50_000.0, 0.0, 0.0]);
        for i in 0..20 {
            t.sample(0, [50_000.0 + i as f32 * 100.0, 0.0, 0.0]);
        }
        assert_eq!(t.lines.len(), 2);
        let back = Trails::from_text(&t.to_text());
        assert_eq!(back.lines.len(), 2);
        assert_eq!(back.points(), t.points());
    }
}
