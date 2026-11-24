//! The course's shape seen from above, and the transforms that put it on a
//! screen.
//!
//! The world is Z-up in centimetres; the map drops Z and looks down, with
//! world +X to the right and +Y up before it is turned ([`Xf`]).

use ssx3_racemap::paths::Paths;
use ssx3_racemap::trail::Trails;

pub type P2 = [f32; 2];

/// What is drawn of the course.
#[derive(Debug, Clone, Default)]
pub struct Shape {
    /// The race line and its branches (track paths), or trajectory lines.
    pub lines: Vec<Vec<P2>>,
    /// The CPU racing lines that leave the race line (alternative routes),
    /// drawn thinner.
    pub routes: Vec<Vec<P2>>,
    /// The start: where the race line begins and its direction.
    pub start: Option<(P2, P2)>,
    /// The finish line and the race line's direction there.
    pub finish: Option<(P2, P2)>,
    /// The race line from start to finish, for the progress bar (distance
    /// to the finish at the start, cm).
    pub length: f32,
    /// From recorded trajectories, not the course's paths.
    pub from_trails: bool,
}

fn xy(p: [f32; 3]) -> P2 {
    [p[0], p[1]]
}

fn sub(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

fn len(a: P2) -> f32 {
    (a[0] * a[0] + a[1] * a[1]).sqrt()
}

fn norm(a: P2) -> P2 {
    let l = len(a).max(1e-6);
    [a[0] / l, a[1] / l]
}

/// Distance from `p` to the segment `a`-`b`.
pub fn seg_dist(p: P2, a: P2, b: P2) -> f32 {
    let ab = sub(b, a);
    let ap = sub(p, a);
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 {
        ((ap[0] * ab[0] + ap[1] * ab[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    len(sub(p, [a[0] + ab[0] * t, a[1] + ab[1] * t]))
}

/// Douglas-Peucker: drop points closer than `tol` to the simplified line.
pub fn simplify(pts: &[P2], tol: f32) -> Vec<P2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut far = (0.0f32, 0usize);
        for i in a + 1..b {
            let d = seg_dist(pts[i], pts[a], pts[b]);
            if d > far.0 {
                far = (d, i);
            }
        }
        if far.0 > tol {
            keep[far.1] = true;
            stack.push((a, far.1));
            stack.push((far.1, b));
        }
    }
    pts.iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| *p)
        .collect()
}

/// Distance from `p` to the nearest point of `lines`.
fn near(lines: &[Vec<P2>], p: P2) -> f32 {
    lines
        .iter()
        .flat_map(|l| l.windows(2))
        .map(|w| seg_dist(p, w[0], w[1]))
        .fold(f32::INFINITY, f32::min)
}

/// AI racing lines further than this from the race line count as an
/// alternative route (cm).
const ROUTE_GAP: f32 = 2500.0;

impl Shape {
    /// From the course's own paths.
    pub fn from_paths(paths: &Paths) -> Self {
        let lines: Vec<Vec<P2>> = paths
            .track
            .iter()
            .map(|t| simplify(&t.points.iter().map(|p| xy(*p)).collect::<Vec<_>>(), 150.0))
            .filter(|l| l.len() >= 2)
            .collect();
        let mut s = Shape {
            lines,
            ..Default::default()
        };
        // The finish line: the track path with the finish event.
        if let Some(t) = paths.track.iter().find(|t| t.finish().is_some()) {
            let d = t.finish().unwrap();
            if let (Some(a), Some(b)) = (t.point_at(d - 500.0), t.point_at(d)) {
                s.finish = Some((xy(b), norm(sub(xy(b), xy(a)))));
            }
        }
        // The start: the race line's point furthest from the finish, i.e.
        // the track path with the largest distance left at its start that
        // is still a race (not the lead-in before the gate): the start points
        // tell which.
        let start_pt = paths.starts.first().map(|p| xy(*p));
        let first = match start_pt {
            Some(sp) => paths.track.iter().min_by(|a, b| {
                let da = near(&[a.points.iter().map(|p| xy(*p)).collect()], sp);
                let db = near(&[b.points.iter().map(|p| xy(*p)).collect()], sp);
                da.total_cmp(&db)
            }),
            None => paths.track.iter().max_by(|a, b| a.base.total_cmp(&b.base)),
        };
        if let Some(t) = first {
            let pts: Vec<P2> = t.points.iter().map(|p| xy(*p)).collect();
            // Where along this path the start point is (else its start).
            let at = start_pt
                .and_then(|sp| {
                    pts.iter()
                        .enumerate()
                        .min_by(|a, b| len(sub(*a.1, sp)).total_cmp(&len(sub(*b.1, sp))))
                        .map(|(i, _)| i)
                })
                .unwrap_or(0)
                .min(pts.len().saturating_sub(2));
            if pts.len() >= 2 {
                s.start = Some((start_pt.unwrap_or(pts[at]), norm(sub(pts[at + 1], pts[at]))));
            }
            s.length = t.base;
        }
        // CPU racing lines away from the race line: shortcuts and
        // alternative routes.
        for a in paths.ai.iter().filter(|a| !a.reset) {
            let pts: Vec<P2> =
                simplify(&a.points.iter().map(|p| xy(*p)).collect::<Vec<_>>(), 150.0);
            if pts.len() < 2 {
                continue;
            }
            // Keep the stretches that are away from the race line.
            let mut run: Vec<P2> = Vec::new();
            for p in &pts {
                if near(&s.lines, *p) > ROUTE_GAP {
                    if run.is_empty() {
                        // Start the route where it leaves the line.
                        if let Some(prev) = pts.iter().take_while(|q| !std::ptr::eq(*q, p)).last() {
                            run.push(*prev);
                        }
                    }
                    run.push(*p);
                } else if !run.is_empty() {
                    run.push(*p);
                    if run.len() >= 3 {
                        s.routes.push(std::mem::take(&mut run));
                    } else {
                        run.clear();
                    }
                }
            }
            if run.len() >= 3 {
                s.routes.push(run);
            }
        }
        if s.lines.is_empty() {
            // No track paths (freestyle): the racing lines are the course.
            s.lines = std::mem::take(&mut s.routes);
        }
        s
    }

    /// From recorded trajectories.
    pub fn from_trails(t: &Trails) -> Self {
        Shape {
            lines: t
                .lines
                .iter()
                .map(|l| simplify(&l.iter().map(|p| xy(*p)).collect::<Vec<_>>(), 200.0))
                .filter(|l| l.len() >= 2)
                .collect(),
            from_trails: true,
            ..Default::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The course's direction near `p`: along the nearest line, from a
    /// little behind to further ahead (the lines run start to finish).
    /// `None` when `p` is far from every line.
    pub fn direction_at(&self, p: P2) -> Option<P2> {
        let mut best: Option<(f32, usize, usize, f32)> = None;
        for (li, l) in self.lines.iter().enumerate() {
            for (i, w) in l.windows(2).enumerate() {
                let d = seg_dist(p, w[0], w[1]);
                if best.is_none_or(|b| d < b.0) {
                    let ab = sub(w[1], w[0]);
                    let l2 = (ab[0] * ab[0] + ab[1] * ab[1]).max(1e-6);
                    let t = (((p[0] - w[0][0]) * ab[0] + (p[1] - w[0][1]) * ab[1]) / l2)
                        .clamp(0.0, 1.0);
                    best = Some((d, li, i, t));
                }
            }
        }
        let (d, li, i, t) = best?;
        if d > 20_000.0 {
            return None;
        }
        let l = &self.lines[li];
        let at = |i: usize, t: f32| {
            let (a, b) = (l[i], l[i + 1]);
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        };
        let here = at(i, t);
        // Walk `dist` cm along the line from `here` (negative: back).
        let walk = |dist: f32| -> P2 {
            let mut left = dist.abs();
            let mut cur = here;
            if dist >= 0.0 {
                for k in i..l.len() - 1 {
                    let next = l[k + 1];
                    let seg = len(sub(next, cur));
                    if seg >= left {
                        let f = left / seg.max(1e-6);
                        return [
                            cur[0] + (next[0] - cur[0]) * f,
                            cur[1] + (next[1] - cur[1]) * f,
                        ];
                    }
                    left -= seg;
                    cur = next;
                }
            } else {
                for k in (0..=i).rev() {
                    let prev = l[k];
                    let seg = len(sub(prev, cur));
                    if seg >= left {
                        let f = left / seg.max(1e-6);
                        return [
                            cur[0] + (prev[0] - cur[0]) * f,
                            cur[1] + (prev[1] - cur[1]) * f,
                        ];
                    }
                    left -= seg;
                    cur = prev;
                }
            }
            cur
        };
        let dir = sub(walk(8_000.0), walk(-3_000.0));
        (len(dir) > 100.0).then(|| norm(dir))
    }

    /// Every point, for fitting.
    pub fn points(&self) -> impl Iterator<Item = &P2> {
        self.lines.iter().chain(&self.routes).flatten()
    }
}

/// World XY (cm) to screen pixels: turn by `angle`, scale, then put
/// `centre` at `origin`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Xf {
    pub centre: P2,
    pub angle: f32,
    /// Pixels per cm.
    pub scale: f32,
    pub origin: P2,
}

impl Xf {
    pub fn apply(&self, p: P2) -> P2 {
        // Looking down: world +Y is up the screen.
        let (x, y) = (p[0] - self.centre[0], -(p[1] - self.centre[1]));
        let (s, c) = self.angle.sin_cos();
        [
            self.origin[0] + (x * c - y * s) * self.scale,
            self.origin[1] + (x * s + y * c) * self.scale,
        ]
    }

    /// A world direction (heading angle, atan2(y, x)) as a screen angle
    /// (clockwise from screen +x, y down).
    pub fn screen_angle(&self, heading: f32) -> f32 {
        -heading + self.angle
    }
}

/// A rectangle in pixels: x, y, width, height.
pub type Rect = [f32; 4];

/// The course view's transform: the whole shape in `r`, turned so the run
/// goes top to bottom, or left to right when that shows it much larger.
pub fn fit_course(shape: &Shape, r: Rect, margin: f32) -> Option<Xf> {
    let pts: Vec<P2> = shape.points().copied().collect();
    if pts.len() < 2 {
        return None;
    }
    // The run's direction: start to finish, else the first line's ends.
    let run = match (shape.start, shape.finish) {
        (Some((s, _)), Some((f, _))) => sub(f, s),
        _ => {
            let l = &shape.lines[0];
            sub(*l.last().unwrap(), l[0])
        }
    };
    // Map space before turning: x right, y down (world y flipped).
    let run = [run[0], -run[1]];
    let run_angle = run[1].atan2(run[0]);
    let (w, h) = (
        (r[2] - 2.0 * margin).max(1.0),
        (r[3] - 2.0 * margin).max(1.0),
    );
    let mut best: Option<(f32, f32, P2)> = None;
    for step in 0..120 {
        let angle = step as f32 * std::f32::consts::TAU / 120.0;
        // Where the run points after turning (screen angle, y down).
        let dir = run_angle + angle;
        let (dx, dy) = (dir.cos(), dir.sin());
        // Downhill reads down the screen: top to bottom within 35 degrees,
        // or left to right, level to 55 degrees down (never uphill).
        let down = dy > 0.819;
        let right = dx > 0.57 && dy > -0.15;
        if !(down || right) {
            continue;
        }
        let (s, c) = angle.sin_cos();
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for p in &pts {
            let (x, y) = (p[0], -p[1]);
            let q = [x * c - y * s, x * s + y * c];
            for k in 0..2 {
                lo[k] = lo[k].min(q[k]);
                hi[k] = hi[k].max(q[k]);
            }
        }
        let scale = (w / (hi[0] - lo[0]).max(1.0)).min(h / (hi[1] - lo[1]).max(1.0));
        // Prefer top to bottom, and the straightest of either.
        let straight = if down { dy } else { dx };
        let score = scale * if down { 1.15 } else { 1.0 } * (0.9 + 0.1 * straight);
        if best.is_none_or(|b| score > b.0) {
            // The box's centre back in world space (inverse turn).
            let m = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
            let (x, y) = (m[0] * c + m[1] * s, -m[0] * s + m[1] * c);
            best = Some((score, angle, [x, -y]));
        }
    }
    let (_, angle, centre) = best?;
    // Recompute the scale for the chosen angle.
    let probe = Xf {
        centre,
        angle,
        scale: 1.0,
        origin: [0.0, 0.0],
    };
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for p in &pts {
        let q = probe.apply(*p);
        for k in 0..2 {
            lo[k] = lo[k].min(q[k]);
            hi[k] = hi[k].max(q[k]);
        }
    }
    let scale = (w / (hi[0] - lo[0]).max(1.0)).min(h / (hi[1] - lo[1]).max(1.0));
    Some(Xf {
        centre,
        angle,
        scale,
        origin: [r[0] + r[2] / 2.0, r[1] + r[3] / 2.0],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplify_keeps_corners() {
        let pts = vec![[0.0, 0.0], [1.0, 0.01], [2.0, 0.0], [2.0, 5.0]];
        assert_eq!(
            simplify(&pts, 0.1),
            vec![[0.0, 0.0], [2.0, 0.0], [2.0, 5.0]]
        );
    }

    #[test]
    fn course_runs_top_to_bottom() {
        // A course running east (+x) and a bit north.
        let line: Vec<P2> = (0..50)
            .map(|i| [i as f32 * 1000.0, i as f32 * 100.0])
            .collect();
        let shape = Shape {
            start: Some((line[0], [1.0, 0.0])),
            finish: Some((*line.last().unwrap(), [1.0, 0.0])),
            lines: vec![line.clone()],
            ..Default::default()
        };
        // A tall screen: the run goes down it.
        let xf = fit_course(&shape, [0.0, 0.0, 400.0, 800.0], 10.0).unwrap();
        let a = xf.apply(line[0]);
        let b = xf.apply(*line.last().unwrap());
        assert!(b[1] - a[1] > 600.0, "{a:?} {b:?}");
        for p in &line {
            let q = xf.apply(*p);
            assert!(
                q[0] >= 9.0 && q[0] <= 391.0 && q[1] >= 9.0 && q[1] <= 791.0,
                "{q:?}"
            );
        }
        // A very wide screen: left to right shows it larger.
        let xf = fit_course(&shape, [0.0, 0.0, 1600.0, 200.0], 10.0).unwrap();
        let a = xf.apply(line[0]);
        let b = xf.apply(*line.last().unwrap());
        assert!(b[0] - a[0] > 1200.0, "{a:?} {b:?}");
    }

    #[test]
    fn screen_angle_follows_the_transform() {
        let xf = Xf {
            centre: [0.0, 0.0],
            angle: 0.0,
            scale: 1.0,
            origin: [0.0, 0.0],
        };
        // World north (+y) is screen up: angle -90°.
        let a = xf.screen_angle(std::f32::consts::FRAC_PI_2);
        let p = xf.apply([0.0, 10.0]);
        assert!((a.sin() * 10.0 - p[1]).abs() < 1e-4 && (a.cos() * 10.0 - p[0]).abs() < 1e-4);
    }
}
