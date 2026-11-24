//! Checking a disc image before the game gets it: ISO 9660 parsing and the
//! SSX 3 (USA) check.
//!
//! The launcher runs [`validate`] on the image the user picked (through the
//! JNI bridge, on a background thread) and shows [`Report::message`]:
//!
//! 1. **Size**: at least the 16 system sectors and the volume descriptor,
//!    and not shorter than the volume says it is (a truncated copy).
//! 2. **ISO 9660**: a primary volume descriptor (`CD001`) at sector 16. A raw
//!    2352-byte-sector image (BIN/CUE) is recognised and named as such.
//! 3. **The game**: `SYSTEM.CNF` names the boot executable; the image must
//!    hold `SLUS_207.72` (SSX 3, USA), whose SHA-256 must be
//!    [`EXECUTABLE_SHA256`] (the executable the recompilation was made
//!    from). Another region's executable, or a different one, is a clear
//!    "not supported" rather than a crash later.
//!
//! The reads go through [`ReadAt`], so the same code checks a file, a
//! picked document's descriptor, or an in-memory image in the tests.

use std::io;

use crate::sha256::{hex, Sha256};

/// Bytes per sector of an ISO 9660 image.
pub const SECTOR: u64 = 2048;
/// The game's executable (the root directory of the USA disc).
pub const EXECUTABLE: &str = "SLUS_207.72";
/// SHA-256 of `SLUS_207.72` on the SSX 3 (USA) disc.
pub const EXECUTABLE_SHA256: &str =
    "1b49d05ca2793922180851b9e1ce9ae2291d61a7863565ac4e71f12e967af7bc";

/// Directories larger than this are not read (a corrupt record).
const MAX_DIR: u32 = 4 << 20;
/// Files larger than this are not hashed (the executable is ~4 MB).
const MAX_EXE: u32 = 64 << 20;

/// Random access to an image.
#[allow(clippy::len_without_is_empty)]
pub trait ReadAt {
    /// The image's size in bytes.
    fn len(&self) -> u64;
    /// Fill `buf` from byte `off` (an error if the image ends first).
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()>;
}

impl ReadAt for &[u8] {
    fn len(&self) -> u64 {
        <[u8]>::len(self) as u64
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let end = off
            .checked_add(buf.len() as u64)
            .filter(|&e| e <= <[u8]>::len(self) as u64)
            .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
        buf.copy_from_slice(&self[off as usize..end as usize]);
        Ok(())
    }
}

/// A directory record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The name without its `;1` version.
    pub name: String,
    pub sector: u32,
    pub size: u32,
    pub dir: bool,
}

/// The primary volume descriptor's useful parts.
#[derive(Debug, Clone)]
pub struct Volume {
    pub id: String,
    /// The volume's size in sectors.
    pub sectors: u32,
    pub root: Entry,
}

fn u32_le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

fn read_vec(r: &mut dyn ReadAt, off: u64, n: usize) -> io::Result<Vec<u8>> {
    let mut v = vec![0; n];
    r.read_at(off, &mut v)?;
    Ok(v)
}

/// Parse one directory record at the start of `r` (None: malformed).
fn record(r: &[u8]) -> Option<Entry> {
    let len = *r.first()? as usize;
    if len < 34 || len > r.len() {
        return None;
    }
    let nlen = r[32] as usize;
    let raw = r.get(33..33 + nlen)?;
    let name = String::from_utf8_lossy(raw);
    let name = name.split(';').next().unwrap_or("").to_string();
    Some(Entry {
        name,
        sector: u32_le(r, 2),
        size: u32_le(r, 10),
        dir: r[25] & 2 != 0,
    })
}

/// The primary volume descriptor (sector 16).
pub fn volume(r: &mut dyn ReadAt) -> io::Result<Option<Volume>> {
    if r.len() < 17 * SECTOR {
        return Ok(None);
    }
    let pvd = read_vec(r, 16 * SECTOR, SECTOR as usize)?;
    if pvd[0] != 1 || &pvd[1..6] != b"CD001" {
        return Ok(None);
    }
    let Some(root) = record(&pvd[156..190]) else {
        return Ok(None);
    };
    Ok(Some(Volume {
        id: String::from_utf8_lossy(&pvd[40..72]).trim().to_string(),
        sectors: u32_le(&pvd, 80),
        root,
    }))
}

