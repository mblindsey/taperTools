//! Tools › shntool functions: the classic shntool jobs (len, info, join,
//! split, cmp, cue, trim, pad, strip) on the Files tab's files, one at a
//! time, for anyone who still works that way. The same jobs as the `taper`
//! commands of those names.

use super::*;
use crate::pick::FilterExt;
use taper_core::cue;
use taper_core::ops::{CmpResult, JoinPad, LenReport, SplitNames};
use taper_core::timefmt::{format_length, parse_split_point};
use taper_core::SECTOR_BYTES;

/// One of shntool's functions.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ShnOp {
    #[default]
    Len,
    Info,
    Join,
    Split,
    Cmp,
    Cue,
    Trim,
    Pad,
    Strip,
}

impl ShnOp {
    const ALL: [ShnOp; 9] = [
        ShnOp::Len,
        ShnOp::Info,
        ShnOp::Join,
        ShnOp::Split,
        ShnOp::Cmp,
        ShnOp::Cue,
        ShnOp::Trim,
        ShnOp::Pad,
        ShnOp::Strip,
    ];

    fn name(self) -> &'static str {
        match self {
            ShnOp::Len => "len",
            ShnOp::Info => "info",
            ShnOp::Join => "join",
            ShnOp::Split => "split",
            ShnOp::Cmp => "cmp",
            ShnOp::Cue => "cue",
            ShnOp::Trim => "trim",
            ShnOp::Pad => "pad",
            ShnOp::Strip => "strip",
        }
    }

    fn about(self) -> &'static str {
        match self {
            ShnOp::Len => "Length, size and problems of each file (SBEs, short tracks, odd headers), with the total.",
            ShnOp::Info => "Everything about each file: format, length, header, chunks and problems.",
            ShnOp::Join => "Join the files, in list order, into one file.",
            ShnOp::Split => "Split the first file at the times you give, or at a cue sheet's tracks.",
            ShnOp::Cmp => "Check whether two files hold the same audio, whatever their formats.",
            ShnOp::Cue => "Make a cue sheet for burning the files (CD quality) as one disc.",
            ShnOp::Trim => "Cut digital silence (exact zeros) from the start and end. Writes \"-trimmed\" copies.",
            ShnOp::Pad => "Add silence to CD-quality files to fill the last sector. Writes \"-padded\" copies.",
            ShnOp::Strip => {
                "Rewrite WAVs with a plain 44-byte header and no extra chunks. Writes \"-stripped\" WAV copies."
            }
        }
    }
}

pub(crate) struct ShnState {
    op: ShnOp,
    len: LenReport,
    join_pad: JoinPad,
    /// Joined file name, without extension.
    join_name: String,
    split_cue: Option<PathBuf>,
    /// Split points: m:ss, m:ss.ff, m:ss.nnn or bytes, separated by spaces or commas.
    split_points: String,
    /// Split file names; empty for the default.
    split_names: String,
    cue_per_file: bool,
    trim_begin: bool,
    trim_end: bool,
    trim_sector: bool,
    pad_begin: bool,
    out_dir: Option<PathBuf>,
}

impl Default for ShnState {
    fn default() -> Self {
        ShnState {
            op: ShnOp::Len,
            len: LenReport::Files,
            join_pad: JoinPad::End,
            join_name: "joined".into(),
            split_cue: None,
            split_points: String::new(),
            split_names: String::new(),
            cue_per_file: false,
            trim_begin: true,
            trim_end: true,
            trim_sector: false,
            pad_begin: false,
            out_dir: None,
        }
    }
}

/// Report a multi-line text a line at a time.
fn lines(r: &Reporter, text: &str) {
    for l in text.lines() {
        r.line(l);
    }
}

impl App {
    pub(crate) fn shntool_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label("The classic shntool jobs, one at a time, on the ticked files (or all). Results appear in the log.");
        ui.horizontal_wrapped(|ui| {
            for op in ShnOp::ALL {
                ui.radio_value(&mut self.shn.op, op, op.name()).help("shntool.op");
            }
        });
        ui.label(egui::RichText::new(self.shn.op.about()).weak());
        ui.add_space(4.0);

