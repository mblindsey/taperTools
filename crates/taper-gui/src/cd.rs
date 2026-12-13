//! Tools › Rip a CD: secure ripping of live recordings from CD-R and CD-RW
//! ([`taper_core::rip`]). "Read disc" shows what is in the drive (CD-R or
//! CD-RW, its CD-Text names, tracks, pre-emphasis) before ripping; the
//! ripped tracks join the Files tab.

use std::path::PathBuf;

use eframe::egui;
use taper_core::disc::{DiscInfo, LEAD_IN};
use taper_core::ops::OutputSpec;
use taper_core::rip::details::{self, Medium};
use taper_core::rip::{
    self, DriveInfo, LogCheck, Progress, ReadOptions, Recovery, RipOptions, CD_RW_SPEED, MAX_OFFSET,
};
use taper_core::OutputFormat;

use crate::help::HelpExt;
use crate::pick::FilterExt;
use crate::{App, Msg, Reporter};

/// What "Read disc" found in a drive.
#[derive(Clone, Debug)]
pub struct DiscPreview {
    /// The drive it was read from.
    pub drive: String,
    pub medium: Medium,
    /// Names from the disc's CD-Text.
    pub names: Option<DiscInfo>,
    /// Audio tracks: number and length in sectors.
    pub tracks: Vec<(u8, u32)>,
    /// Tracks recorded with pre-emphasis.
    pub emphasized: Vec<u8>,
    /// Sectors of audio before track 1 (a hidden track).
    pub hidden: u32,
}

/// The Rip a CD section's state.
pub struct CdState {
    /// The drives found (None until looked for), and the chosen one.
    pub drives: Option<Vec<DriveInfo>>,
    pub drive: usize,
    /// The chosen drive's read offset, and the drive it is for.
    pub offset: i32,
    pub offset_for: String,
    pub burst: bool,
    pub c2: bool,
    pub recovery: Recovery,
    pub max_rereads: u32,
    pub overread: bool,
    pub slow_down: bool,
    /// The whole disc as one file with a cue sheet.
    pub image: bool,
    /// Read speed as a multiple of 1x; 0 chooses (4x for CD-RW).
    pub speed: u16,
    pub format: Option<OutputFormat>,
    pub out_dir: Option<PathBuf>,
    pub deemphasize: bool,
    /// The disc last read with Read disc.
    pub disc: Option<DiscPreview>,
    /// The last rip's log, when it lists problem spots to repair.
    pub last_problems: Option<PathBuf>,
}

impl Default for CdState {
    fn default() -> Self {
        let r = ReadOptions::default();
        CdState {
            drives: None,
            drive: 0,
            offset: 0,
            offset_for: String::new(),
            burst: false,
            c2: r.c2,
            recovery: Recovery::default(),
            max_rereads: r.max_rereads,
            overread: r.overread,
            slow_down: r.slow_down,
            image: false,
            speed: 0,
            format: None,
            out_dir: None,
            deemphasize: false,
            disc: None,
            last_problems: None,
        }
    }
}

/// A rip's progress, for the log and the progress window.
fn report(r: &Reporter, p: Progress) {
    match p {
        Progress::Stage(s) => {
            r.line(format!("{s}..."));
            r.stage(s);
        }
        Progress::Sectors(d, t) => r.sectors(d, t),
        Progress::Note(n) => r.line(format!("  {n}")),
    }
}

/// Reads what is in the drive, without its audio.
fn read_disc(path: &str) -> taper_core::Result<DiscPreview> {
    let mut drv = rip::open(path)?;
    let dtoc = drv.read_toc()?;
    let toc = &dtoc.toc;
    let medium = details::parse_atip(drv.read_atip().ok().flatten().as_deref());
    let tracks: Vec<(u8, u32)> =
        toc.tracks.iter().enumerate().filter(|(_, t)| t.audio).map(|(i, t)| (t.number, toc.track_sectors(i))).collect();
    let names = drv
        .read_cd_text()
        .ok()
        .flatten()
        .and_then(|b| details::parse_cd_text(&b))
        .map(|t| t.to_disc_info(tracks.len()));
    Ok(DiscPreview {
        drive: path.to_string(),
        medium,
        names,
        emphasized: dtoc.emphasized(),
        hidden: toc.tracks.first().map_or(0, |t| t.start.saturating_sub(LEAD_IN)),
        tracks,
    })
}

