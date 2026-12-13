//! The pre-render check: when **Render** is pressed, a look over the show
//! for things a taper usually wants to fix first. Each finding goes to the
//! log as a plain-text line, `ERROR:` (red), `WARNING:` (amber) or `TIP:`
//! (blue), and some come with a one-click fix. If anything was found, a
//! pop-up asks whether to render anyway (unless it's been turned off, in
//! Settings › App).
//!
//! The check only advises: it never stops a render. What would make a
//! render fail is caught before, by `render_problem` (the Render button
//! is greyed with the reason beside it).

use eframe::egui;
use taper_core::dsp::Dither;

use crate::help::HelpExt;
use crate::App;

/// How much a finding matters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// The tracks will come out damaged: clipped audio.
    Error,
    /// Worth fixing before sharing the show.
    Warning,
    /// A suggestion.
    Tip,
}

impl Severity {
    /// The label the log line starts with.
    pub fn label(self) -> &'static str {
        match self {
            Severity::Error => "ERROR:",
            Severity::Warning => "WARNING:",
            Severity::Tip => "TIP:",
        }
    }
}

/// A one-click fix offered with a finding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Render › Dither: tpdf.
    TurnOnDither,
    /// Editor › Snap to CD frames.
    SnapToCd,
}

impl Fix {
    /// The fix's button.
    pub fn label(self) -> &'static str {
        match self {
            Fix::TurnOnDither => "Turn on dither",
            Fix::SnapToCd => "Snap splits to CD frames",
        }
    }
}

/// One thing the check found.
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    pub text: String,
    pub fix: Option<Fix>,
}

impl Finding {
    fn new(severity: Severity, text: impl Into<String>) -> Finding {
        Finding { severity, text: text.into(), fix: None }
    }

    fn with_fix(mut self, fix: Fix) -> Finding {
        self.fix = Some(fix);
        self
    }

    /// The finding as the log shows it.
    pub fn line(&self) -> String {
        format!("{} {}", self.severity.label(), self.text)
    }
}

/// The pop-up's state: the findings it's showing.
#[derive(Default)]
pub struct Popup {
    pub findings: Option<Vec<Finding>>,
}

/// What the pop-up's buttons asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    RenderAnyway,
    GoBack,
}

/// Counts by severity, as "1 error, 2 warnings and 1 tip".
pub fn counts(findings: &[Finding]) -> String {
    let n = |s| findings.iter().filter(|f| f.severity == s).count();
    let mut parts = Vec::new();
    for (s, one, many) in [
        (Severity::Error, "error", "errors"),
        (Severity::Warning, "warning", "warnings"),
        (Severity::Tip, "tip", "tips"),
    ] {
        match n(s) {
            0 => {}
            1 => parts.push(format!("1 {one}")),
            k => parts.push(format!("{k} {many}")),
        }
    }
    match parts.len() {
        0 => "nothing".into(),
        1 => parts.remove(0),
        _ => {
            let last = parts.pop().unwrap();
            format!("{} and {last}", parts.join(", "))
        }
    }
}

