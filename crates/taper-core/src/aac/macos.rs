//! AAC through Core Audio's Extended Audio File Services: an `.m4a` file
//! whose data format is AAC-LC, fed 32-bit float PCM. Core Audio does the
//! encoding and writes the encoder delay and padding into the file, as
//! Music and `afconvert` do, so players (and TaperTools) trim them.

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

type OSStatus = i32;
type ExtAudioFileRef = *mut c_void;
type AudioConverterRef = *mut c_void;

const fn fourcc(c: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*c)
}

const K_AUDIO_FILE_M4A_TYPE: u32 = fourcc(b"m4af");
const K_AUDIO_FORMAT_MPEG4_AAC: u32 = fourcc(b"aac ");
const K_AUDIO_FORMAT_LINEAR_PCM: u32 = fourcc(b"lpcm");
/// `kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked`, native byte order.
const FLOAT_PACKED: u32 = 1 | 8;
const K_AUDIO_FILE_FLAGS_ERASE_FILE: u32 = 1;
const K_EXT_AUDIO_FILE_PROPERTY_CLIENT_DATA_FORMAT: u32 = fourcc(b"cfmt");
const K_EXT_AUDIO_FILE_PROPERTY_AUDIO_CONVERTER: u32 = fourcc(b"acnv");
const K_EXT_AUDIO_FILE_PROPERTY_CONVERTER_CONFIG: u32 = fourcc(b"accf");
const K_AUDIO_CONVERTER_ENCODE_BIT_RATE: u32 = fourcc(b"brat");
const K_AUDIO_CONVERTER_CODEC_QUALITY: u32 = fourcc(b"cdqu");
const K_AUDIO_CONVERTER_QUALITY_MAX: u32 = 0x7F;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioStreamBasicDescription {
    mSampleRate: f64,
    mFormatID: u32,
    mFormatFlags: u32,
    mBytesPerPacket: u32,
    mFramesPerPacket: u32,
    mBytesPerFrame: u32,
    mChannelsPerFrame: u32,
    mBitsPerChannel: u32,
    mReserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    mNumberChannels: u32,
    mDataByteSize: u32,
    mData: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    mNumberBuffers: u32,
    mBuffers: [AudioBuffer; 1],
}

#[link(name = "AudioToolbox", kind = "framework")]
extern "C" {
    fn ExtAudioFileCreateWithURL(
        url: *const c_void,
        file_type: u32,
        format: *const AudioStreamBasicDescription,
        layout: *const c_void,
        flags: u32,
        out: *mut ExtAudioFileRef,
    ) -> OSStatus;
    fn ExtAudioFileSetProperty(f: ExtAudioFileRef, id: u32, size: u32, data: *const c_void) -> OSStatus;
    fn ExtAudioFileGetProperty(f: ExtAudioFileRef, id: u32, size: *mut u32, data: *mut c_void) -> OSStatus;
    fn ExtAudioFileWrite(f: ExtAudioFileRef, frames: u32, data: *const AudioBufferList) -> OSStatus;
    fn ExtAudioFileDispose(f: ExtAudioFileRef) -> OSStatus;
    fn AudioConverterSetProperty(c: AudioConverterRef, id: u32, size: u32, data: *const c_void) -> OSStatus;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFURLCreateFromFileSystemRepresentation(
        alloc: *const c_void,
        buf: *const u8,
        len: isize,
        is_dir: u8,
    ) -> *mut c_void;
    fn CFRelease(cf: *mut c_void);
}

/// An open `.m4a` being written by Core Audio.
pub struct Encoder {
    file: ExtAudioFileRef,
    channels: u32,
    path: PathBuf,
}

// The ExtAudioFile is only ever used by the one thread that owns the
// writer at a time.
unsafe impl Send for Encoder {}

fn check(path: &Path, what: &str, status: OSStatus) -> Result<()> {
    if status == 0 {
        Ok(())
    } else {
        let code = status as u32;
        let text = if code.to_be_bytes().iter().all(|b| b.is_ascii_graphic()) {
            format!("'{}'", String::from_utf8_lossy(&code.to_be_bytes()))
        } else {
            status.to_string()
        };
        Err(Error::format(path, format!("the system's AAC encoder failed ({what}: {text})")))
    }
}

