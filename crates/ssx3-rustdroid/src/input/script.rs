//! Scripted input for measurements (`RUSTDROID_INPUT`): the headless
//! runner's `SSX3_INPUT` format (`crates/ssx3-headless-android/src/script.rs`,
//! the desktop's), so the reference race (`scripts/bra2_input.txt`) plays
//! in the app too. Pad 1's presses are added to the player's.
//!
//! `300:4000:10,400:0008` presses Cross (0x4000) at frame 300 for 10
//! frames, then Start (0x0008) at frame 400 for the default 6. A value
//! starting with `@` names a file holding the list.

/// From frame `at`, `bits` (libpad, hex) held `len` frames on pad `pad`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    pub at: u64,
    pub bits: u16,
    pub len: u64,
    pub pad: usize,
}

/// The setting's value: a list, or `@file` holding one. Malformed entries
/// are skipped.
pub fn load(value: &str) -> Vec<Press> {
    match value.strip_prefix('@') {
        Some(path) => match std::fs::read_to_string(path.trim()) {
            Ok(text) => parse(&text),
            Err(e) => {
                log::warn!("RUSTDROID_INPUT: cannot read {path}: {e}");
                Vec::new()
            }
        },
        None => parse(value),
    }
}

pub fn parse(spec: &str) -> Vec<Press> {
    spec.split(',')
        .filter_map(|e| {
            let p: Vec<&str> = e.trim().split(':').collect();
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

/// The buttons held on pad `pad` at frame `f`.
pub fn held(script: &[Press], pad: usize, f: u64) -> u16 {
    script
        .iter()
        .filter(|p| p.pad == pad && f >= p.at && f < p.at + p.len)
        .fold(0, |b, p| b | p.bits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses() {
        let s = parse("300:4000:10, 400:0008,500:0008:8:2,bad\n");
        assert_eq!(s.len(), 3);
        assert_eq!(held(&s, 0, 305), 0x4000);
        assert_eq!(held(&s, 0, 310), 0);
        assert_eq!(held(&s, 0, 405), 0x0008);
        assert_eq!(held(&s, 1, 500), 0x0008);
        assert_eq!(held(&s, 0, 500), 0);
    }
}