/// A directory's entries (without `.` and `..`).
pub fn list(r: &mut dyn ReadAt, dir: &Entry) -> io::Result<Vec<Entry>> {
    let size = dir.size.min(MAX_DIR);
    let data = read_vec(
        r,
        dir.sector as u64 * SECTOR,
        (size as u64).div_ceil(SECTOR) as usize * SECTOR as usize,
    )?;
    let mut out = Vec::new();
    let mut off = 0usize;
    while off < size as usize {
        let len = data[off] as usize;
        if len == 0 {
            // Records never straddle sectors: padding to the next one.
            off = (off / SECTOR as usize + 1) * SECTOR as usize;
            continue;
        }
        let Some(e) = record(&data[off..]) else { break };
        let special = data[off + 32] == 1 && matches!(data[off + 33], 0 | 1);
        if !special {
            out.push(e);
        }
        off += len;
    }
    Ok(out)
}

/// Find `path` (`/`- or `\`-separated, any case) from the root.
pub fn find(r: &mut dyn ReadAt, vol: &Volume, path: &str) -> io::Result<Option<Entry>> {
    let mut cur = vol.root.clone();
    for part in path.split(['/', '\\']).filter(|p| !p.is_empty()) {
        if !cur.dir {
            return Ok(None);
        }
        let want = part.split(';').next().unwrap_or("").to_ascii_uppercase();
        match list(r, &cur)?
            .into_iter()
            .find(|e| e.name.eq_ignore_ascii_case(&want))
        {
            Some(e) => cur = e,
            None => return Ok(None),
        }
    }
    Ok(Some(cur))
}

/// A file's bytes (at most `max`).
pub fn read_file(r: &mut dyn ReadAt, e: &Entry, max: u32) -> io::Result<Vec<u8>> {
    read_vec(r, e.sector as u64 * SECTOR, e.size.min(max) as usize)
}

/// SHA-256 of a file, read in 256 KiB pieces.
pub fn sha256_file(r: &mut dyn ReadAt, e: &Entry) -> io::Result<[u8; 32]> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 << 10];
    let mut done = 0u64;
    let size = e.size as u64;
    while done < size {
        let n = (size - done).min(buf.len() as u64) as usize;
        r.read_at(e.sector as u64 * SECTOR + done, &mut buf[..n])?;
        h.update(&buf[..n]);
        done += n as u64;
    }
    Ok(h.finish())
}

/// The boot executable `SYSTEM.CNF` names (`BOOT2 = cdrom0:\SLUS_207.72;1`
/// → `SLUS_207.72`).
pub fn boot_executable(system_cnf: &str) -> Option<String> {
    system_cnf.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if !k.trim().eq_ignore_ascii_case("BOOT2") {
            return None;
        }
        let v = v.trim();
        let v = v.split_once(':').map_or(v, |(_, p)| p);
        let name = v.rsplit(['\\', '/']).next()?.split(';').next()?.trim();
        (!name.is_empty()).then(|| name.to_ascii_uppercase())
    })
}

/// Where a PS2 serial's prefix comes from.
pub fn region_of(executable: &str) -> &'static str {
    match executable
        .get(..4)
        .map(|p| p.to_ascii_uppercase())
        .as_deref()
    {
        Some("SLUS" | "SCUS") => "USA",
        Some("SLES" | "SCES" | "SCED") => "Europe (PAL)",
        Some("SLPM" | "SLPS" | "SCPS" | "SCAJ") => "Japan / Asia",
        Some("SLKA" | "SCKA") => "Korea",
        _ => "unknown region",
    }
}

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// SSX 3 (USA), the executable as expected.
    Ok,
    /// Reading the image failed.
    Unreadable(String),
    /// Smaller than an ISO 9660 volume can be.
    TooSmall,
    /// A raw 2352-byte-sector image (BIN/CUE), not an ISO.
    RawSectors,
    /// No ISO 9660 primary volume descriptor.
    NotIso,
    /// Shorter than its volume (`need` bytes).
    Truncated { need: u64 },
    /// No `SLUS_207.72`, and another boot executable (another region or game).
    OtherGame { executable: String },
    /// No `SLUS_207.72` and no recognisable `SYSTEM.CNF`.
    NotPs2,
    /// `SLUS_207.72` is there but differs (a bad dump, a modified disc).
    BadExecutable { sha256: String },
}

/// The outcome of [`validate`].
#[derive(Debug, Clone)]
pub struct Report {
    pub size: u64,
    pub volume_id: Option<String>,
    pub boot: Option<String>,
    pub sha256: Option<String>,
    pub verdict: Verdict,
}

impl Report {
    pub fn ok(&self) -> bool {
        self.verdict == Verdict::Ok
    }