impl App {
    /// Looks the show over before it's rendered. The findings are in order
    /// of severity.
    pub(crate) fn pre_render_check(&self) -> Vec<Finding> {
        let mut out = Vec::new();
        let src = self.editor.source_format();
        let dst = self.planned_output_format();
        let lossy = self.render.format.is_lossy();

        // Clipping and true-peak overs in the recording.
        if let Some((clipped, true_peak)) = self.editor.clip_summary() {
            if clipped > 0 {
                out.push(Finding::new(
                    Severity::Error,
                    format!(
                        "The recording clips ({clipped} samples at full scale); the tracks will carry the \
                         distortion. Turn down the level in the Editor, or check the clips with Next clip."
                    ),
                ));
            } else if true_peak > 0.0 && lossy && !self.process.ceiling_on {
                out.push(Finding::new(
                    Severity::Warning,
                    format!(
                        "The recording's true peak is {true_peak:+.1} dBTP: {} files can clip when they're \
                         played. Set a true-peak ceiling under Level in the Editor.",
                        self.render.format.label()
                    ),
                ));
            }
        }

        // Missing details.
        let missing: Vec<&str> =
            [("artist", &self.show.artist), ("date", &self.show.date), ("venue", &self.show.venue)]
                .into_iter()
                .filter(|(_, v)| v.trim().is_empty())
                .map(|(k, _)| k)
                .collect();
        if !missing.is_empty() {
            out.push(Finding::new(
                Severity::Warning,
                format!(
                    "The show has no {} on Show info: the tags, the info file and the names will lack {}.",
                    and_list(&missing),
                    if missing.len() == 1 { "it" } else { "them" }
                ),
            ));
        }

        // Dither when the bit depth goes down.
        if let (Some(src), Some(dst)) = (src, dst) {
            if !lossy && dst.bits_per_sample < src.bits_per_sample && !dst.float && self.render.dither == Dither::None {
                out.push(
                    Finding::new(
                        Severity::Warning,
                        format!(
                            "The recording is {}-bit and the tracks will be {}-bit with no dither. Dither is \
                             recommended going down in bit depth: it avoids distortion in quiet passages.",
                            src.bits_per_sample, dst.bits_per_sample
                        ),
                    )
                    .with_fix(Fix::TurnOnDither),
                );
            }
            // CD sector boundaries.
            if dst.is_cd_quality() && !lossy {
                let off = self.editor.marks_off_cd();
                if off > 0 {
                    out.push(
                        Finding::new(
                            Severity::Warning,
                            format!(
                                "{off} split{} not on a CD sector boundary (every 588 samples). Burned to CD, \
                                 those tracks can click between them.",
                                if off == 1 { " is" } else { "s are" }
                            ),
                        )
                        .with_fix(Fix::SnapToCd),
                    );
                }
            }
        }

        // etree's naming.
        if let Some(folder) = self.render_folder() {
            let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let parsed = taper_core::naming::parse(&name);
            let problems = taper_core::naming::check_identifier(&name);
            if parsed.is_none() || !problems.is_empty() {
                out.push(Finding::new(
                    Severity::Warning,
                    format!(
                        "The folder name {name:?} doesn't follow etree's naming (band abbreviation, then the \
                         date, as in gd1977-05-08.sbd.flac16){}. Fill in the abbreviation and date on Show info, \
                         or pick an etree preset under Folder name.",
                        if problems.is_empty() { String::new() } else { format!(": {}", problems.join(", ")) }
                    ),
                ));
            }
            // Files a render would replace.
            if self.render.overwrite && folder.is_dir() {
                let there = self.planned_dests(&folder).into_iter().filter(|d| d.exists()).count();
                if there > 0 {
                    out.push(Finding::new(
                        Severity::Warning,
                        format!(
                            "{there} track file{} already in {} and will be replaced (Replace files already \
                             there is ticked).",
                            if there == 1 { " is" } else { "s are" },
                            folder.display()
                        ),
                    ));
                }
            }
        }

        // Photos and album art.
        if self.show.cover.is_none() && self.render.tags {
            out.push(Finding::new(
                Severity::Tip,
                "The show has no photos. Drop photos from the show (or a poster, the ticket) on Show info › Photos: \
                 the cover becomes the tracks' album art and the picture archive.org shows next to its player.",
            ));
        }
        let missing: Vec<String> = self
            .show
            .cover
            .iter()
            .chain(&self.show.photos)
            .filter(|p| !p.is_file())
            .map(|p| p.display().to_string())
            .collect();
        if !missing.is_empty() {
            out.push(Finding::new(
                Severity::Warning,
                format!(
                    "{} on Show info › Photos {} not found, so Render can't use {}: {}.",
                    if missing.len() == 1 { "A photo" } else { "Photos" },
                    if missing.len() == 1 { "was" } else { "were" },
                    if missing.len() == 1 { "it" } else { "them" },
                    missing.join(", ")
                ),
            ));
        }
        out.sort_by_key(|f| f.severity);
        out
    }

    /// Applies a one-click fix.
    pub(crate) fn apply_fix(&mut self, fix: Fix) {
        match fix {
            Fix::TurnOnDither => self.render.dither = Dither::Tpdf,
            Fix::SnapToCd => self.editor.snap_marks_to_cd(),
        }
        self.log.push(format!("Fixed: {}.", fix.label()));
    }

