//! CD drives on macOS, through the CD media calls of `/dev/rdiskN`
//! (`DKIOCCDREADTOC` for the table of contents and CD-Text, `DKIOCCDREAD`
//! for audio with C2 error bits or the raw subchannel), as other Mac
//! rippers do. macOS gives
//! the logged-in user access to the disc's device; the audio CD stays
//! mounted in Finder meanwhile.

use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

use super::details::SUBCHANNEL;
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
/// `_IOW('d', 99, uint16_t)`: the read speed in kB/s.
const DKIOCCDSETSPEED: libc::c_ulong = (0x8000_0000u32 | (2 << 16) | ((b'd' as u32) << 8) | 99) as libc::c_ulong;
/// `kCDTOCFormatATIP`.
const TOC_FORMAT_ATIP: u8 = 0x04;
/// `kCDTOCFormatTOC`: the full TOC, as READ TOC format 2 returns it.
const TOC_FORMAT_FULL: u8 = 0x02;
/// `kCDTOCFormatTEXT`: CD-Text, as READ TOC format 5 returns it.
const TOC_FORMAT_TEXT: u8 = 0x05;
/// `kCDSectorArea*`: which parts of each sector come back.
const SECTOR_AREA_USER: u8 = 0x10;
const SECTOR_AREA_ERROR_FLAGS: u8 = 0x02;
const SECTOR_AREA_SUBCHANNEL: u8 = 0x01;
/// Bytes of C2 error flags per sector.
const C2_BYTES: usize = 294;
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
        self.read_toc_format(TOC_FORMAT_FULL, 4 + 11 * 300)
    }

    fn read_toc_format(&self, format: u8, size: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; size];
        let mut r = ReadToc {
            format,
            format_as_time: (format == TOC_FORMAT_FULL) as u8,
            reserved0: [0; 5],
            address: 0,
            reserved1: [0; 6],
            buffer_length: buf.len() as u16,
            buffer: buf.as_mut_ptr().cast(),
        };
        // SAFETY: the buffer outlives the call and its true length is given.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), DKIOCCDREADTOC, &mut r as *mut ReadToc) };
        if rc < 0 {
            return Err(Error::msg(format!("{}: {} ({})", self.path, super::NO_DISC, std::io::Error::last_os_error())));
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
        self.read_areas(lba, SECTOR_AREA_USER, SECTOR, &mut buf[..n * SECTOR])
    }

    fn read_audio_c2(&mut self, lba: u32, buf: &mut [u8]) -> Result<Option<Vec<bool>>> {
        let n = buf.len() / SECTOR;
        let per = SECTOR + C2_BYTES;
        let mut raw = vec![0u8; n * per];
        self.read_areas(lba, SECTOR_AREA_USER | SECTOR_AREA_ERROR_FLAGS, per, &mut raw)?;
        let mut flags = Vec::with_capacity(n);
        for (i, s) in raw.chunks_exact(per).enumerate() {
            buf[i * SECTOR..(i + 1) * SECTOR].copy_from_slice(&s[..SECTOR]);
            flags.push(s[SECTOR..].iter().any(|&b| b != 0));
        }
        Ok(Some(flags))
    }

    fn read_cd_text(&mut self) -> Result<Option<Vec<u8>>> {
        // A disc without CD-Text answers with an error.
        match self.read_toc_format(TOC_FORMAT_TEXT, 4 + 18 * 2048) {
            Ok(buf) => Ok(Some(buf)),
            Err(_) => Ok(None),
        }
    }

    fn read_atip(&mut self) -> Result<Option<Vec<u8>>> {
        // Pressed discs answer with an error.
        Ok(self.read_toc_format(TOC_FORMAT_ATIP, 28).ok())
    }

    fn set_speed(&mut self, kbps: u16) -> Result<()> {
        let mut v = kbps;
        // SAFETY: `v` lives for the call; the call reads a u16.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), DKIOCCDSETSPEED, &mut v as *mut u16) };
        if rc < 0 {
            return Err(Error::msg(format!("{}: {}", self.path, std::io::Error::last_os_error())));
        }
        Ok(())
    }

    fn read_subchannel(&mut self, lba: u32) -> Result<[u8; SUBCHANNEL]> {
        let per = SECTOR + SUBCHANNEL;
        let mut raw = vec![0u8; per];
        self.read_areas(lba, SECTOR_AREA_USER | SECTOR_AREA_SUBCHANNEL, per, &mut raw)?;
        let mut sub = [0u8; SUBCHANNEL];
        sub.copy_from_slice(&raw[SECTOR..]);
        Ok(sub)
    }
}

impl MacDrive {
    /// Reads `buf.len() / per` sectors from `lba`, the parts `area` names
    /// (`per` bytes of them per sector).
    fn read_areas(&self, lba: u32, area: u8, per: usize, buf: &mut [u8]) -> Result<()> {
        let mut r = ReadCd {
            // A byte offset in units of the chosen areas' size per sector.
            offset: lba as u64 * per as u64,
            sector_area: area,
            sector_type: SECTOR_TYPE_CDDA,
            reserved0: [0; 10],
            buffer_length: buf.len() as u32,
            buffer: buf.as_mut_ptr().cast(),
        };
        // SAFETY: the buffer outlives the call and its true length is given.
        let rc = unsafe { libc::ioctl(self.file.as_raw_fd(), DKIOCCDREAD, &mut r as *mut ReadCd) };
        if rc < 0 {
            return Err(Error::msg(format!("{}: {}", self.path, std::io::Error::last_os_error())));
        }
        Ok(())
    }
}

/// The drive's vendor and model from `drutil info` (one drive assumed),
/// run by its full path so no other program named `drutil` is picked up.
fn drive_name() -> String {
    let out = std::process::Command::new("/usr/bin/drutil").arg("info").output();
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
