//! CD drives on Windows, through the CD-ROM class driver's own calls
//! (`IOCTL_CDROM_READ_TOC_EX` for the table of contents and CD-Text,
//! `IOCTL_CDROM_RAW_READ` for audio, with C2 error bits or the raw
//! subchannel) on `\\.\D:`. These
//! work for any user, without administrator rights.

use std::ffi::c_void;

use super::details::SUBCHANNEL;
use super::{parse_full_toc, Drive, DriveInfo, DriveToc, SECTOR};
use crate::error::{Error, Result};

type Handle = *mut c_void;
const INVALID_HANDLE: Handle = -1isize as Handle;
const GENERIC_READ: u32 = 0x8000_0000;
const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const DRIVE_CDROM: u32 = 5;
const IOCTL_CDROM_READ_TOC_EX: u32 = 0x0002_4054;
const IOCTL_CDROM_RAW_READ: u32 = 0x0002_403E;
const IOCTL_CDROM_SET_SPEED: u32 = 0x0002_4060;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
/// `TRACK_MODE_TYPE`: `CDDA` (audio only), `RawWithC2` (audio, then 294
/// bytes of C2 error bits and 2 more), `RawWithSubCode` (audio, then 96
/// bytes of raw P-W subchannel).
const CDDA: u32 = 2;
const RAW_WITH_C2: u32 = 4;
const RAW_WITH_SUBCODE: u32 = 5;
const C2_BYTES: usize = 294;
const C2_SECTOR: usize = SECTOR + 296;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sa: *mut c_void,
        disp: u32,
        flags: u32,
        tmpl: Handle,
    ) -> Handle;
    fn DeviceIoControl(
        h: Handle,
        code: u32,
        inb: *const c_void,
        insize: u32,
        outb: *mut c_void,
        outsize: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
    // Takes isize, as plugins/mod.rs declares it: Rust requires one signature per extern function.
    fn CloseHandle(h: isize) -> i32;
    fn GetLogicalDrives() -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// `RAW_READ_INFO`.
#[repr(C)]
struct RawReadInfo {
    disk_offset: i64,
    sector_count: u32,
    track_mode: u32,
}

pub struct WinDrive {
    h: Handle,
    path: String,
    name: String,
}

// The handle is only used from one thread at a time (the ripping job).
unsafe impl Send for WinDrive {}

impl Drop for WinDrive {
    fn drop(&mut self) {
        // SAFETY: `h` is a handle this value opened and owns.
        unsafe { CloseHandle(self.h as isize) };
    }
}

impl WinDrive {
    /// Opens `D:` (or `D:\`, `\\.\D:`).
    pub fn open(path: &str) -> Result<WinDrive> {
        let letter = path.trim_start_matches(r"\\.\").chars().next().filter(|c| c.is_ascii_alphabetic());
        let Some(letter) = letter else {
            return Err(Error::msg(format!("{path}: name the drive by its letter, like D:")));
        };
        let dev = wide(&format!(r"\\.\{letter}:"));
        // SAFETY: `dev` is a NUL-terminated wide string that outlives the call.
        let h = unsafe {
            CreateFileW(
                dev.as_ptr(),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null_mut(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE {
            return Err(Error::msg(format!("{letter}: {}", std::io::Error::last_os_error())));
        }
        let mut d = WinDrive { h, path: format!("{letter}:"), name: String::new() };
        d.name = d.query_name().unwrap_or_else(|| d.path.clone());
        Ok(d)
    }

    fn ioctl(&self, code: u32, input: &[u8], out: &mut [u8]) -> std::io::Result<u32> {
        let mut got = 0u32;
        // SAFETY: both buffers outlive the call and their true sizes are given.
        let ok = unsafe {
            DeviceIoControl(
                self.h,
                code,
                input.as_ptr().cast(),
                input.len() as u32,
                out.as_mut_ptr().cast(),
                out.len() as u32,
                &mut got,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(got)
        }
    }

    /// Vendor and model from the storage device descriptor.
    fn query_name(&self) -> Option<String> {
        // STORAGE_PROPERTY_QUERY: StorageDeviceProperty, PropertyStandardQuery.
        let query = [0u8; 12];
        let mut out = vec![0u8; 1024];
        let n = self.ioctl(IOCTL_STORAGE_QUERY_PROPERTY, &query, &mut out).ok()? as usize;
        let at = |o: usize| u32::from_le_bytes(out[o..o + 4].try_into().unwrap()) as usize;
        let text = |off: usize| -> String {
            if off == 0 || off >= n {
                return String::new();
            }
            let end = out[off..n].iter().position(|&b| b == 0).map_or(n, |p| off + p);
            String::from_utf8_lossy(&out[off..end]).trim().to_string()
        };
        let name = format!("{} {}", text(at(12)), text(at(16))).trim().to_string();
        (!name.is_empty()).then_some(name)
    }
}

impl Drive for WinDrive {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn read_toc(&mut self) -> Result<DriveToc> {
        // CDROM_READ_TOC_EX: Format 2 (full TOC) in bits 0-3, Msf in bit 7;
        // SessionTrack 1.
        let input = [0x82u8, 1, 0, 0];
        let mut buf = vec![0u8; 4 + 11 * 300];
        self.ioctl(IOCTL_CDROM_READ_TOC_EX, &input, &mut buf)
            .map_err(|e| Error::msg(format!("{}: {} ({e})", self.path, super::NO_DISC)))?;
        parse_full_toc(&buf)
    }

    fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
        let n = buf.len() / SECTOR;
        self.raw_read(lba, n, CDDA, &mut buf[..n * SECTOR])
    }

    fn read_audio_c2(&mut self, lba: u32, buf: &mut [u8]) -> Result<Option<Vec<bool>>> {
        let n = buf.len() / SECTOR;
        let mut raw = vec![0u8; n * C2_SECTOR];
        self.raw_read(lba, n, RAW_WITH_C2, &mut raw)?;
        let mut flags = Vec::with_capacity(n);
        for (i, s) in raw.chunks_exact(C2_SECTOR).enumerate() {
            buf[i * SECTOR..(i + 1) * SECTOR].copy_from_slice(&s[..SECTOR]);
            flags.push(s[SECTOR..SECTOR + C2_BYTES].iter().any(|&b| b != 0));
        }
        Ok(Some(flags))
    }

    fn read_cd_text(&mut self) -> Result<Option<Vec<u8>>> {
        // CDROM_READ_TOC_EX: Format 5 (CD-Text). A disc without CD-Text
        // answers with an error.
        let input = [0x05u8, 0, 0, 0];
        let mut buf = vec![0u8; 4 + 18 * 2048];
        match self.ioctl(IOCTL_CDROM_READ_TOC_EX, &input, &mut buf) {
            Ok(_) => Ok(Some(buf)),
            Err(_) => Ok(None),
        }
    }

    fn read_atip(&mut self) -> Result<Option<Vec<u8>>> {
        // CDROM_READ_TOC_EX: Format 4 (ATIP) with Msf set (bit 7), which
        // Windows requires for ATIP as for the full TOC (LBA isn't defined
        // for it); pressed discs answer with an error.
        let mut buf = vec![0u8; 28];
        Ok(self.ioctl(IOCTL_CDROM_READ_TOC_EX, &[0x84, 0, 0, 0], &mut buf).ok().map(|_| buf))
    }

    fn set_speed(&mut self, kbps: u16) -> Result<()> {
        // CDROM_SET_SPEED: RequestType CdromSetSpeed (0), ReadSpeed and
        // WriteSpeed in kB/s (write unchanged: maximum), default rotation.
        let k = kbps.to_le_bytes();
        let input = [0, 0, 0, 0, k[0], k[1], 0xFF, 0xFF, 0, 0, 0, 0];
        self.ioctl(IOCTL_CDROM_SET_SPEED, &input, &mut []).map_err(|e| Error::msg(format!("{}: {e}", self.path)))?;
        Ok(())
    }

    fn read_subchannel(&mut self, lba: u32) -> Result<[u8; SUBCHANNEL]> {
        let mut raw = vec![0u8; SECTOR + SUBCHANNEL];
        self.raw_read(lba, 1, RAW_WITH_SUBCODE, &mut raw)?;
        let mut sub = [0u8; SUBCHANNEL];
        sub.copy_from_slice(&raw[SECTOR..]);
        Ok(sub)
    }
}

impl WinDrive {
    /// IOCTL_CDROM_RAW_READ of `n` sectors in `mode`.
    fn raw_read(&self, lba: u32, n: usize, mode: u32, out: &mut [u8]) -> Result<()> {
        // DiskOffset counts in 2048-byte units, whatever the sector size.
        let info = RawReadInfo { disk_offset: lba as i64 * 2048, sector_count: n as u32, track_mode: mode };
        // SAFETY: RawReadInfo is plain data; viewing it as bytes is sound.
        let input = unsafe {
            std::slice::from_raw_parts((&info as *const RawReadInfo).cast::<u8>(), std::mem::size_of::<RawReadInfo>())
        };
        self.ioctl(IOCTL_CDROM_RAW_READ, input, out).map_err(|e| Error::msg(format!("{}: {e}", self.path)))?;
        Ok(())
    }
}

/// Drive letters Windows lists as CD drives.
pub fn drives() -> Vec<DriveInfo> {
    // SAFETY: no arguments; returns a bit mask.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i) as char;
        let root = wide(&format!("{letter}:\\"));
        // SAFETY: `root` is a NUL-terminated wide string.
        if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_CDROM {
            continue;
        }
        let path = format!("{letter}:");
        let name = WinDrive::open(&path).map(|d| d.name.clone()).unwrap_or_else(|_| path.clone());
        out.push(DriveInfo { path, name });
    }
    out
}
