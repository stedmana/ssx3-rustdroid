//! Small helpers for the statistics (`perf`), host-testable.

/// The `p`th percentile of `v` (sorts it).
pub fn pct(v: &mut [f32], p: f64) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_unstable_by(|a, b| a.total_cmp(b));
    let i = ((p / 100.0) * (v.len() - 1) as f64).round() as usize;
    v[i.min(v.len() - 1)]
}

/// The first `k` numbers in `s` after `key` (none if `key` is not there).
pub fn nums_after(s: &str, key: &str, k: usize) -> Vec<f64> {
    let Some(i) = s.find(key) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s[i + key.len()..].chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() || (ch == '.' && !cur.is_empty()) {
            cur.push(ch);
        } else if !cur.is_empty() {
            if let Ok(x) = cur.trim_end_matches('.').parse() {
                out.push(x);
                if out.len() == k {
                    break;
                }
            }
            cur.clear();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_after_a_key() {
        let s = "frame sink: 5.50 ms per frame on the game thread, typed frame 5.12 ms (2600 frames); waits for the build 0.10 ms, for the depth 12.79 ms";
        assert_eq!(nums_after(s, "typed frame ", 2), vec![5.12, 2600.0]);
        assert_eq!(nums_after(s, "for the depth ", 1), vec![12.79]);
        assert_eq!(nums_after(s, "nope", 1), Vec::<f64>::new());
        let g = "GPU waits per frame (calls x ms): gfx-take-depth 1.000 x 7.81 ms (thread), gfx-render-queue 0.500 x 1.20 ms (thread)";
        assert_eq!(nums_after(g, "gfx-take-depth ", 2), vec![1.0, 7.81]);
        assert_eq!(nums_after(g, "gfx-render-queue ", 2), vec![0.5, 1.2]);
    }

    #[test]
    fn percentiles() {
        let mut v: Vec<f32> = (1..=100).map(|x| x as f32).collect();
        assert_eq!(pct(&mut v, 50.0), 51.0);
        assert_eq!(pct(&mut v, 99.0), 99.0);
        assert_eq!(pct(&mut [], 50.0), 0.0);
    }
}
