//! Scripted input (`SSX3_INPUT`), parsed exactly as the desktop runner does.
//!
//! `SSX3_INPUT="300:4000:10,400:0008:10"` presses Cross (0x4000) at frame 300
//! for 10 frames, then Start (0x0008) at frame 400. The length defaults to 6
//! frames; an optional fourth field picks the pad (1 or 2; default 1):
//! `"500:0008:8:2"`. Malformed entries are skipped.

/// One press: from frame `at`, `bits` (libpad, hex) held `len` frames on pad
/// `pad` (0 or 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub at: u64,
    pub bits: u16,
    pub len: u64,
    pub pad: usize,
}

pub fn parse(spec: &str) -> Vec<Press> {
    spec.split(',')
        .filter_map(|e| {
            let p: Vec<&str> = e.split(':').collect();
            Some(Press {
                at: p.first()?.parse().ok()?,
                bits: u16::from_str_radix(p.get(1)?, 16).ok()?,
                len: p.get(2).and_then(|s| s.parse().ok()).unwrap_or(6),
                pad: p
                    .get(3)
                    .and_then(|s| s.parse::<usize>().ok())
                    .map_or(0, |n| (n.max(1) - 1) & 1),
            })
        })
        .collect()
}

/// The buttons held on each pad at frame `f`.
pub fn held(script: &[Press], f: u64) -> [u16; 2] {
    let mut held = [0u16; 2];
    for p in script {
        if f >= p.at && f < p.at + p.len {
            held[p.pad] |= p.bits;
        }
    }
    held
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_defaults_and_pads() {
        let s = parse("300:4000:10,400:0008,500:0008:8:2,bad,1:zz:3,600:0010:2:7");
        assert_eq!(
            s,
            [
                Press {
                    at: 300,
                    bits: 0x4000,
                    len: 10,
                    pad: 0
                },
                Press {
                    at: 400,
                    bits: 0x0008,
                    len: 6,
                    pad: 0
                },
                Press {
                    at: 500,
                    bits: 0x0008,
                    len: 8,
                    pad: 1
                },
                // Pad 7 wraps like the desktop's `(n - 1) & 1`.
                Press {
                    at: 600,
                    bits: 0x0010,
                    len: 2,
                    pad: 0
                },
            ]
        );
        assert!(parse("").is_empty());
    }

    #[test]
    fn held_windows_overlap() {
        let s = parse("10:4000:5,12:0008:1,12:0020:1:2");
        assert_eq!(held(&s, 9), [0, 0]);
        assert_eq!(held(&s, 10), [0x4000, 0]);
        assert_eq!(held(&s, 12), [0x4008, 0x20]);
        assert_eq!(held(&s, 14), [0x4000, 0]);
        assert_eq!(held(&s, 15), [0, 0]);
    }
}
