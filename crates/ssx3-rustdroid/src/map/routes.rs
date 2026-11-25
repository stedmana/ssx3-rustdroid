//! The side routes worth drawing: the CPU racing lines' stretches away from
//! the race line, thinned out.
//!
//! A course's AI paths are many overlapping lines (Metro City has 20 racing
//! lines through its first streets alone). Drawn as they are, busy spots
//! become a web. Here:
//!
//! 1. Each AI line is resampled and cut into *stretches*: the runs of points
//!    further than `gap` from what is drawn already. A stretch starts and
//!    ends where its line comes back within `gap`, snapped onto the line it
//!    meets, so routes join the network instead of floating next to it.
//! 2. Stretches are taken longest first, each one cut again against the race
//!    line *and the routes taken so far*: a line running alongside a route
//!    already drawn (within `gap`) merges into it (and counts as one more
//!    user of it) instead of being drawn again.
//! 3. What is left must be long enough (`min_len`), go somewhere (not a spur
//!    out and back to where it left) and stray far enough from
//!    the network (`min_offset`) to be worth a line; one that never rejoins
//!    (a dead end: mostly lines running on past the finish, or starting off
//!    the course) must be as long as a major route.
//! 4. A route is *major* when it is long (`major_len`) or several racing
//!    lines take it; the others are drawn thinner and dimmer.
//!
//! The same routine serves the follow view (fine: metres) and the course
//! view (coarse: what is apart at the course's scale), see [`Params`].

use std::collections::HashMap;

use super::shape::{seg_dist, simplify, P2};

/// How fine the network is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Params {
    /// Closer than this to a line is on that line (cm).
    pub gap: f32,
    /// Shortest route kept (cm, along it).
    pub min_len: f32,
    /// A kept route strays at least this far from the network (cm).
    pub min_offset: f32,
    /// Routes this long are major (cm).
    pub major_len: f32,
}

impl Params {
    /// The follow view (about 3 pixels a metre).
    pub const FOLLOW: Params = Params {
        gap: 1_500.0,
        min_len: 6_000.0,
        min_offset: 2_500.0,
        major_len: 30_000.0,
    };

    /// The course view, at `cm_per_px` centimetres a pixel: what is closer
    /// than 10 pixels is one line there, and a route must show clear of the
    /// race line (drawn 14 pixels each side of its centre).
    pub fn course(cm_per_px: f32) -> Params {
        let f = Params::FOLLOW;
        Params {
            gap: (10.0 * cm_per_px).max(f.gap),
            min_len: (60.0 * cm_per_px).max(f.min_len),
            min_offset: (20.0 * cm_per_px).max(f.min_offset),
            major_len: (150.0 * cm_per_px).max(f.major_len),
        }
    }
}

/// One side route.
#[derive(Debug, Clone, PartialEq)]
pub struct Route {
    pub points: Vec<P2>,
    /// Drawn more strongly (long, or taken by several racing lines).
    pub major: bool,
    /// Length, cm.
    pub length: f32,
    /// How far it strays from the network at most, cm.
    pub offset: f32,
    /// Racing lines that take it (1 + those merged into it).
    pub users: u32,
    /// Does not come back to the network at one end (a dead end).
    pub open: bool,
}

/// Segments in a grid of `cell`-sized buckets, for "what is near here".
struct Grid {
    cell: f32,
    segs: Vec<(P2, P2, usize)>,
    buckets: HashMap<(i32, i32), Vec<u32>>,
}

/// Owner of the race line's segments in [`Grid`].
const RACE_LINE: usize = usize::MAX;

impl Grid {
    fn new(cell: f32) -> Self {
        Self {
            cell: cell.max(1.0),
            segs: Vec::new(),
            buckets: HashMap::new(),
        }
    }

    fn key(&self, v: f32) -> i32 {
        (v / self.cell).floor() as i32
    }

    fn add_line(&mut self, pts: &[P2], owner: usize) {
        for w in pts.windows(2) {
            let id = self.segs.len() as u32;
            self.segs.push((w[0], w[1], owner));
            let (x0, x1) = (
                self.key(w[0][0].min(w[1][0])),
                self.key(w[0][0].max(w[1][0])),
            );
            let (y0, y1) = (
                self.key(w[0][1].min(w[1][1])),
                self.key(w[0][1].max(w[1][1])),
            );
            for x in x0..=x1 {
                for y in y0..=y1 {
                    self.buckets.entry((x, y)).or_default().push(id);
                }
            }
        }
    }

