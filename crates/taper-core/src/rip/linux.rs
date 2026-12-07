//! CD drives on Linux, through the SCSI generic interface (`SG_IO` on
//! `/dev/sr0`, ...), with the MMC commands every CD drive knows: READ TOC
//! (the table of contents, and CD-Text), READ CD (audio, with C2 error
//! bits or the raw subchannel). Reading needs read access to the device, which
//! members of the `cdrom` (Debian, Ubuntu) or `optical` (Arch, Fedora)
//! group have.

use std::fs::File;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;

use super::details::SUBCHANNEL;
use super::{parse_full_toc, Drive, DriveInfo, DriveToc, SECTOR};
use crate::error::{Error, Result};

/// `struct sg_io_hdr` from `<scsi/sg.h>`.
#[repr(C)]
struct SgIoHdr {
    interface_id: i32,
    dxfer_direction: i32,
    cmd_len: u8,
    mx_sb_len: u8,
    iovec_count: u16,
    dxfer_len: u32,
    dxferp: *mut libc::c_void,
    cmdp: *const u8,
    sbp: *mut u8,
    timeout: u32,
    flags: u32,
    pack_id: i32,
    usr_ptr: *mut libc::c_void,
    status: u8,
    masked_status: u8,
    msg_status: u8,
    sb_len_wr: u8,
    host_status: u16,
    driver_status: u16,
    resid: i32,
    duration: u32,
    info: u32,
}

const SG_IO: libc::c_ulong = 0x2285;
const SG_DXFER_NONE: i32 = -1;
const SG_DXFER_FROM_DEV: i32 = -3;
/// The command failed if this bit of `info` is set.
const SG_INFO_CHECK: u32 = 0x1;

pub struct LinuxDrive {
    file: File,
    name: String,
    path: String,
}

impl LinuxDrive {
    pub fn open(path: &str) -> Result<LinuxDrive> {
        let file =
            std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path).map_err(|e| {
                match e.kind() {
                    std::io::ErrorKind::PermissionDenied => Error::msg(format!(
                    "{path}: permission denied. Add yourself to the group that owns it (usually cdrom or optical), \
                     then log out and in again"
                )),
                    _ => Error::msg(format!("{path}: {e}")),
                }
            })?;
        let mut d = LinuxDrive { file, name: String::new(), path: path.to_string() };
        d.name = d.inquiry().unwrap_or_else(|_| path.to_string());
        Ok(d)
    }

    /// Sends a SCSI command that reads `buf.len()` bytes from the drive.
    fn command(&self, cdb: &[u8], buf: &mut [u8], timeout_ms: u32) -> Result<()> {
        let mut sense = [0u8; 32];
        let mut h = SgIoHdr {
            interface_id: b'S' as i32,
            dxfer_direction: if buf.is_empty() { SG_DXFER_NONE } else { SG_DXFER_FROM_DEV },
            cmd_len: cdb.len() as u8,
            mx_sb_len: sense.len() as u8,
            iovec_count: 0,
            dxfer_len: buf.len() as u32,
            dxferp: buf.as_mut_ptr().cast(),
            cmdp: cdb.as_ptr(),
            sbp: sense.as_mut_ptr(),
            timeout: timeout_ms,
            flags: 0,
            pack_id: 0,
            usr_ptr: std::ptr::null_mut(),
            status: 0,
            masked_status: 0,
            msg_status: 0,
            sb_len_wr: 0,
            host_status: 0,
            driver_status: 0,
            resid: 0,
            duration: 0,
            info: 0,
        };
        // SAFETY: `h` points at buffers that live for the call, with their
        // true lengths; the kernel writes only within them.
        let r = unsafe { libc::ioctl(self.file.as_raw_fd(), SG_IO as _, &mut h as *mut SgIoHdr) };
        if r < 0 {
            return Err(Error::msg(format!("{}: {}", self.path, std::io::Error::last_os_error())));
        }
        if h.info & SG_INFO_CHECK != 0 || h.status != 0 || h.host_status != 0 {
            // Sense key and codes, for the log.
            let (key, asc, ascq) = (sense[2] & 0x0F, sense[12], sense[13]);
            return Err(Error::msg(format!(
                "{}: the drive reported an error (sense {key:X}/{asc:02X}/{ascq:02X})",
                self.path
            )));
        }
        Ok(())
    }

    /// Vendor and model from INQUIRY.
    fn inquiry(&self) -> Result<String> {
        let mut buf = [0u8; 36];
        self.command(&[0x12, 0, 0, 0, 36, 0], &mut buf, 5_000)?;
        let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
        Ok(format!("{} {}", text(&buf[8..16]), text(&buf[16..32])).trim().to_string())
    }
}

