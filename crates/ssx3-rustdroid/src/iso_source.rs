//! The disc image as an open file descriptor: playing a picked document in
//! place.
//!
//! When the user picks the image with the system file picker, the app gets a
//! `content://` URI, not a path. `SsxActivity` opens it
//! (`ContentResolver.openFileDescriptor(uri, "r").detachFd()`) and hands the
//! descriptor to Rust before the engine starts ([`crate::bridge`]). The
//! engine reads the disc through `ssx3_core::iso::set_opener`: a factory it
//! calls for every open, each call returning a new `Source` over the same
//! image. All of them share one [`SharedImage`] (an `Arc<File>`) and read
//! with positioned reads (`pread`), so they never disturb each other's file
//! offset and can be used from any thread.
//!
//! A descriptor that cannot be positioned (a pipe from a streaming provider)
//! or whose size is unknown is refused ([`SharedImage::from_file`]); the
//! game then falls back to a disc image file (a copy in the app's storage,
//! the development paths).

use std::fs::File;
use std::io;
use std::sync::Arc;

use crate::iso9660::{ReadAt, SECTOR};

/// One open image, shared by every reader.
#[allow(clippy::len_without_is_empty)]
#[derive(Debug, Clone)]
pub struct SharedImage {
    file: Arc<File>,
    len: u64,
}

impl SharedImage {
    /// Check that `file` is a usable disc image: a known, non-zero size (by
    /// `fstat`, else by seeking to the end), positioned reads work, and an
    /// ISO 9660 volume descriptor is at sector 16.
    pub fn from_file(file: File) -> io::Result<Self> {
        let img = Self::open_raw(file)?;
        if img.len < 17 * SECTOR {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("not a disc image ({} bytes)", img.len),
            ));
        }
        let mut pvd = [0u8; 6];
        img.read_exact_at(16 * SECTOR, &mut pvd)?;
        if &pvd != b"\x01CD001" {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "no ISO 9660 volume descriptor",
            ));
        }
        Ok(img)
    }

    /// Any file with a known size that positioned reads work on (no check of
    /// what it holds: [`crate::iso9660::validate`] says that).
    pub fn open_raw(file: File) -> io::Result<Self> {
        let len = match file.metadata() {
            Ok(m) if m.is_file() && m.len() > 0 => m.len(),
            _ => {
                use std::io::Seek;
                let mut f = &file;
                let end = f.seek(io::SeekFrom::End(0))?;
                f.seek(io::SeekFrom::Start(0))?;
                end
            }
        };
        let img = Self {
            file: Arc::new(file),
            len,
        };
        // A pipe has no size and cannot be read at an offset.
        let mut probe = [0u8; 1];
        if len > 0 {
            img.read_exact_at(len / 2, &mut probe)?;
        }
        Ok(img)
    }

    /// From a raw descriptor this takes ownership of (closed when the last
    /// reader is dropped, or at once on error).
    #[cfg(unix)]
    pub fn from_fd(fd: std::os::fd::RawFd) -> io::Result<Self> {
        use std::os::fd::FromRawFd;
        if fd < 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        // SAFETY: the caller hands over an open descriptor it no longer uses.
        Self::from_file(unsafe { File::from_raw_fd(fd) })
    }

    pub fn len(&self) -> u64 {
        self.len
    }

    /// A new reader over the image (what the engine's opener returns).
    pub fn reader(&self) -> ImageReader {
        ImageReader(self.clone())
    }

    /// Positioned read of exactly `buf.len()` bytes at `off`.
    pub fn read_exact_at(&self, mut off: u64, mut buf: &mut [u8]) -> io::Result<()> {
        if off.saturating_add(buf.len() as u64) > self.len {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!("read past the end of the image ({off} + {})", buf.len()),
            ));
        }
        while !buf.is_empty() {
            match pread(&self.file, buf, off) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof)),
                Ok(n) => {
                    buf = &mut buf[n..];
                    off += n as u64;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
fn pread(f: &File, buf: &mut [u8], off: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, buf, off)
}

/// Windows (host tests only): `seek_read` moves the file offset, which no
/// reader here relies on.
#[cfg(windows)]
fn pread(f: &File, buf: &mut [u8], off: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, buf, off)
}

/// One reader (the engine's `Source`).
#[derive(Debug, Clone)]
pub struct ImageReader(SharedImage);

impl ReadAt for ImageReader {
    fn len(&self) -> u64 {
        self.0.len
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        self.0.read_exact_at(off, buf)
    }
}

