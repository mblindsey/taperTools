//! The progress window that pops up while a job runs, and the bar above the
//! log: percent done, how much is done and left, the rate and the time left
//! (from `taper_core::progress`, which also writes the log's progress
//! lines), with Stop and Hide.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::help::HelpExt;
use crate::Job;

/// Jobs quicker than this never open the window, so it doesn't flash.
const POP_UP_AFTER: Duration = Duration::from_millis(1500);

/// The job's line in the bar above the log: a spinner, a short progress bar
/// with the percent and time left, Show (when the window is hidden) and Stop.
pub(crate) fn bar(ui: &mut egui::Ui, job: &mut Job) {
    let now = Instant::now();
    let p = &job.progress;
    ui.spinner();
    let mut text = job.name.clone();
    if let Some(f) = p.fraction() {
        text += &format!("  {:.0}%", (f * 100.0).floor());
    }
    if let Some(l) = p.left(now) {
        text += &format!(" · {} left", taper_core::progress::about(l));
    }
    let bar = egui::ProgressBar::new(p.fraction().unwrap_or(0.0)).desired_width(320.0).text(text);
    let bar = if p.fraction().is_none() { bar.animate(true) } else { bar };
    let resp = ui.add(bar).on_hover_text(p.line(now));
    if resp.clicked() {
        job.hidden = false;
    }
    if job.hidden && ui.button("Show progress").help("app.progress_show").clicked() {
        job.hidden = false;
    }
    stop_button(ui, job);
}

/// The progress window, while the job runs and isn't hidden.
pub(crate) fn window(ctx: &egui::Context, job: &mut Job) {
    let now = Instant::now();
    if job.hidden || job.progress.elapsed(now) < POP_UP_AFTER {
        if !job.hidden {
            // Come back to open the window when it's due.
            ctx.request_repaint_after(POP_UP_AFTER);
        }
        return;
    }
    let mut open = true;
    egui::Window::new(job.name.clone())
        .id(egui::Id::unique("progress-window"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| contents(ui, job, now));
    if !open {
        job.hidden = true;
    }
    // The time and rate keep moving between updates.
    ctx.request_repaint_after(Duration::from_millis(500));
}

fn contents(ui: &mut egui::Ui, job: &mut Job, now: Instant) {
    let p = &job.progress;
    ui.set_width(420.0);
    if let Some(s) = p.stage_name() {
        ui.label(egui::RichText::new(s).strong());
    }
    let pct = p.fraction().map(|f| format!("{:.0}%", (f * 100.0).floor()));
    let bar = egui::ProgressBar::new(p.fraction().unwrap_or(0.0)).desired_width(420.0).show_percentage();
    ui.add(if pct.is_none() { bar.animate(true).text("working…") } else { bar }).help("app.progress");
    ui.add_space(4.0);
    let unit = p.unit();
    let (done, total) = p.counts();
    egui::Grid::new("progress-details").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
        if total > 0 {
            if let Some(of) = unit.of(done, total) {
                ui.weak("Done");
                ui.label(of);
                ui.end_row();
            }
        }
        if let Some(r) = p.rate(now).and_then(|r| unit.rate(r)) {
            ui.weak("Speed");
            ui.label(r);
            ui.end_row();
        }
        ui.weak("Elapsed");
        ui.label(taper_core::progress::clock(p.elapsed(now)));
        ui.end_row();
        ui.weak("Time left");
        ui.label(match p.left(now) {
            Some(l) => taper_core::progress::about(l),
            None if total == 0 => "not known for this task".to_string(),
            None => "estimating…".to_string(),
        });
        ui.end_row();
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        if ui.button("Hide").help("app.progress_hide").clicked() {
            job.hidden = true;
        }
        stop_button(ui, job);
    });
    if job.confirm_stop {
        if let Some(w) = job.stop_warning.clone() {
            ui.separator();
            ui.colored_label(crate::theme::error(ui), w);
            ui.horizontal(|ui| {
                if ui.button("Stop anyway").help("app.stop").clicked() {
                    job.stop();
                    job.confirm_stop = false;
                }
                if ui.button("Keep going").clicked() {
                    job.confirm_stop = false;
                }
            });
        } else {
            // Stopping became safe meanwhile.
            job.confirm_stop = false;
        }
    }
}

/// Stop, or "Stopping…" once pressed. When stopping would do harm (see
/// `Reporter::stop_warning`), it asks first, in the window.
fn stop_button(ui: &mut egui::Ui, job: &mut Job) {
    if job.stopping() {
        ui.add_enabled(false, egui::Button::new("Stopping…")).help("app.stop");
    } else if ui.button("Stop").help("app.stop").clicked() {
        if job.stop_warning.is_some() {
            job.confirm_stop = true;
            job.hidden = false;
        } else {
            job.stop();
        }
    }
}
