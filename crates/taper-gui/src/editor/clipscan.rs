//! Scanning the open recording for clipping in the background, so the editor can
//! mark clips on the waveform and step through them.

use super::Recording;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use taper_core::clip::{self, ClipReport};

pub struct ClipJob {
    /// Frames scanned so far.
    pub done: Arc<AtomicU64>,
    /// The finished report, or why the scan failed.
    pub result: Arc<Mutex<Option<Result<ClipReport, String>>>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for ClipJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl ClipJob {
    pub fn start(rec: Recording, ctx: eframe::egui::Context) -> ClipJob {
        let job = ClipJob {
            done: Arc::new(AtomicU64::new(0)),
            result: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let (done, result, cancel) = (job.done.clone(), job.result.clone(), job.cancel.clone());
        std::thread::spawn(move || {
            let mut last_paint = std::time::Instant::now();
            let res = clip::scan_layout(&rec.layout, rec.channels.as_deref(), |frames| {
                done.store(frames, Ordering::Relaxed);
                if last_paint.elapsed().as_millis() > 250 {
                    ctx.request_repaint();
                    last_paint = std::time::Instant::now();
                }
                !cancel.load(Ordering::Relaxed)
            });
            match res {
                Ok(Some(r)) => *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Ok(r)),
                Ok(None) => return,
                Err(e) => *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(Err(e.to_string())),
            }
            ctx.request_repaint();
        });
        job
    }
}
