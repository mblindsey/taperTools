//! AAC through Media Foundation's sink writer: an MPEG-4 (`.m4a`) file
//! with one AAC-LC stream, fed 16-bit PCM (the only input Windows' AAC
//! encoder takes; the samples are TPDF-dithered to 16 bits first, which is
//! far below what AAC keeps). Windows "N" editions have no Media Foundation
//! until the Media Feature Pack is installed, and then say so here.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::core::{GUID, PCWSTR};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

use crate::dsp::Quantizer;
use crate::error::{Error, Result};
use crate::format::PcmFormat;

/// An open `.m4a` being written by Media Foundation.
pub struct Encoder {
    /// Released before Media Foundation is shut down.
    writer: Option<IMFSinkWriter>,
    stream: u32,
    rate: u32,
    channels: u32,
    q: Quantizer,
    pcm: Vec<u8>,
    /// Frames written so far, for the samples' time stamps.
    frames: u64,
    path: PathBuf,
}

// The sink writer is created in the multithreaded apartment and is only
// used by the one thread that owns the writer at a time.
unsafe impl Send for Encoder {}

fn err(path: &Path, what: &str, e: windows::core::Error) -> Error {
    Error::format(path, format!("the system's AAC encoder failed ({what}: {})", e.message().trim()))
}

fn audio_type(subtype: &GUID, rate: u32, channels: u32) -> windows::core::Result<IMFMediaType> {
    // SAFETY: plain Media Foundation calls on a new media type.
    unsafe {
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        t.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        t.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        t.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        t.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        Ok(t)
    }
}

impl Encoder {
    pub fn create(path: &Path, rate: u32, channels: u32, kbps: u32) -> Result<Encoder> {
        // COM is needed by Media Foundation; a thread that already has it
        // (S_FALSE, or the GUI's single-threaded apartment) is fine as is.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // SAFETY: balanced by MFShutdown in Drop.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map_err(|e| {
            Error::format(
                path,
                format!(
                    "Media Foundation isn't available ({}); on Windows N, install the Media Feature Pack",
                    e.message().trim()
                ),
            )
        })?;
        let r = (|| -> windows::core::Result<(IMFSinkWriter, u32)> {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            // SAFETY: the attribute store, media types and path outlive the calls.
            unsafe {
                let mut attrs: Option<IMFAttributes> = None;
                MFCreateAttributes(&mut attrs, 1)?;
                let attrs = attrs.ok_or_else(windows::core::Error::empty)?;
                attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
                let writer = MFCreateSinkWriterFromURL(PCWSTR(wide.as_ptr()), None, &attrs)?;
                let out = audio_type(&MFAudioFormat_AAC, rate, channels)?;
                out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, kbps * 1000 / 8)?;
                let stream = writer.AddStream(&out)?;
                let input = audio_type(&MFAudioFormat_PCM, rate, channels)?;
                input.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 2 * channels)?;
                input.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 2 * channels * rate)?;
                writer.SetInputMediaType(stream, &input, None)?;
                writer.BeginWriting()?;
                Ok((writer, stream))
            }
        })();
        // From here Drop balances MFStartup, whether or not setting up worked.
        let mut enc = Encoder {
            writer: None,
            stream: 0,
            rate,
            channels,
            q: Quantizer::new(PcmFormat::int(rate, channels as u16, 16)),
            pcm: Vec::new(),
            frames: 0,
            path: path.into(),
        };
        let (writer, stream) = r.map_err(|e| err(path, "setting the encoder up", e))?;
        enc.writer = Some(writer);
        enc.stream = stream;
        Ok(enc)
    }

    /// Encode interleaved samples (whole frames).
    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        let ch = self.channels as usize;
        for chunk in samples.chunks(ch * 16_384) {
            let frames = (chunk.len() / ch) as u64;
            if frames == 0 {
                continue;
            }
            self.pcm.clear();
            self.q.quantize(chunk, &mut self.pcm);
            let len = self.pcm.len() as u32;
            let start = self.frames * 10_000_000 / self.rate as u64;
            self.frames += frames;
            let end = self.frames * 10_000_000 / self.rate as u64;
            // SAFETY: the locked buffer holds `len` bytes; it is unlocked before use.
            let writer = self.writer.as_ref().expect("open until finish");
            let r = unsafe {
                (|| -> windows::core::Result<()> {
                    let buf = MFCreateMemoryBuffer(len)?;
                    let mut p: *mut u8 = std::ptr::null_mut();
                    buf.Lock(&mut p, None, None)?;
                    std::ptr::copy_nonoverlapping(self.pcm.as_ptr(), p, len as usize);
                    buf.Unlock()?;
                    buf.SetCurrentLength(len)?;
                    let sample = MFCreateSample()?;
                    sample.AddBuffer(&buf)?;
                    sample.SetSampleTime(start as i64)?;
                    sample.SetSampleDuration((end - start) as i64)?;
                    writer.WriteSample(self.stream, &sample)
                })()
            };
            r.map_err(|e| err(&self.path, "encoding", e))?;
        }
        Ok(())
    }

    /// Flush the encoder and close the file.
    pub fn finish(mut self) -> Result<()> {
        let writer = self.writer.take().expect("open until finish");
        // SAFETY: the writer is open; Drop shuts Media Foundation down.
        unsafe { writer.Finalize() }.map_err(|e| err(&self.path, "finishing the file", e))
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.writer = None;
        // SAFETY: balances the MFStartup in create.
        let _ = unsafe { MFShutdown() };
    }
}