    /// A short code for the verdict (the launcher's switch).
    pub fn code(&self) -> &'static str {
        match self.verdict {
            Verdict::Ok => "ok",
            Verdict::Unreadable(_) => "unreadable",
            Verdict::TooSmall => "too_small",
            Verdict::RawSectors => "raw_sectors",
            Verdict::NotIso => "not_iso",
            Verdict::Truncated { .. } => "truncated",
            Verdict::OtherGame { .. } => "other_game",
            Verdict::NotPs2 => "not_ps2",
            Verdict::BadExecutable { .. } => "bad_executable",
        }
    }

    /// What to tell the user.
    pub fn message(&self) -> String {
        let gb = |b: u64| format!("{:.2} GB", b as f64 / 1e9);
        match &self.verdict {
            Verdict::Ok => format!("SSX 3 (USA) disc image, {}: verified.", gb(self.size)),
            Verdict::Unreadable(e) => format!("The file could not be read: {e}."),
            Verdict::TooSmall => format!(
                "This is not a disc image: the file is only {} bytes.",
                self.size
            ),
            Verdict::RawSectors => {
                "This is a raw BIN/CUE image (2352-byte sectors). Convert it to \
                 an ISO (2048-byte sectors) first, for example with your dumping tool."
                    .into()
            }
            Verdict::NotIso => "This is not an ISO 9660 disc image (no volume descriptor at \
                 sector 16). Pick the .iso of your SSX 3 (USA) disc."
                .into(),
            Verdict::Truncated { need } => format!(
                "The image is incomplete: {} of {} ({}%). Copy or dump it again.",
                gb(self.size),
                gb(*need),
                self.size * 100 / (*need).max(1)
            ),
            Verdict::OtherGame { executable }
                if executable.starts_with("SL") || executable.starts_with("SC") =>
            {
                format!(
                    "This disc boots {executable} ({}). Only SSX 3 for the USA \
                     (SLUS-20772) is supported: the game code was translated from that \
                     version.",
                    region_of(executable)
                )
            }
            Verdict::OtherGame { executable } => {
                format!("This disc boots {executable}, not SSX 3 (USA) ({EXECUTABLE}).")
            }
            Verdict::NotPs2 => format!(
                "This disc image has no {EXECUTABLE} and no PS2 boot file: it is not \
                 SSX 3 (USA)."
            ),
            Verdict::BadExecutable { .. } => format!(
                "This looks like SSX 3 (USA), but its {EXECUTABLE} differs from the \
                 original (a bad dump or a modified disc). Dump the disc again."
            ),
        }
    }

    /// `key=value` lines (the JNI bridge's answer to the launcher; the
    /// settings file's format).
    pub fn to_text(&self) -> String {
        let mut s = format!(
            "code={}\nok={}\nsize={}\n",
            self.code(),
            self.ok() as u8,
            self.size
        );
        if let Some(v) = &self.volume_id {
            s += &format!("volume={v}\n");
        }
        if let Some(v) = &self.boot {
            s += &format!("boot={v}\n");
        }
        if let Some(v) = &self.sha256 {
            s += &format!("sha256={v}\n");
        }
        s += &format!("message={}\n", self.message().replace('\n', " "));
        s
    }
}

/// Check an image (see the module docs).
pub fn validate(r: &mut dyn ReadAt) -> Report {
    validate_against(r, EXECUTABLE_SHA256)
}

/// [`validate`] with another expected SHA-256 of the executable (tests).
pub fn validate_against(r: &mut dyn ReadAt, expected_sha256: &str) -> Report {
    let mut report = Report {
        size: r.len(),
        volume_id: None,
        boot: None,
        sha256: None,
        verdict: Verdict::Ok,
    };
    report.verdict = match check(r, &mut report, expected_sha256) {
        Ok(v) => v,
        Err(e) => Verdict::Unreadable(e.to_string()),
    };
    report
}

fn check(r: &mut dyn ReadAt, report: &mut Report, expected: &str) -> io::Result<Verdict> {
    let size = r.len();
    if size < 17 * SECTOR {
        return Ok(Verdict::TooSmall);
    }
    let Some(vol) = volume(r)? else {
        // Raw sectors: 16-byte sync + header, then the user data; the PVD of
        // sector 16 starts at 16 * 2352 + 24 (mode 2 form 1) or + 16 (mode 1).
        for at in [16 * 2352 + 24, 16 * 2352 + 16] {
            if size >= at + 6 && read_vec(r, at, 6)? == b"\x01CD001" {
                return Ok(Verdict::RawSectors);
            }
        }
        return Ok(Verdict::NotIso);
    };
    report.volume_id = Some(vol.id.clone());
    let need = vol.sectors as u64 * SECTOR;
    if size < need {
        return Ok(Verdict::Truncated { need });
    }
    if let Some(cnf) = find(r, &vol, "SYSTEM.CNF")? {
        let text = read_file(r, &cnf, 4096)?;
        report.boot = boot_executable(&String::from_utf8_lossy(&text));
    }
    let exe = find(r, &vol, EXECUTABLE)?.filter(|e| !e.dir);
    let Some(exe) = exe else {
        return Ok(match report.boot.clone() {
            Some(executable) => Verdict::OtherGame { executable },
            None => Verdict::NotPs2,
        });
    };
    if exe.size > MAX_EXE || exe.sector as u64 * SECTOR + exe.size as u64 > size {
        return Ok(Verdict::BadExecutable {
            sha256: String::new(),
        });
    }
    let sha = hex(&sha256_file(r, &exe)?);
    report.sha256 = Some(sha.clone());
    Ok(if sha.eq_ignore_ascii_case(expected) {
        Verdict::Ok
    } else {
        Verdict::BadExecutable { sha256: sha }
    })
}