impl Drive for LinuxDrive {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn read_toc(&mut self) -> Result<DriveToc> {
        // READ TOC/PMA/ATIP: format 2 (full TOC), MSF addresses, session 1 on.
        let mut buf = vec![0u8; 4 + 11 * 300];
        let len = buf.len() as u16;
        let cdb = [0x43, 0x02, 0x02, 0, 0, 0, 1, (len >> 8) as u8, len as u8, 0];
        self.command(&cdb, &mut buf, 10_000).map_err(|_| Error::msg(format!("{}: {}", self.path, super::NO_DISC)))?;
        parse_full_toc(&buf)
    }

    fn read_audio(&mut self, lba: u32, buf: &mut [u8]) -> Result<()> {
        let n = (buf.len() / SECTOR) as u32;
        self.command(&read_cd(lba, n, 0x10, 0), &mut buf[..n as usize * SECTOR], 30_000)
    }

    fn read_audio_c2(&mut self, lba: u32, buf: &mut [u8]) -> Result<Option<Vec<bool>>> {
        let n = buf.len() / SECTOR;
        // User data plus the 294 bytes of C2 error bits per sector.
        let mut raw = vec![0u8; n * (SECTOR + C2_BYTES)];
        self.command(&read_cd(lba, n as u32, 0x12, 0), &mut raw, 30_000)?;
        let mut flags = Vec::with_capacity(n);
        for (i, s) in raw.chunks_exact(SECTOR + C2_BYTES).enumerate() {
            buf[i * SECTOR..(i + 1) * SECTOR].copy_from_slice(&s[..SECTOR]);
            flags.push(s[SECTOR..].iter().any(|&b| b != 0));
        }
        Ok(Some(flags))
    }

    fn read_cd_text(&mut self) -> Result<Option<Vec<u8>>> {
        // READ TOC/PMA/ATIP format 5: first the length, then all of it.
        // Drives answer a disc without CD-Text with an error.
        let mut head = [0u8; 4];
        if self.command(&[0x43, 0, 0x05, 0, 0, 0, 0, 0, 4, 0], &mut head, 5_000).is_err() {
            return Ok(None);
        }
        let len = (u16::from_be_bytes([head[0], head[1]]) as usize + 2).min(0xFFFE);
        if len <= 4 {
            return Ok(None);
        }
        let mut buf = vec![0u8; len];
        let l = len as u16;
        self.command(&[0x43, 0, 0x05, 0, 0, 0, 0, (l >> 8) as u8, l as u8, 0], &mut buf, 10_000)?;
        Ok(Some(buf))
    }

    fn read_atip(&mut self) -> Result<Option<Vec<u8>>> {
        // READ TOC/PMA/ATIP format 4; pressed discs answer with an error.
        let mut buf = vec![0u8; 28];
        Ok(self.command(&[0x43, 0, 0x04, 0, 0, 0, 0, 0, 28, 0], &mut buf, 5_000).ok().map(|_| buf))
    }

    fn set_speed(&mut self, kbps: u16) -> Result<()> {
        // SET CD SPEED: read speed in kB/s, write speed unchanged (maximum).
        let k = kbps.to_be_bytes();
        self.command(&[0xBB, 0, k[0], k[1], 0xFF, 0xFF, 0, 0, 0, 0, 0, 0], &mut [], 10_000)
    }

    fn read_subchannel(&mut self, lba: u32) -> Result<[u8; SUBCHANNEL]> {
        // User data plus raw P-W subchannel (sub-channel selection 001b).
        let mut raw = vec![0u8; SECTOR + SUBCHANNEL];
        self.command(&read_cd(lba, 1, 0x10, 0x01), &mut raw, 10_000)?;
        let mut sub = [0u8; SUBCHANNEL];
        sub.copy_from_slice(&raw[SECTOR..]);
        Ok(sub)
    }
}

/// Bytes of C2 error bits per sector (one bit per byte of audio).
const C2_BYTES: usize = 294;

/// A READ CD command for CD-DA sectors: `fields` says what of each sector
/// comes back (0x10 user data, 0x02 C2 error bits), `sub` which subchannel
/// (0 none, 1 raw P-W).
fn read_cd(lba: u32, n: u32, fields: u8, sub: u8) -> [u8; 12] {
    let l = lba.to_be_bytes();
    [0xBE, 0x04, l[0], l[1], l[2], l[3], (n >> 16) as u8, (n >> 8) as u8, n as u8, fields, sub, 0]
}

/// `/dev/sr0`, `/dev/sr1`, ...: the kernel's names for optical drives.
pub fn drives() -> Vec<DriveInfo> {
    let mut out = Vec::new();
    for i in 0..16 {
        let path = format!("/dev/sr{i}");
        if !std::path::Path::new(&path).exists() {
            continue;
        }
        // The model, from sysfs (readable without opening the drive).
        let sys =
            |f: &str| std::fs::read_to_string(format!("/sys/block/sr{i}/device/{f}")).map(|s| s.trim().to_string());
        let name = match (sys("vendor"), sys("model")) {
            (Ok(v), Ok(m)) => format!("{v} {m}"),
            _ => path.clone(),
        };
        out.push(DriveInfo { path, name });
    }
    out
}