#[cfg(target_os = "android")]
impl ssx3_engine::ssx3_core::iso::Source for ImageReader {
    fn len(&self) -> u64 {
        self.0.len
    }
    fn read_at(&mut self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        self.0.read_exact_at(off, buf)
    }
}

/// Make the engine read the disc from `image` (before `Engine::boot`; once
/// per process).
#[cfg(target_os = "android")]
pub fn install(image: SharedImage) {
    ssx3_engine::ssx3_core::iso::set_opener(Box::new(move || {
        Ok(Box::new(image.reader()) as Box<dyn ssx3_engine::ssx3_core::iso::Source>)
    }));
}

/// Make the engine read the disc from the pack at `path` (before
/// `Engine::boot`; once per process). False when there is no usable pack.
#[cfg(target_os = "android")]
pub fn install_pack(path: &std::path::Path) -> bool {
    use ssx3_engine::ssx3_core::{iso, pack::Pack};
    if Pack::open_at(path, 0).is_err() {
        return false;
    }
    let path = path.to_path_buf();
    iso::set_opener(Box::new(move || {
        Ok(Box::new(Pack::open_at(&path, 0)?) as Box<dyn iso::Source>)
    }));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iso9660::{self, testing::image};
    use std::io::Write;

    fn temp_file(name: &str, data: &[u8]) -> (std::path::PathBuf, File) {
        let dir = std::env::temp_dir().join(format!("ssx3-rustdroid-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        File::create(&p).unwrap().write_all(data).unwrap();
        let f = File::open(&p).unwrap();
        (p, f)
    }

    #[test]
    fn readers_share_one_file() {
        let img = image(&[
            ("SLUS_207.72", b"executable"),
            ("SYSTEM.CNF", b"BOOT2 = cdrom0:\\SLUS_207.72;1\n"),
        ]);
        let (path, f) = temp_file("disc.iso", &img);
        let shared = SharedImage::from_file(f).unwrap();
        assert_eq!(shared.len(), img.len() as u64);
        // Many readers (the opener is called more than once), interleaved
        // reads at different offsets, and from other threads.
        let mut a = shared.reader();
        let mut b = shared.reader();
        let mut buf_a = [0u8; 5];
        let mut buf_b = [0u8; 6];
        a.read_at(16 * 2048 + 1, &mut buf_a).unwrap();
        b.read_at(0, &mut buf_b).unwrap();
        assert_eq!(&buf_a, b"CD001");
        assert_eq!(buf_b, [0u8; 6]);
        let threads: Vec<_> = (0..4)
            .map(|i| {
                let mut r = shared.reader();
                let want = img.clone();
                std::thread::spawn(move || {
                    for k in 0..50u64 {
                        let off = (k * 4099 + i * 977) % (want.len() as u64 - 3000);
                        let mut buf = vec![0u8; 3000];
                        r.read_at(off, &mut buf).unwrap();
                        assert_eq!(&buf[..], &want[off as usize..off as usize + 3000]);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        // The whole check runs over it.
        let report = iso9660::validate(&mut shared.reader());
        assert_eq!(report.code(), "bad_executable");
        assert_eq!(report.boot.as_deref(), Some("SLUS_207.72"));
        // Reading past the end is an error, not a short read.
        let mut buf = [0u8; 16];
        assert!(a.read_at(img.len() as u64 - 8, &mut buf).is_err());
        drop((a, b, shared));
        let _ = std::fs::remove_file(path);
    }

    /// Your own disc, when `SSX3_ISO` names it:
    /// `SSX3_ISO=... cargo test -p ssx3-rustdroid -- --ignored real_disc`.
    #[test]
    #[ignore = "needs the SSX 3 (USA) disc image (SSX3_ISO)"]
    fn real_disc() {
        let Some(path) = std::env::var_os("SSX3_ISO") else {
            eprintln!("SSX3_ISO unset: skipped");
            return;
        };
        let img = SharedImage::from_file(File::open(path).unwrap()).unwrap();
        let t = std::time::Instant::now();
        let report = iso9660::validate(&mut img.reader());
        eprintln!("{}({:?})", report.to_text(), t.elapsed());
        assert!(report.ok(), "{report:?}");
    }

    #[test]
    fn refuses_what_is_not_a_disc() {
        let (p1, f) = temp_file("small.bin", b"tiny");
        assert!(SharedImage::from_file(f).is_err());
        let (p2, f) = temp_file("zeros.bin", &vec![0u8; 20 * 2048]);
        let e = SharedImage::from_file(f).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidData);
        let _ = std::fs::remove_file(p1);
        let _ = std::fs::remove_file(p2);
    }
}
