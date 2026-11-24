//! Read-only views of the guest's EE RAM.
//!
//! The map only ever *reads* guest memory (the game stays deterministic: the
//! headless reference RAM is unchanged with the map on). Every read goes
//! through [`Ram`], which bounds-checks the address and returns `None` for
//! anything outside the 32 MiB of main RAM, so a stale or garbage pointer
//! can never panic or read past the buffer.

/// EE main RAM (32 MiB) as the bus holds it (`Bus::ram`, little-endian).
#[derive(Clone, Copy)]
pub struct Ram<'a>(pub &'a [u8]);

/// The size of EE main RAM.
pub const RAM_SIZE: u32 = 32 << 20;

impl<'a> Ram<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self(bytes)
    }

    /// `addr` as an offset into RAM: plain physical addresses and the
    /// kseg0/kseg1 and uncached mirrors the game uses. `None` for null,
    /// unaligned-by-`align` or anything outside RAM.
    fn offset(&self, addr: u32, size: u32, align: u32) -> Option<usize> {
        if addr == 0 || !addr.is_multiple_of(align) {
            return None;
        }
        let phys = match addr >> 28 {
            0x0 | 0x2 | 0x3 | 0x8 | 0xa => addr & 0x0fff_ffff,
            _ => return None,
        };
        let end = phys.checked_add(size)?;
        if end > RAM_SIZE || end as usize > self.0.len() {
            return None;
        }
        Some(phys as usize)
    }

    pub fn u8(&self, addr: u32) -> Option<u8> {
        self.offset(addr, 1, 1).map(|o| self.0[o])
    }

    pub fn u32(&self, addr: u32) -> Option<u32> {
        let o = self.offset(addr, 4, 4)?;
        Some(u32::from_le_bytes(self.0[o..o + 4].try_into().unwrap()))
    }

    pub fn i32(&self, addr: u32) -> Option<i32> {
        self.u32(addr).map(|v| v as i32)
    }

    /// A finite float (NaN and infinities are `None`).
    pub fn f32(&self, addr: u32) -> Option<f32> {
        self.u32(addr).map(f32::from_bits).filter(|f| f.is_finite())
    }

    /// Three finite floats.
    pub fn vec3(&self, addr: u32) -> Option<[f32; 3]> {
        Some([self.f32(addr)?, self.f32(addr + 4)?, self.f32(addr + 8)?])
    }

    /// A pointer that points into RAM (`None` for null and garbage).
    pub fn ptr(&self, addr: u32) -> Option<u32> {
        let p = self.u32(addr)?;
        self.offset(p, 4, 4).map(|_| p)
    }

    /// A NUL-terminated ASCII string of at most `max` bytes (printable
    /// characters only; `None` when there is anything else).
    pub fn cstr(&self, addr: u32, max: usize) -> Option<String> {
        let mut s = String::new();
        for i in 0..max as u32 {
            let b = self.u8(addr + i)?;
            if b == 0 {
                return Some(s);
            }
            if !(0x20..0x7f).contains(&b) {
                return None;
            }
            s.push(b as char);
        }
        Some(s)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A small fake RAM for tests: writes at physical addresses.
    pub struct Fake(pub Vec<u8>);

    impl Fake {
        pub fn new() -> Self {
            Self(vec![0; RAM_SIZE as usize])
        }
        pub fn w32(&mut self, a: u32, v: u32) {
            self.0[a as usize..a as usize + 4].copy_from_slice(&v.to_le_bytes());
        }
        pub fn wf(&mut self, a: u32, v: f32) {
            self.w32(a, v.to_bits());
        }
        pub fn wv(&mut self, a: u32, v: [f32; 3]) {
            for (i, f) in v.iter().enumerate() {
                self.wf(a + 4 * i as u32, *f);
            }
        }
        pub fn wstr(&mut self, a: u32, s: &str) {
            for (i, b) in s.bytes().chain(std::iter::once(0)).enumerate() {
                self.0[a as usize + i] = b;
            }
        }
        pub fn ram(&self) -> Ram<'_> {
            Ram(&self.0)
        }
    }

    #[test]
    fn bounds_and_mirrors() {
        let mut f = Fake::new();
        f.w32(0x100, 0x1234_5678);
        let r = f.ram();
        assert_eq!(r.u32(0x100), Some(0x1234_5678));
        assert_eq!(r.u32(0x2000_0100), Some(0x1234_5678));
        assert_eq!(r.u32(0x8000_0100), Some(0x1234_5678));
        assert_eq!(r.u32(0), None);
        assert_eq!(r.u32(0x102), None);
        assert_eq!(r.u32(RAM_SIZE - 2), None);
        assert_eq!(r.u32(RAM_SIZE), None);
        assert_eq!(r.u32(0x7000_0000), None);
        f.wf(0x200, f32::NAN);
        assert_eq!(f.ram().f32(0x200), None);
        f.w32(0x300, 0x5000_0000);
        assert_eq!(f.ram().ptr(0x300), None);
        f.wstr(0x400, "BRA2");
        assert_eq!(f.ram().cstr(0x400, 16).as_deref(), Some("BRA2"));
    }
}