impl Encoder {
    pub fn create(path: &Path, rate: u32, channels: u32, kbps: u32) -> Result<Encoder> {
        let bytes = path.as_os_str().as_bytes();
        // SAFETY: the bytes outlive the call; a null result is checked.
        let url = unsafe {
            CFURLCreateFromFileSystemRepresentation(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize, 0)
        };
        if url.is_null() {
            return Err(Error::format(path, "can't make a file URL for this path"));
        }
        let aac = AudioStreamBasicDescription {
            mSampleRate: rate as f64,
            mFormatID: K_AUDIO_FORMAT_MPEG4_AAC,
            mFramesPerPacket: 1024,
            mChannelsPerFrame: channels,
            ..Default::default()
        };
        let mut file: ExtAudioFileRef = std::ptr::null_mut();
        // SAFETY: every pointer is valid for the call; the URL is released after.
        let status = unsafe {
            let s = ExtAudioFileCreateWithURL(
                url,
                K_AUDIO_FILE_M4A_TYPE,
                &aac,
                std::ptr::null(),
                K_AUDIO_FILE_FLAGS_ERASE_FILE,
                &mut file,
            );
            CFRelease(url);
            s
        };
        check(path, "creating the file", status)?;
        let enc = Encoder { file, channels, path: path.into() };

        let client = AudioStreamBasicDescription {
            mSampleRate: rate as f64,
            mFormatID: K_AUDIO_FORMAT_LINEAR_PCM,
            mFormatFlags: FLOAT_PACKED,
            mBytesPerPacket: 4 * channels,
            mFramesPerPacket: 1,
            mBytesPerFrame: 4 * channels,
            mChannelsPerFrame: channels,
            mBitsPerChannel: 32,
            mReserved: 0,
        };
        // SAFETY: the file is open and the property values are the sizes given.
        unsafe {
            check(
                path,
                "setting the input format",
                ExtAudioFileSetProperty(
                    file,
                    K_EXT_AUDIO_FILE_PROPERTY_CLIENT_DATA_FORMAT,
                    std::mem::size_of::<AudioStreamBasicDescription>() as u32,
                    &client as *const _ as *const c_void,
                ),
            )?;
            let mut conv: AudioConverterRef = std::ptr::null_mut();
            let mut size = std::mem::size_of::<AudioConverterRef>() as u32;
            check(
                path,
                "finding the encoder",
                ExtAudioFileGetProperty(
                    file,
                    K_EXT_AUDIO_FILE_PROPERTY_AUDIO_CONVERTER,
                    &mut size,
                    &mut conv as *mut _ as *mut c_void,
                ),
            )?;
            let quality = K_AUDIO_CONVERTER_QUALITY_MAX;
            check(
                path,
                "setting the quality",
                AudioConverterSetProperty(
                    conv,
                    K_AUDIO_CONVERTER_CODEC_QUALITY,
                    4,
                    &quality as *const u32 as *const c_void,
                ),
            )?;
            let bits = kbps * 1000;
            check(
                path,
                "setting the bit rate",
                AudioConverterSetProperty(
                    conv,
                    K_AUDIO_CONVERTER_ENCODE_BIT_RATE,
                    4,
                    &bits as *const u32 as *const c_void,
                ),
            )?;
            // Tell the file the converter's settings changed.
            let none: *const c_void = std::ptr::null();
            check(
                path,
                "applying the settings",
                ExtAudioFileSetProperty(
                    file,
                    K_EXT_AUDIO_FILE_PROPERTY_CONVERTER_CONFIG,
                    std::mem::size_of::<*const c_void>() as u32,
                    &none as *const _ as *const c_void,
                ),
            )?;
        }
        Ok(enc)
    }

    /// Encode interleaved samples (whole frames).
    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        let ch = self.channels as usize;
        // ExtAudioFileWrite takes at most a 32-bit byte count per call.
        for chunk in samples.chunks(ch * 65_536) {
            let frames = (chunk.len() / ch) as u32;
            if frames == 0 {
                continue;
            }
            let list = AudioBufferList {
                mNumberBuffers: 1,
                mBuffers: [AudioBuffer {
                    mNumberChannels: self.channels,
                    mDataByteSize: frames * 4 * self.channels,
                    mData: chunk.as_ptr() as *mut c_void,
                }],
            };
            // SAFETY: the buffer holds `frames` whole frames and is only read.
            check(&self.path, "encoding", unsafe { ExtAudioFileWrite(self.file, frames, &list) })?;
        }
        Ok(())
    }

    /// Flush the encoder and close the file.
    pub fn finish(mut self) -> Result<()> {
        let file = std::mem::replace(&mut self.file, std::ptr::null_mut());
        // SAFETY: the file is open and is disposed of once.
        check(&self.path, "finishing the file", unsafe { ExtAudioFileDispose(file) })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        if !self.file.is_null() {
            // SAFETY: still open (finish wasn't called).
            unsafe { ExtAudioFileDispose(self.file) };
        }
    }
}
