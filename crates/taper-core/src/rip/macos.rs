//! CD drives on macOS, through the CD media calls of `/dev/rdiskN`
//! (`DKIOCCDREADTOC`, `DKIOCCDREAD`), as other Mac rippers do. macOS gives
//! the logged-in user access to the disc's device; the audio CD stays
//! mounted in Finder meanwhile.

use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

use super::{parse_full_toc, Drive, DriveInfo, DriveToc, SECTOR};
use crate::error::{Error, Result};

/// `dk_cd_read_toc_t` from `<IOKit/storage/IOCDMediaBSDClient.h>`.
#[repr(C)]
struct ReadToc {
    format: u8,
    format_as_time: u8,
    reserved0: [u8; 5],
    address: u8,
    reserved1: [u8; 6],
    buffer_length: u16,
    buffer: *mut libc::c_void,
}

/// `dk_cd_read_t`.
#[repr(C)]
struct ReadCd {
    offset: u64,
    sector_area: u8,
    sector_type: u8,
    reserved0: [u8; 10],
    buffer_length: u32,
    buffer: *mut libc::c_void,
}

/// `_IOWR('d', n, T)`.
const fn iowr(n: u32, size: usize) -> libc::c_ulong {
    (0xC000_0000u32 | ((size as u32 & 0x1FFF) << 16) | ((b'd' as u32) << 8) | n) as libc::c_ulong
}
const DKIOCCDREAD: libc::c_ulong = iowr(96, std::mem::size_of::<ReadCd>());
const DKIOCCDREADTOC: libc::c_ulong = iowr(100, std::mem::size_of::<ReadToc>());
/// `kCDTOCFormatTOC`: the full TOC, as READ TOC format 2 returns it.
const TOC_FORMAT_FULL: u8 = 0x02;
const SECTOR_AREA_USER: u8 = 0x10;
const SECTOR_TYPE_CDDA: u8 = 0x01;

pub struct MacDrive {
    file: File,
    path: String,
    name: String,
}

impl MacDrive {
    pub fn open(path: &str) -> Result<MacDrive> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK)
            .open(path)
            .map_err(|e| Error::msg(format!("{path}: {e}")))?;
        Ok(MacDrive { file, path: path.to_string(), name: drive_name() })
    }

    fn toc_bytes(&self) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; 4 + 11 * 300];
        let mut r = ReadToc {
            format: TOC_FORMAT_FULL,
            format_as_time: 1,
            reserved0: [0; 5],
            address: 0,
            reserved1: [0; 6],
            buffer_length: buf.len() as u16,
            buffer: buf.as_mut_ptr().cast(),
        };
        // SAFETY: the buffer outlives the call and its true length is given.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), DKIOCCDREADTOC, &mut r as *mut ReadToc) };
        if rc < 0 {
            return Err(Error::msg(format!("{}: no audio CD ({})", self.path, std::io::Error::last_os_error())));
        }
        Ok(buf)
    }
}

impl Drive for MacDrive {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn read_toc(&mut self) -> Result<DriveToc> {
        parse_full_toc(&self.toc_bytes()?)
    }

    fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
        let n = buf.len() / SECTOR;
        let mut r = ReadCd {
            // A byte offset in units of the chosen area's sector size.
            offset: lba as u64 * SECTOR as u64,
            sector_area: SECTOR_AREA_USER,
            sector_type: SECTOR_TYPE_CDDA,
            reserved0: [0; 10],
            buffer_length: (n * SECTOR) as u32,
            buffer: buf.as_mut_ptr().cast(),
        };
        // SAFETY: as above.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), DKIOCCDREAD, &mut r as *mut ReadCd) };
        if rc < 0 {
            return Err(Error::msg(format!("{}: {}", self.path, std::io::Error::last_os_error())));
        }
        Ok(())
    }
}

/// The drive's vendor and model from `drutil info` (one drive assumed).
fn drive_name() -> String {
    let out = std::process::Command::new("drutil").arg("info").output();
    let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    // "  Vendor   Product           Rev \n  PIONEER  BD-RW   BDR-XD07  1.00"
    let mut lines = text.lines().skip_while(|l| !l.contains("Vendor"));
    lines.next();
    lines.next().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_else(|| "CD drive".into())
}

/// Disks with an audio CD in them: the ones that answer the TOC call.
pub fn drives() -> Vec<DriveInfo> {
    let mut out = Vec::new();
    for i in 1..32 {
        let path = format!("/dev/rdisk{i}");
        if !std::path::Path::new(&path).exists() {
            continue;
        }
        if let Ok(d) = MacDrive::open(&path) {
            if d.toc_bytes().is_ok() {
                out.push(DriveInfo { path, name: d.name.clone() });
            }
        }
    }
    out
}