    /// The nearest segment within `r` of `p`: (distance, nearest point, owner).
    fn nearest(&self, p: P2, r: f32) -> Option<(f32, P2, usize)> {
        let (x0, x1) = (self.key(p[0] - r), self.key(p[0] + r));
        let (y0, y1) = (self.key(p[1] - r), self.key(p[1] + r));
        let mut best: Option<(f32, u32)> = None;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for &id in self.buckets.get(&(x, y)).into_iter().flatten() {
                    let (a, b, _) = self.segs[id as usize];
                    let d = seg_dist(p, a, b);
                    if d <= r && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, id));
                    }
                }
            }
        }
        let (d, id) = best?;
        let (a, b, owner) = self.segs[id as usize];
        Some((d, closest(p, a, b), owner))
    }
}

fn closest(p: P2, a: P2, b: P2) -> P2 {
    let ab = [b[0] - a[0], b[1] - a[1]];
    let l2 = ab[0] * ab[0] + ab[1] * ab[1];
    let t = if l2 > 0.0 {
        (((p[0] - a[0]) * ab[0] + (p[1] - a[1]) * ab[1]) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    [a[0] + ab[0] * t, a[1] + ab[1] * t]
}

fn dist(a: P2, b: P2) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt()
}

fn length(pts: &[P2]) -> f32 {
    pts.windows(2).map(|w| dist(w[0], w[1])).sum()
}

/// `pts` with a point at least every `step` cm.
pub fn resample(pts: &[P2], step: f32) -> Vec<P2> {
    let mut out = Vec::with_capacity(pts.len() * 2);
    for w in pts.windows(2) {
        let n = (dist(w[0], w[1]) / step).ceil().max(1.0) as usize;
        for k in 0..n {
            let t = k as f32 / n as f32;
            out.push([
                w[0][0] + (w[1][0] - w[0][0]) * t,
                w[0][1] + (w[1][1] - w[0][1]) * t,
            ]);
        }
    }
    if let Some(l) = pts.last() {
        out.push(*l);
    }
    out
}

/// A closed stretch whose ends are closer than this part of its length is a
/// spur.
const SPUR: f32 = 0.3;

/// A line that ends this many gaps from the network is joined to it.
const REACH: f32 = 4.0;

/// A run of a line away from the network.
struct Stretch {
    points: Vec<P2>,
    offset: f32,
    /// Ends where its line ends (not back on the network), at either end.
    open: bool,
}

/// Cut `pts` (resampled) into the runs further than `gap` from `grid`. Also
/// gives the owners of what the near points are near (merges).
fn stretches(pts: &[P2], grid: &Grid, gap: f32) -> (Vec<Stretch>, Vec<usize>) {
    let near: Vec<Option<(f32, P2, usize)>> = pts.iter().map(|p| grid.nearest(*p, gap)).collect();
    let mut out = Vec::new();
    let mut owners = Vec::new();
    let mut i = 0;
    while i < pts.len() {
        if let Some((_, _, o)) = near[i] {
            owners.push(o);
            i += 1;
            continue;
        }
        let start = i;
        while i < pts.len() && near[i].is_none() {
            i += 1;
        }
        let mut run = Vec::with_capacity(i - start + 2);
        // Begin and end on the line it leaves and joins; a line that starts
        // or stops a little way off it (within `REACH` gaps) is joined too.
        let reach = |p: P2| grid.nearest(p, gap * REACH).map(|n| n.1);
        let mut open_start = start == 0;
        let mut open_end = i == pts.len();
        if let Some((_, at, _)) = start.checked_sub(1).and_then(|k| near[k]) {
            run.push(at);
        } else if let Some(at) = reach(pts[start]) {
            run.push(at);
            open_start = false;
        }
        let mut offset = 0.0f32;
        for p in &pts[start..i] {
            run.push(*p);
            // Distance to the network: beyond `gap`, so look further.
            let d = grid
                .nearest(*p, gap * 8.0)
                .map(|n| n.0)
                .unwrap_or(gap * 8.0);
            offset = offset.max(d);
        }
        if let Some((_, at, _)) = near.get(i).copied().flatten() {
            run.push(at);
        } else if let Some(at) = reach(pts[i - 1]) {
            run.push(at);
            open_end = false;
        }
        out.push(Stretch {
            points: run,
            offset,
            open: open_start || open_end,
        });
    }
    (out, owners)
}

/// The side routes of `ai` (the CPU racing lines) off `race` (the race
/// line and its branches), thinned out as the module says.
pub fn routes(race: &[Vec<P2>], ai: &[Vec<P2>], p: &Params) -> Vec<Route> {
    let step = p.gap / 2.0;
    let mut grid = Grid::new(p.gap * 2.0);
    for l in race {
        grid.add_line(&resample(l, p.gap * 4.0), RACE_LINE);
    }
    let lines: Vec<Vec<P2>> = ai.iter().map(|l| resample(l, step)).collect();
    // Candidates against the race line alone, longest first.
    let mut cands: Vec<(f32, usize, Vec<P2>)> = Vec::new();
    for (li, l) in lines.iter().enumerate() {
        for s in stretches(l, &grid, p.gap).0 {
            cands.push((length(&s.points), li, s.points));
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Route> = Vec::new();
    for (_, _, pts) in cands {
        // Again, against what is taken now: merge into routes alongside.
        let (parts, owners) = stretches(&resample(&pts, step), &grid, p.gap);
        let mut kept = false;
        for s in parts {
            let len = length(&s.points);
            let need = if s.open {
                p.major_len.max(2.0 * p.min_len)
            } else {
                p.min_len
            };
            // A spur: out and back to about where it left (a line wandering
            // off and returning), nowhere to go.
            let chord = dist(s.points[0], *s.points.last().unwrap());
            let spur = !s.open && chord < SPUR * len;
            if len < need || s.offset < p.min_offset || spur {
                continue;
            }
            let id = out.len();
            grid.add_line(&s.points, id);
            out.push(Route {
                points: simplify(&s.points, (p.gap / 10.0).max(150.0)),
                major: false,
                length: len,
                offset: s.offset,
                users: 1,
                open: s.open,
            });
            kept = true;
        }
        if !kept {
            // Mostly along routes taken already: one more user of the route
            // it ran along longest.
            let mut count: HashMap<usize, u32> = HashMap::new();
            for o in owners.into_iter().filter(|o| *o != RACE_LINE) {
                *count.entry(o).or_default() += 1;
            }
            if let Some((o, _)) = count.into_iter().max_by_key(|(o, n)| (*n, *o)) {
                out[o].users += 1;
            }
        }
    }
    for r in &mut out {
        r.major = r.length >= p.major_len || r.users >= 2;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A straight race line along x, 0 to 100 m.
    fn race() -> Vec<Vec<P2>> {
        vec![vec![[0.0, 0.0], [10_000.0, 0.0]]]
    }

    /// A detour off the race line: leaves at `x0`, `off` cm to the side,
    /// rejoins at `x1`.
    fn detour(x0: f32, x1: f32, off: f32) -> Vec<P2> {
        vec![
            [x0 - 1_000.0, 0.0],
            [x0, 0.0],
            [x0 + 1_000.0, off],
            [x1 - 1_000.0, off],
            [x1, 0.0],
            [x1 + 1_000.0, 0.0],
        ]
    }

    const P: Params = Params {
        gap: 1_000.0,
        min_len: 3_000.0,
        min_offset: 1_500.0,
        major_len: 20_000.0,
    };

    #[test]
    fn a_detour_is_a_route_joined_to_the_line() {
        let r = routes(&race(), &[detour(2_000.0, 8_000.0, 3_000.0)], &P);
        assert_eq!(r.len(), 1, "{r:?}");
        let route = &r[0];
        assert!(!route.major);
        assert!((route.offset - 3_000.0).abs() < 100.0, "{}", route.offset);
        // It starts and ends on the race line.
        let (a, b) = (route.points[0], *route.points.last().unwrap());
        assert!(a[1].abs() < 1.0 && b[1].abs() < 1.0, "{a:?} {b:?}");
        assert!(a[0] > 2_000.0 && b[0] < 8_000.0);
    }

    #[test]
    fn lines_along_the_race_line_are_dropped() {
        // Within the gap all the way: nothing to draw.
        let along = vec![[0.0, 500.0], [10_000.0, 800.0]];
        assert!(routes(&race(), &[along], &P).is_empty());
    }

    #[test]
    fn short_or_shallow_detours_are_dropped() {
        // Strays far enough but briefly (about 40 m there and back).
        let short = vec![
            [3_000.0, 0.0],
            [4_000.0, 0.0],
            [4_100.0, 2_000.0],
            [4_200.0, 0.0],
            [5_000.0, 0.0],
        ];
        // Long but hardly off the line.
        let shallow = detour(2_000.0, 8_000.0, 1_200.0);
        let p = Params {
            min_len: 5_000.0,
            ..P
        };
        assert!(routes(&race(), &[short, shallow], &p).is_empty());
    }

    #[test]
    fn parallel_lines_merge_into_one_major_route() {
        let a = detour(2_000.0, 8_000.0, 3_000.0);
        let b = detour(2_100.0, 7_900.0, 3_400.0);
        let c = detour(1_900.0, 8_100.0, 2_700.0);
        let r = routes(&race(), &[a, b, c], &P);
        assert_eq!(r.len(), 1, "{r:?}");
        assert_eq!(r[0].users, 3);
        assert!(r[0].major);
    }

    #[test]
    fn separate_routes_stay_separate() {
        let left = detour(2_000.0, 8_000.0, 3_000.0);
        let right = detour(2_000.0, 8_000.0, -3_000.0);
        let r = routes(&race(), &[left, right], &P);
        assert_eq!(r.len(), 2, "{r:?}");
        assert!(r.iter().all(|x| x.users == 1));
    }

    #[test]
    fn dead_ends_need_to_be_longer() {
        // Leaves the line and never comes back: 90 m off it (needs 200).
        let stub = vec![[5_000.0, 0.0], [5_000.0, 1_000.0], [5_000.0, 9_000.0]];
        assert!(routes(&race(), &[stub], &P).is_empty());
        let long = vec![[5_000.0, 0.0], [5_000.0, 1_000.0], [5_000.0, 25_000.0]];
        let r = routes(&race(), &[long], &P);
        assert_eq!(r.len(), 1);
        assert!(r[0].open);
    }

    #[test]
    fn spurs_are_dropped() {
        // Out 40 m and back to about where it left.
        let spur = vec![
            [3_000.0, 0.0],
            [4_000.0, 0.0],
            [4_500.0, 4_000.0],
            [5_000.0, 0.0],
            [6_000.0, 0.0],
        ];
        assert!(routes(&race(), &[spur], &P).is_empty());
    }

    #[test]
    fn lines_ending_near_the_network_join_it() {
        // Leaves the line, comes back to 30 m off it (3 gaps) and stops.
        let near_miss = vec![
            [2_000.0, 0.0],
            [3_000.0, 3_000.0],
            [7_000.0, 3_000.0],
            [7_500.0, 3_000.0],
        ];
        let r = routes(&race(), &[near_miss], &P);
        assert_eq!(r.len(), 1, "{r:?}");
        assert!(!r[0].open);
        let end = *r[0].points.last().unwrap();
        assert!(end[1].abs() < 1.0, "{end:?}");
    }

    #[test]
    fn long_routes_are_major() {
        let r = routes(
            &[vec![[0.0, 0.0], [40_000.0, 0.0]]],
            &[detour(2_000.0, 30_000.0, 3_000.0)],
            &P,
        );
        assert_eq!(r.len(), 1);
        assert!(r[0].major && r[0].length > 25_000.0);
    }

    #[test]
    fn course_params_scale_with_the_course() {
        // Big air: half a metre a pixel; a race: over two.
        let small = Params::course(50.0);
        let big = Params::course(220.0);
        assert_eq!(small, Params::FOLLOW);
        assert!(big.gap > 2_000.0 && big.min_offset > 4_000.0 && big.min_len > big.gap);
    }
}
