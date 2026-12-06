//! Measuring the open recording's levels in the background, for Find gaps:
//! read once, then every change to the gap settings is instant.

use super::Recording;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use taper_core::silence::{self, Envelope};

/// The levels once read, or why they couldn't be.
type Levels = Result<Arc<Envelope>, String>;

pub struct LevelJob {
    /// Frames read so far.
    pub done: Arc<AtomicU64>,
    /// The levels, or why they couldn't be read.
    pub result: Arc<Mutex<Option<Levels>>>,
    cancel: Arc<AtomicBool>,
}

impl Drop for LevelJob {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl LevelJob {
    pub fn start(rec: Recording, ctx: eframe::egui::Context) -> LevelJob {
        let job = LevelJob {
            done: Arc::new(AtomicU64::new(0)),
            result: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let (done, result, cancel) = (job.done.clone(), job.result.clone(), job.cancel.clone());
        std::thread::spawn(move || {
            let mut last_paint = std::time::Instant::now();
            let res = silence::scan_layout(&rec.layout, rec.channels.as_deref(), |frames| {
                done.store(frames, Ordering::Relaxed);
                if last_paint.elapsed().as_millis() > 250 {
                    ctx.request_repaint();
                    last_paint = std::time::Instant::now();
                }
                !cancel.load(Ordering::Relaxed)
            });
            let out = match res {
                Ok(Some(e)) => Ok(Arc::new(e)),
                Ok(None) => return,
                Err(e) => Err(e.to_string()),
            };
            *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
            ctx.request_repaint();
        });
        job
    }

    /// The levels once read (`None` while still reading).
    pub fn envelope(&self) -> Option<Levels> {
        self.result.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