/// "1-5, 7" from track numbers.
fn ranges(v: &[u8]) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let mut j = i;
        while j + 1 < v.len() && v[j + 1] == v[j] + 1 {
            j += 1;
        }
        out.push(if i == j { v[i].to_string() } else { format!("{}-{}", v[i], v[j]) });
        i = j + 1;
    }
    out.join(", ")
}

impl App {
    pub(crate) fn rip_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Rips a CD of live music (a traded or home-burned CD-R or CD-RW) as exactly as the disc allows: every \
             sector is read twice and re-read where the reads differ, gaps and CD-Text are kept, and the log says \
             where any trouble was. The tracks join the Files tab.",
        );
        if self.cd.drives.is_none() {
            self.cd.drives = Some(rip::drives());
        }
        let drives = self.cd.drives.clone().unwrap_or_default();
        let busy = self.busy();
        ui.horizontal(|ui| {
            ui.label("Drive").help("rip.drive");
            if drives.is_empty() {
                ui.weak(if cfg!(target_os = "macos") {
                    "No drive with a CD in it found. Insert a CD, then Look again."
                } else {
                    "No CD drive found."
                });
            } else {
                self.cd.drive = self.cd.drive.min(drives.len() - 1);
                egui::ComboBox::from_id_salt("rip_drive")
                    .selected_text(format!("{}  ({})", drives[self.cd.drive].name, drives[self.cd.drive].path))
                    .show_ui(ui, |ui| {
                        for (i, d) in drives.iter().enumerate() {
                            ui.selectable_value(&mut self.cd.drive, i, format!("{}  ({})", d.name, d.path));
                        }
                    })
                    .response
                    .accessible_name("Drive")
                    .help("rip.drive");
            }
            if ui.button("Look again").help("rip.drive").clicked() {
                self.cd.drives = Some(rip::drives());
            }
            if let Some(d) = drives.get(self.cd.drive) {
                if ui.add_enabled(!busy, egui::Button::new("Test drive")).help("rip.test_drive").clicked() {
                    let (path, read) = (d.path.clone(), self.read_options());
                    self.start(ctx, "Test drive", move |r| {
                        r.line("Testing the drive with the disc in it (about a minute)...");
                        match rip::open(&path).and_then(|mut drv| rip::test_drive(drv.as_mut(), &read)) {
                            Ok(t) => {
                                t.lines().into_iter().for_each(|l| r.line(l));
                                true
                            }
                            Err(e) => {
                                r.line(format!("FAILED  {e}"));
                                false
                            }
                        }
                    });
                }
            }
        });
        let Some(d) = drives.get(self.cd.drive).cloned() else { return };
        // The offset remembered for this drive.
        if self.cd.offset_for != d.name {
            self.cd.offset = self.store.drive_offsets.get(&d.name).copied().unwrap_or(0);
            self.cd.offset_for = d.name.clone();
        }
        let known = self.store.drive_offsets.contains_key(&d.name);
        ui.horizontal(|ui| {
            let l = ui.label("Read offset (samples)").help("rip.offset");
            if ui
                .add(egui::DragValue::new(&mut self.cd.offset).range(-MAX_OFFSET..=MAX_OFFSET))
                .labelled_by(l.id)
                .help("rip.offset")
                .changed()
            {
                self.store.drive_offsets.insert(d.name.clone(), self.cd.offset);
                let _ = self.store.save();
            }
            if ui.add_enabled(!busy, egui::Button::new("Find from a reference rip…")).help("rip.find_offset").clicked()
            {
                if let Some(file) = rfd::FileDialog::new()
                    .set_title("A track of this disc, already ripped with the right offset")
                    .pick_file()
                {
                    let (path, name) = (d.path.clone(), d.name.clone());
                    self.start(ctx, "Find read offset", move |r| {
                        r.line(format!("Looking for {} on the disc...", file.display()));
                        match rip::open(&path).and_then(|mut drv| rip::find_offset_from_file(drv.as_mut(), &file)) {
                            Ok(m) => {
                                r.line(format!(
                                    "Read offset of {name}: {:+} samples (found on track {}). Saved.",
                                    m.offset, m.track
                                ));
                                r.send(Msg::DriveOffset(name, m.offset));
                                true
                            }
                            Err(e) => {
                                r.line(format!("FAILED  {e}"));
                                false
                            }
                        }
                    });
                }
            }
            if !known {
                ui.weak("not set: the rip isn't offset-corrected").help("rip.offset");
            }
        });
        ui.horizontal(|ui| {
            let l = ui.label("Format").help("rip.format");
            let f = self.cd.format.get_or_insert(OutputFormat::Flac);
            egui::ComboBox::from_id_salt("rip_fmt")
                .selected_text(f.extension().to_uppercase())
                .show_ui(ui, |ui| {
                    for o in [
                        OutputFormat::Flac,
                        OutputFormat::Wav,
                        OutputFormat::Aiff,
                        OutputFormat::WavPack,
                        OutputFormat::Ape,
                    ] {
                        ui.selectable_value(f, o, o.extension().to_uppercase());
                    }
                })
                .response
                .labelled_by(l.id);
            let l = ui.label("Speed").help("rip.speed");
            let speed_text = |s: u16| if s == 0 { format!("Auto ({CD_RW_SPEED}x for CD-RW)") } else { format!("{s}x") };
            egui::ComboBox::from_id_salt("rip_speed")
                .selected_text(speed_text(self.cd.speed))
                .show_ui(ui, |ui| {
                    for s in [0u16, 1, 2, 4, 8, 16, 24] {
                        ui.selectable_value(&mut self.cd.speed, s, speed_text(s));
                    }
                })
                .response
                .labelled_by(l.id);
            ui.checkbox(&mut self.cd.image, "Whole disc as one file (image + cue)").help("rip.image");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.cd.burst, "Quick (one read)").help("rip.burst");
            ui.checkbox(&mut self.cd.c2, "Use C2 error pointers").help("rip.c2");
            ui.checkbox(&mut self.cd.overread, "Overread into lead-out").help("rip.overread");
            ui.checkbox(&mut self.cd.slow_down, "Slow down on errors").help("rip.slow_down");
        });
        ui.horizontal(|ui| {
            let l = ui.label("Error recovery").help("rip.recovery");
            let before = self.cd.recovery;
            egui::ComboBox::from_id_salt("rip_recovery")
                .selected_text(self.cd.recovery.name())
                .show_ui(ui, |ui| {
                    for r in Recovery::ALL {
                        ui.selectable_value(&mut self.cd.recovery, r, r.name());
                    }
                })
                .response
                .labelled_by(l.id);
            if self.cd.recovery != before {
                self.cd.max_rereads = self.cd.recovery.max_rereads();
            }
            let l = ui.label("Re-reads up to").help("rip.max_rereads");
            ui.add(egui::DragValue::new(&mut self.cd.max_rereads).range(1..=200))
                .labelled_by(l.id)
                .help("rip.max_rereads");
        });
        let music = dirs_music().map(|d| d.display().to_string()).unwrap_or_else(|| "your Music folder".into());
        crate::pick_dir_button_or(ui, "Into folder:", "rip.out_dir", &mut self.cd.out_dir, &music);
        let disc = self.cd.disc.clone().filter(|p| p.drive == d.path);
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("Read disc")).help("rip.read_disc").clicked() {
                self.cd.disc = None;
                let path = d.path.clone();
                self.start(ctx, "Read disc", move |r| match read_disc(&path) {
                    Ok(p) => {
                        let names = p.names.as_ref().map(|n| format!("; CD-Text: {} - {}", n.artist, n.title));
                        r.line(format!("{}, {} tracks{}", p.medium.name(), p.tracks.len(), names.unwrap_or_default()));
                        r.send(Msg::Disc(Box::new(p)));
                        true
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                });
            }
            let label = match disc.as_ref().and_then(|p| p.names.as_ref()) {
                Some(n) if !n.title.is_empty() => format!("Rip \u{201c}{}\u{201d}", n.title),
                _ => "Rip".to_string(),
            };
            if ui.add_enabled(!busy, egui::Button::new(label)).help("rip.rip").clicked() {
                self.store.drive_offsets.insert(d.name.clone(), self.cd.offset);
                let _ = self.store.save();
                let format = self.cd.format.unwrap_or(OutputFormat::Flac);
                let opts = RipOptions {
                    offset: self.cd.offset,
                    read: self.read_options(),
                    spec: OutputSpec { format, ..Default::default() },
                    dir: self.cd.out_dir.clone().or_else(dirs_music).unwrap_or_else(|| PathBuf::from(".")),
                    info: None,
                    tracks: Vec::new(),
                    deemphasize: self.cd.deemphasize,
                    speed: (self.cd.speed > 0).then_some(self.cd.speed),
                    image: self.cd.image,
                };
                let path = d.path.clone();
                self.start(ctx, "Rip", move |r| {
                    let cancel = || r.cancelled();
                    let result = rip::open(&path)
                        .and_then(|mut drv| rip::rip(drv.as_mut(), &opts, &mut |p| report(&r, p), &cancel));
                    match result {
                        Ok(rep) => {
                            for l in rep.log_text.lines().skip_while(|l| !l.starts_with("Reading:")) {
                                r.line(l);
                            }
                            r.line(format!("Log: {}", rep.log.display()));
                            let mut files: Vec<PathBuf> = rep.tracks.iter().map(|t| t.path.clone()).collect();
                            files.dedup();
                            r.send(Msg::AddFiles(files));
                            if !rep.ok {
                                r.line("Repair problem spots… fills them in from the audio around them, in a copy.");
                                r.send(Msg::RipProblems(rep.log.clone()));
                            }
                            rep.ok
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            if ui.add_enabled(!busy, egui::Button::new("Repair problem spots…")).help("rip.repair").clicked() {
                let log = self.cd.last_problems.take().or_else(|| {
                    rfd::FileDialog::new()
                        .set_title("A rip log with problem spots")
                        .filter("Rip logs", &["log"])
                        .pick_file()
                });
                if let Some(log) = log {
                    self.start(ctx, "Repair problem spots", move |r| repair_rip(&r, &log));
                }
            }
            if ui.add_enabled(!busy, egui::Button::new("Check a rip log…")).help("rip.check_log").clicked() {
                if let Some(files) = rfd::FileDialog::new().filter("Rip logs", &["log"]).pick_files() {
                    self.start(ctx, "Check rip logs", move |r| {
                        let mut all = true;
                        for f in files {
                            let text = std::fs::read(&f).map(|b| String::from_utf8_lossy(&b).into_owned());
                            let what = match text.as_deref().map(rip::check_log) {
                                Ok(LogCheck::Unchanged) => "OK       unchanged since TaperBench wrote it",
                                Ok(LogCheck::Changed) => "CHANGED  edited or damaged after the rip",
                                Ok(LogCheck::NoChecksum) => "NO CHECKSUM  not a TaperBench rip log, or an older one",
                                Err(_) => "FAILED  can't be read",
                            };
                            all &= what.starts_with("OK");
                            r.line(format!("{what}: {}", f.display()));
                        }
                        all
                    });
                }
            }
        });
        if let Some(p) = disc {
            self.disc_preview(ui, &p);
        }
    }

    /// How to read, as the section's settings say.
    fn read_options(&self) -> ReadOptions {
        ReadOptions {
            secure: !self.cd.burst,
            c2: self.cd.c2,
            agree: self.cd.recovery.agree(),
            max_rereads: self.cd.max_rereads,
            overread: self.cd.overread,
            slow_down: self.cd.slow_down,
            ..Default::default()
        }
    }

    /// What Read disc found: the medium, names, tracks, and pre-emphasis.
    fn disc_preview(&mut self, ui: &mut egui::Ui, p: &DiscPreview) {
        ui.separator();
        let secs = p.tracks.iter().map(|t| t.1).sum::<u32>() / 75;
        let mut line = format!("{} · {} tracks · {}:{:02}", p.medium.name(), p.tracks.len(), secs / 60, secs % 60);
        if p.medium == Medium::CdRw {
            line.push_str(" · read slowly, with more re-reads");
        }
        ui.label(line).help("rip.medium");
        match &p.names {
            Some(n) => {
                ui.label(format!("CD-Text: {} - {}", n.artist, n.title)).help("rip.cd_text");
            }
            None => {
                ui.weak("No CD-Text: the tracks will be named by number.").help("rip.cd_text");
            }
        }
        if p.hidden > 0 {
            let s = p.hidden / 75;
            ui.label(format!("{}:{:02} of hidden audio before track 1: it is ripped too.", s / 60, s % 60))
                .help("rip.hidden");
        }
        if !p.emphasized.is_empty() {
            ui.horizontal(|ui| {
                ui.colored_label(crate::theme::warn(ui), format!("Pre-emphasis on track {}.", ranges(&p.emphasized)))
                    .help("rip.emphasis");
                ui.checkbox(&mut self.cd.deemphasize, "Remove it (de-emphasize)").help("rip.emphasis");
            });
        }
        egui::Grid::new("rip_tracks").num_columns(3).striped(true).show(ui, |ui| {
            for (i, (n, len)) in p.tracks.iter().enumerate() {
                ui.label(format!("{n:>2}"));
                let t = p.names.as_ref().and_then(|d| d.tracks.get(i));
                ui.label(match t {
                    Some(t) if !t.title.is_empty() => match &t.artist {
                        Some(a) => format!("{a} - {}", t.title),
                        None => t.title.clone(),
                    },
                    _ => format!("Track {n:02}"),
                });
                let s = len / 75;
                ui.weak(format!("{}:{:02}.{:02}", s / 60, s % 60, len % 75));
                ui.end_row();
            }
        });
    }
}

/// Repairs the problem spots a rip log lists, into a Repaired folder.
fn repair_rip(r: &Reporter, log: &std::path::Path) -> bool {
    use taper_core::repair::{self, SpotResult};
    r.line(format!("Repairing the problem spots {} lists...", log.display()));
    match repair::repair_rip(log) {
        Ok(done) if done.is_empty() => {
            r.line("The log lists no suspicious or unreadable sectors: nothing to repair.");
            true
        }
        Ok(done) => {
            let mut all = true;
            for f in &done {
                let name = f.input.file_name().unwrap_or_default().to_string_lossy();
                for s in &f.spots {
                    match s {
                        SpotResult::Repaired(s) => {
                            r.line(format!("OK      {name}  {}", repair::describe_spot(s, 44100)))
                        }
                        SpotResult::TooLong(s) => {
                            all = false;
                            r.line(format!(
                                "TOO LONG  {name}  {}: left as it is; listen there",
                                repair::describe_spot(s, 44100)
                            ));
                        }
                    }
                }
            }
            if let Some(dir) = done[0].output.parent() {
                r.line(format!("Repaired copies in {}", dir.display()));
            }
            r.send(Msg::AddFiles(done.iter().map(|f| f.output.clone()).collect()));
            all
        }
        Err(e) => {
            r.line(format!("FAILED  {e}"));
            false
        }
    }
}

/// The user's Music folder, where rips go unless another is chosen.
fn dirs_music() -> Option<PathBuf> {
    taper_core::util::music_dir()
}

#[cfg(test)]
mod tests {
    #[test]
    fn track_ranges_read_well() {
        assert_eq!(super::ranges(&[1, 2, 3, 5, 7, 8]), "1-3, 5, 7-8");
        assert_eq!(super::ranges(&[4]), "4");
    }
}