/// Build small ISO 9660 images (tests here and in [`crate::iso_source`]).
#[cfg(test)]
pub mod testing {
    use super::SECTOR;

    const S: usize = SECTOR as usize;

    fn rec(name: &[u8], sector: u32, size: u32, dir: bool) -> Vec<u8> {
        let mut len = 33 + name.len();
        len += len & 1;
        let mut r = vec![0u8; len];
        r[0] = len as u8;
        r[2..6].copy_from_slice(&sector.to_le_bytes());
        r[6..10].copy_from_slice(&sector.to_be_bytes());
        r[10..14].copy_from_slice(&size.to_le_bytes());
        r[14..18].copy_from_slice(&size.to_be_bytes());
        r[25] = if dir { 2 } else { 0 };
        r[32] = name.len() as u8;
        r[33..33 + name.len()].copy_from_slice(name);
        r
    }

    /// An image with `files` (name, contents) in the root directory and one
    /// subdirectory `DATA` holding `README.TXT`.
    pub fn image(files: &[(&str, &[u8])]) -> Vec<u8> {
        let root_sector = 18u32;
        let data_sector = 19u32;
        let mut next = 20u32;
        let mut placed = Vec::new();
        for (name, body) in files {
            placed.push((format!("{name};1"), next, body.to_vec()));
            next += (body.len() as u32).div_ceil(SECTOR as u32).max(1);
        }
        let readme_sector = next;
        next += 1;
        let total = next as usize;
        let mut img = vec![0u8; total * S];
        // PVD.
        let pvd = &mut img[16 * S..17 * S];
        pvd[0] = 1;
        pvd[1..6].copy_from_slice(b"CD001");
        pvd[6] = 1;
        pvd[40..72].copy_from_slice(&[b' '; 32]);
        pvd[40..44].copy_from_slice(b"SSX3");
        pvd[80..84].copy_from_slice(&(total as u32).to_le_bytes());
        let root = rec(&[0], root_sector, S as u32, true);
        pvd[156..156 + root.len()].copy_from_slice(&root);
        // Terminator.
        img[17 * S] = 255;
        img[17 * S + 1..17 * S + 6].copy_from_slice(b"CD001");
        // Root directory: ".", "..", DATA, the files.
        let mut dir = Vec::new();
        dir.extend(rec(&[0], root_sector, S as u32, true));
        dir.extend(rec(&[1], root_sector, S as u32, true));
        dir.extend(rec(b"DATA", data_sector, S as u32, true));
        for (name, sector, body) in &placed {
            dir.extend(rec(name.as_bytes(), *sector, body.len() as u32, false));
        }
        img[root_sector as usize * S..][..dir.len()].copy_from_slice(&dir);
        let mut sub = Vec::new();
        sub.extend(rec(&[0], data_sector, S as u32, true));
        sub.extend(rec(&[1], root_sector, S as u32, true));
        sub.extend(rec(b"README.TXT;1", readme_sector, 5, false));
        img[data_sector as usize * S..][..sub.len()].copy_from_slice(&sub);
        img[readme_sector as usize * S..][..5].copy_from_slice(b"hello");
        for (_, sector, body) in &placed {
            img[*sector as usize * S..][..body.len()].copy_from_slice(body);
        }
        img
    }
}

#[cfg(test)]
mod tests {
    use super::testing::image;
    use super::*;

    fn run(img: &[u8]) -> Report {
        let mut r: &[u8] = img;
        validate(&mut r)
    }