        let files = self.lossless_targets();
        let st = &mut self.shn;
        // Options for the chosen function, and whether it can run on these files.
        let (ready, why): (bool, &str) = match st.op {
            ShnOp::Len => {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut st.len, LenReport::Files, "normal len output").help("shntool.len");
                    ui.radio_value(&mut st.len, LenReport::Totals, "len for the whole set").help("shntool.len");
                    ui.radio_value(&mut st.len, LenReport::ByDisc, "len by disc").help("shntool.len");
                });
                if st.len == LenReport::ByDisc {
                    ui.label(egui::RichText::new("File names must say the disc, like foobar2003-10-31d1t01.").weak());
                }
                (!files.is_empty(), "Add files on the Files tab")
            }
            ShnOp::Info | ShnOp::Strip => (!files.is_empty(), "Add files on the Files tab"),
            ShnOp::Join => {
                ui.horizontal(|ui| {
                    let l = ui.label("Name").help("shntool.join_name");
                    ui.add(egui::TextEdit::singleline(&mut st.join_name).desired_width(200.0))
                        .labelled_by(l.id)
                        .help("shntool.join_name");
                });
                ui.horizontal(|ui| {
                    ui.label("CD audio: pad the last sector with silence at the").help("shntool.join_pad");
                    ui.radio_value(&mut st.join_pad, JoinPad::End, "end").help("shntool.join_pad");
                    ui.radio_value(&mut st.join_pad, JoinPad::Beginning, "beginning").help("shntool.join_pad");
                    ui.radio_value(&mut st.join_pad, JoinPad::None, "don't pad").help("shntool.join_pad");
                });
                (files.len() >= 2, "Join needs two or more files")
            }
            ShnOp::Split => {
                ui.horizontal(|ui| {
                    let l = ui.label("Split at").help("shntool.split_points");
                    ui.add_enabled(
                        st.split_cue.is_none(),
                        egui::TextEdit::singleline(&mut st.split_points)
                            .hint_text("e.g. 4:32 9:10.50 15:02.250")
                            .desired_width(260.0),
                    )
                    .labelled_by(l.id)
                    .help("shntool.split_points");
                });
                ui.horizontal(|ui| {
                    ui.label("or by cue sheet").help("shntool.split_cue");
                    let text = st.split_cue.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "none".into());
                    ui.monospace(text);
                    if ui.button("Choose…").help("shntool.split_cue").clicked() {
                        if let Some(p) = rfd::FileDialog::new().filter("Cue sheet", &["cue"]).pick_file() {
                            st.split_cue = Some(p);
                        }
                    }
                    if st.split_cue.is_some() && ui.button("Clear").clicked() {
                        st.split_cue = None;
                    }
                });
                ui.horizontal(|ui| {
                    let l = ui.label("Names").help("shntool.split_names");
                    ui.add(
                        egui::TextEdit::singleline(&mut st.split_names)
                            .hint_text("split-track%n, or %n %t with a cue sheet")
                            .desired_width(260.0),
                    )
                    .labelled_by(l.id)
                    .help("shntool.split_names");
                });
                let has_points = st.split_cue.is_some() || !st.split_points.trim().is_empty();
                match files.len() {
                    0 => (false, "Add a file on the Files tab"),
                    1 if has_points => (true, ""),
                    1 => (false, "Give split times or a cue sheet"),
                    _ => (false, "Tick just one file to split"),
                }
            }
            ShnOp::Cmp => (files.len() == 2, "Tick exactly two files to compare"),
            ShnOp::Cue => {
                ui.checkbox(&mut st.cue_per_file, "one FILE entry per track (no joined file)")
                    .help("shntool.cue_per_file");
                if !st.cue_per_file {
                    ui.horizontal(|ui| {
                        let l = ui.label("Joined file name").help("shntool.cue_name");
                        ui.add(egui::TextEdit::singleline(&mut st.join_name).desired_width(200.0))
                            .labelled_by(l.id)
                            .help("shntool.cue_name");
                        ui.label(".wav");
                    });
                }
                (!files.is_empty(), "Add files on the Files tab")
            }
            ShnOp::Trim => {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut st.trim_begin, "start").help("shntool.trim");
                    ui.checkbox(&mut st.trim_end, "end").help("shntool.trim");
                    ui.checkbox(&mut st.trim_sector, "whole CD sectors only").help("shntool.trim_sector");
                });
                if !st.trim_begin && !st.trim_end {
                    (false, "Tick start, end or both")
                } else {
                    (!files.is_empty(), "Add files on the Files tab")
                }
            }
            ShnOp::Pad => {
                ui.checkbox(&mut st.pad_begin, "pad at the beginning instead of the end").help("shntool.pad_begin");
                (!files.is_empty(), "Add files on the Files tab")
            }
        };
        if !matches!(st.op, ShnOp::Len | ShnOp::Info | ShnOp::Cmp) {
            pick_dir_button(ui, "Output folder:", "shntool.out_dir", &mut st.out_dir);
        }
        let label = format!("Run {}", self.shn.op.name());
        let mut btn = ui.add_enabled(!self.busy() && ready, egui::Button::new(label)).help("shntool.run");
        if !ready {
            btn = btn.on_disabled_hover_text(why);
        }
        if btn.clicked() {
            self.run_shntool(ctx, files);
        }
    }

    fn run_shntool(&mut self, ctx: &egui::Context, files: Vec<PathBuf>) {
        let like = self.spec_like_input();
        let out_dir = self.shn.out_dir.clone();
        let base = self.spec();
        let spec = move |f: &Path| OutputSpec { dir: out_dir.clone(), overwrite: false, ..like(f) };
        let st = &self.shn;
        let op = st.op;
        let title = format!("shntool {}", op.name());
        match op {
            ShnOp::Len => {
                let report = st.len;
                self.start(ctx, &title, move |r| {
                    let rows = ops::len_rows(&files);
                    lines(&r, &ops::format_len_report(&rows, report));
                    rows.iter().all(|(_, x)| x.is_ok())
                });
            }
            ShnOp::Info => self.start(ctx, &title, move |r| {
                let mut ok = true;
                for (i, f) in files.iter().enumerate() {
                    match audio::info(f) {
                        Ok(info) => lines(&r, &ops::format_info(f, &info)),
                        Err(e) => {
                            ok = false;
                            r.line(format!("FAILED  {}: {e}", f.display()));
                        }
                    }
                    r.files(i + 1, files.len());
                }
                ok
            }),
            ShnOp::Join => {
                let pad = st.join_pad;
                let name = ops::sanitize_file_name(st.join_name.trim());
                self.start(ctx, &title, move |r| {
                    let spec = spec(&files[0]);
                    let dir = spec
                        .dir
                        .clone()
                        .unwrap_or_else(|| files[0].parent().map(Path::to_path_buf).unwrap_or_default());
                    let dest = dir.join(format!("{name}.{}", spec.format.extension()));
                    match ops::join(&files, &dest, pad, &spec) {
                        Ok(()) => {
                            r.line(format!("OK      joined {} files -> {}", files.len(), dest.display()));
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            ShnOp::Split => {
                let (cue_path, points, pattern) =
                    (st.split_cue.clone(), st.split_points.clone(), st.split_names.trim().to_string());
                self.start(ctx, &title, move |r| {
                    let f = &files[0];
                    let res = (|| -> Result<ops::SplitResult, String> {
                        let fmt = audio::info(f).map_err(s)?.format;
                        let mut names = SplitNames::default();
                        let at: Vec<u64> = match &cue_path {
                            Some(c) => {
                                let sheet = cue::read(c).map_err(s)?;
                                sheet.one_file()?;
                                names.titles = sheet.tracks.iter().map(|t| t.title.clone()).collect();
                                names.performers = sheet
                                    .tracks
                                    .iter()
                                    .map(|t| t.performer.clone().or_else(|| sheet.performer.clone()))
                                    .collect();
                                names.first = sheet.tracks.first().map(|t| t.number).unwrap_or(1);
                                if names.titles.iter().any(Option::is_some) {
                                    names.pattern = "%n %t".into();
                                }
                                sheet.split_points_for(&fmt)
                            }
                            None => points
                                .split([' ', ',', '\n', '\t'])
                                .filter(|p| !p.trim().is_empty())
                                .map(|p| parse_split_point(p, fmt))
                                .collect::<Result<_, _>>()?,
                        };
                        if !pattern.is_empty() {
                            names.pattern = pattern;
                        }
                        ops::split_checked(f, &at, &names, &spec(f)).map_err(s)
                    })();
                    match res {
                        Ok(done) => {
                            for w in &done.warnings {
                                r.line(format!("WARNING {}", w.trim_start_matches("warning: ")));
                            }
                            for w in &done.written {
                                r.line(format!("OK      -> {}", w.display()));
                            }
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {}: {e}", f.display()));
                            false
                        }
                    }
                });
            }
            ShnOp::Cmp => self.start(ctx, &title, move |r| {
                r.line(format!("        {}", files[0].display()));
                r.line(format!("    vs  {}", files[1].display()));
                match ops::cmp(&files[0], &files[1]) {
                    Ok(CmpResult::Identical) => {
                        r.line("SAME    The audio in these files is identical.");
                        true
                    }
                    Ok(CmpResult::FormatsDiffer(a, b)) => {
                        r.line(format!("DIFFER  The files have different formats: {a} vs {b}."));
                        false
                    }
                    Ok(CmpResult::Differ { offset, len_a, len_b }) => {
                        r.line(format!("DIFFER  The audio differs starting at byte {offset} of the audio data."));
                        if len_a != len_b {
                            r.line(format!("        Lengths also differ: {len_a} vs {len_b} bytes."));
                        }
                        false
                    }
                    Ok(CmpResult::LengthDiffers { len_a, len_b }) => {
                        r.line(format!(
                            "DIFFER  The shorter file matches the start of the longer one; lengths are {len_a} and {len_b} bytes."
                        ));
                        false
                    }
                    Err(e) => {
                        r.line(format!("FAILED  {e}"));
                        false
                    }
                }
            }),
            ShnOp::Cue => {
                let per_file = st.cue_per_file;
                let (join_name, out_dir) = (ops::sanitize_file_name(st.join_name.trim()), st.out_dir.clone());
                self.start(ctx, &title, move |r| {
                    let dir = out_dir.unwrap_or_else(|| files[0].parent().map(Path::to_path_buf).unwrap_or_default());
                    let res = (|| -> Result<(PathBuf, String), String> {
                        if per_file {
                            let names: Vec<String> = files
                                .iter()
                                .map(|f| f.file_name().unwrap_or_default().to_string_lossy().into_owned())
                                .collect();
                            let folder = files[0]
                                .parent()
                                .and_then(|d| d.canonicalize().ok())
                                .and_then(|d| d.file_name().map(|n| n.to_string_lossy().into_owned()))
                                .unwrap_or_else(|| "tracks".into());
                            Ok((dir.join(format!("{folder}.cue")), cue::generate_per_file(&names, &[])))
                        } else {
                            let mut lens = Vec::new();
                            for f in &files {
                                let i = audio::info(f).map_err(s)?;
                                if !i.format.is_cd_quality() {
                                    return Err(format!("{}: cue sheets need CD-quality audio", f.display()));
                                }
                                if i.data_len % SECTOR_BYTES != 0 {
                                    r.line(format!(
                                        "WARNING {} is not on a sector boundary (fix SBEs first)",
                                        f.display()
                                    ));
                                }
                                lens.push(i.data_len);
                            }
                            let text = cue::generate_joined(&format!("{join_name}.wav"), &lens, &[]);
                            Ok((dir.join(format!("{join_name}.cue")), text))
                        }
                    })();
                    let written = res.and_then(|(path, text)| {
                        taper_core::util::write_file_new_or_replacing(&path, false, text.as_bytes())
                            .map_err(|e| e.to_string())?;
                        Ok((path, text))
                    });
                    match written {
                        Ok((path, text)) => {
                            lines(&r, &text);
                            r.line(format!("OK      wrote {}", path.display()));
                            true
                        }
                        Err(e) => {
                            r.line(format!("FAILED  {e}"));
                            false
                        }
                    }
                });
            }
            ShnOp::Trim => {
                let (begin, end, sector) = (st.trim_begin, st.trim_end, st.trim_sector);
                self.start(ctx, &title, move |r| {
                    each(&r, &files, |f| {
                        let spec = spec(f);
                        let dest = spec.path_for(f, "-trimmed");
                        let (a, b) = ops::trim(f, &dest, begin, end, sector, &spec).map_err(s)?;
                        let fmt = audio::info(&dest).map_err(s)?.format;
                        Ok(format!(
                            "trimmed {} from the start, kept {}  -> {}",
                            format_length(a, fmt),
                            format_length(b - a, fmt),
                            dest.display()
                        ))
                    })
                });
            }
            ShnOp::Pad => {
                let begin = st.pad_begin;
                self.start(ctx, &title, move |r| {
                    each(&r, &files, |f| {
                        let spec = spec(f);
                        let dest = spec.path_for(f, "-padded");
                        let n = ops::pad(f, &dest, begin, &spec).map_err(s)?;
                        Ok(format!("added {n} bytes of silence  -> {}", dest.display()))
                    })
                });
            }
            ShnOp::Strip => {
                let spec = OutputSpec {
                    format: OutputFormat::Wav,
                    dir: self.shn.out_dir.clone(),
                    overwrite: false,
                    keep_meta: taper_core::bwf::KeepMeta::Drop,
                    ..base
                };
                self.start(ctx, &title, move |r| {
                    each(&r, &files, |f| {
                        let dest = spec.path_for(f, "-stripped");
                        ops::convert(f, &dest, &spec).map_err(s)?;
                        Ok(format!("-> {}", dest.display()))
                    })
                });
            }
        }
    }
}