    /// The Render button: checks the show, writes what it found to the
    /// log, then renders, or first asks in the pop-up when something was
    /// found and the pop-up is on.
    pub(crate) fn request_render(&mut self, ctx: &egui::Context) {
        let findings = self.pre_render_check();
        if findings.is_empty() {
            self.log.push("Pre-render check: nothing to report.".into());
            self.start_render(ctx);
            return;
        }
        self.log.push(format!("Pre-render check: {}.", counts(&findings)));
        for f in &findings {
            self.log.push(f.line());
        }
        if self.settings.saved.render_popup {
            self.precheck.findings = Some(findings);
        } else {
            self.start_render(ctx);
        }
    }

    /// The pop-up, while it's open.
    pub(crate) fn precheck_window(&mut self, ctx: &egui::Context) {
        let Some(findings) = self.precheck.findings.clone() else { return };
        let mut answer = None;
        let mut fixes = Vec::new();
        let mut never = !self.settings.saved.render_popup;
        let modal = egui::Modal::new(egui::Id::unique("pre-render-check")).show(ctx, |ui| {
            ui.set_max_width(560.0);
            ui.label(crate::typography::section("Before rendering"));
            ui.label(format!("The pre-render check found {}. They're also in the log.", counts(&findings)));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                for f in &findings {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(crate::typography::bold(f.severity.label()).color(color(ui, f.severity)));
                        ui.label(&f.text);
                    });
                    if let Some(fix) = f.fix {
                        if ui.button(fix.label()).help("render.check").clicked() {
                            fixes.push(fix);
                        }
                    }
                    ui.add_space(4.0);
                }
            });
            ui.add_space(6.0);
            ui.checkbox(&mut never, "Don't show this again").help("settings.render_popup");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::typography::primary(ui, true, "Render anyway").help("render.check").clicked() {
                    answer = Some(Answer::RenderAnyway);
                }
                if ui.button("Go back").help("render.check").clicked() {
                    answer = Some(Answer::GoBack);
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(Answer::GoBack);
        }
        if never == self.settings.saved.render_popup {
            self.settings.saved.render_popup = !never;
            self.settings.save();
        }
        for fix in fixes {
            self.apply_fix(fix);
            if let Some(list) = &mut self.precheck.findings {
                list.retain(|f| f.fix != Some(fix));
            }
        }
        match answer {
            Some(Answer::RenderAnyway) => {
                self.precheck.findings = None;
                self.start_render(ctx);
            }
            Some(Answer::GoBack) => self.precheck.findings = None,
            None => {
                // Everything fixed: nothing left to ask about.
                if self.precheck.findings.as_ref().is_some_and(Vec::is_empty) {
                    self.precheck.findings = None;
                    self.log.push("Pre-render check: everything fixed; press Render again.".into());
                }
            }
        }
    }
}

/// A severity's colour, in the log and the pop-up: errors red, warnings
/// amber, tips the link blue (each checked for 4.5:1 in Light and Dark).
pub fn color(ui: &egui::Ui, s: Severity) -> egui::Color32 {
    match s {
        Severity::Error => crate::theme::error(ui),
        Severity::Warning => crate::theme::warn(ui),
        Severity::Tip => ui.visuals().hyperlink_color,
    }
}

/// The log line's colour, by the label it starts with.
pub fn line_color(ui: &egui::Ui, line: &str) -> Option<egui::Color32> {
    [Severity::Error, Severity::Warning, Severity::Tip]
        .into_iter()
        .find(|s| line.starts_with(s.label()))
        .map(|s| color(ui, s))
}

/// "artist, date and venue".
fn and_list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_read_as_a_sentence() {
        let f = |s| Finding::new(s, "x");
        assert_eq!(counts(&[f(Severity::Tip)]), "1 tip");
        assert_eq!(counts(&[f(Severity::Warning), f(Severity::Warning), f(Severity::Tip)]), "2 warnings and 1 tip");
        assert_eq!(
            counts(&[f(Severity::Error), f(Severity::Warning), f(Severity::Tip), f(Severity::Tip)]),
            "1 error, 1 warning and 2 tips"
        );
        assert_eq!(and_list(&["artist", "date", "venue"]), "artist, date and venue");
    }

    #[test]
    fn lines_start_with_plain_text_labels() {
        assert_eq!(Finding::new(Severity::Error, "a").line(), "ERROR: a");
        assert_eq!(Finding::new(Severity::Warning, "b").line(), "WARNING: b");
        assert_eq!(Finding::new(Severity::Tip, "c").line(), "TIP: c");
    }
}