    #[test]
    fn finds_files_and_directories() {
        let img = image(&[(
            "SYSTEM.CNF",
            b"BOOT2 = cdrom0:\\SLUS_207.72;1\r\nVER = 1.00\r\n",
        )]);
        let mut r: &[u8] = &img;
        let vol = volume(&mut r).unwrap().unwrap();
        assert_eq!(vol.id, "SSX3");
        let names: Vec<_> = list(&mut r, &vol.root)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, ["DATA", "SYSTEM.CNF"]);
        let readme = find(&mut r, &vol, "/data/readme.txt;1").unwrap().unwrap();
        assert_eq!(read_file(&mut r, &readme, 100).unwrap(), b"hello");
        assert!(find(&mut r, &vol, "DATA\\NOPE.BIN").unwrap().is_none());
        assert!(find(&mut r, &vol, "SYSTEM.CNF/X").unwrap().is_none());
    }

    #[test]
    fn boot_line() {
        assert_eq!(
            boot_executable("BOOT2 = cdrom0:\\SLUS_207.72;1\nVER = 1.00").as_deref(),
            Some("SLUS_207.72")
        );
        assert_eq!(
            boot_executable("boot2=cdrom0:\\sles_517.04;1").as_deref(),
            Some("SLES_517.04")
        );
        assert_eq!(boot_executable("BOOT = cdrom:\\X.ELF"), None);
        assert_eq!(region_of("SLES_517.04"), "Europe (PAL)");
    }

    #[test]
    fn verdicts() {
        // The executable's hash differs (we cannot ship the real one).
        let img = image(&[
            ("SLUS_207.72", b"not the game"),
            ("SYSTEM.CNF", b"BOOT2 = cdrom0:\\SLUS_207.72;1\n"),
        ]);
        let r = run(&img);
        assert_eq!(r.code(), "bad_executable");
        assert_eq!(r.boot.as_deref(), Some("SLUS_207.72"));
        let mut h = Sha256::new();
        h.update(b"not the game");
        assert_eq!(r.sha256.as_deref(), Some(hex(&h.finish()).as_str()));
        assert!(r.to_text().contains("code=bad_executable\nok=0\n"));

        // Another region.
        let r = run(&image(&[(
            "SYSTEM.CNF",
            b"BOOT2 = cdrom0:\\SLES_517.04;1\n",
        )]));
        assert_eq!(
            r.verdict,
            Verdict::OtherGame {
                executable: "SLES_517.04".into()
            }
        );
        assert!(r.message().contains("Europe"), "{}", r.message());

        // Not a PS2 disc.
        assert_eq!(run(&image(&[])).verdict, Verdict::NotPs2);

        // Truncated: the volume says more sectors than there are.
        let img = image(&[("SLUS_207.72", b"x")]);
        let r = run(&img[..img.len() - 2048]);
        assert_eq!(
            r.verdict,
            Verdict::Truncated {
                need: img.len() as u64
            }
        );

        // No descriptor.
        let mut img = image(&[]);
        img[16 * 2048 + 1] = b'X';
        assert_eq!(run(&img).verdict, Verdict::NotIso);
        assert_eq!(run(&[0u8; 100]).verdict, Verdict::TooSmall);

        // Raw 2352-byte sectors.
        let mut raw = vec![0u8; 20 * 2352];
        raw[16 * 2352 + 24..16 * 2352 + 30].copy_from_slice(b"\x01CD001");
        assert_eq!(run(&raw).verdict, Verdict::RawSectors);
    }

    #[test]
    fn matching_executable_passes() {
        // The real executable is game material; check the Ok path with a
        // stand-in and its own hash.
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let img = image(&[
            ("SLUS_207.72", b"abc"),
            ("SYSTEM.CNF", b"BOOT2 = cdrom0:\\SLUS_207.72;1\n"),
        ]);
        let mut r: &[u8] = &img;
        let report = validate_against(&mut r, abc);
        assert!(report.ok(), "{report:?}");
        assert_eq!(report.sha256.as_deref(), Some(abc));
        assert!(report.message().contains("verified"));
        assert!(report.to_text().starts_with("code=ok\nok=1\n"));
        // The real constant rejects it.
        assert!(!run(&img).ok());
    }

    #[test]
    fn garbage_never_panics() {
        let mut img = image(&[
            ("SLUS_207.72", b"abc"),
            ("SYSTEM.CNF", b"BOOT2=cdrom0:\\SLUS_207.72;1"),
        ]);
        // Corrupt the root directory's records in many ways.
        for i in 0..200usize {
            let at = 18 * 2048 + (i * 37) % 300;
            img[at] = (i * 91) as u8;
            let _ = run(&img);
        }
        // A root record pointing far outside the image.
        let mut img = image(&[]);
        img[16 * 2048 + 156 + 2..16 * 2048 + 156 + 6].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(run(&img).code(), "unreadable");
    }
}
