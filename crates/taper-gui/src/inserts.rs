//! Tools › Print case inserts: CD jewel case inserts, a DVD case wrap and
//! cassette and DAT J-cards for a show, saved as a PDF to print at home
//! and cut out. The band, date, venue and setlist come from Show info (or
//! an info file), with up to two pictures. The layout and the PDF are
//! [`taper_core::inserts`]; this draws the same layout as a preview.

use std::path::{Path, PathBuf};

use eframe::egui;
use taper_core::inserts::{self, Content, Font, Kind, Op, Page, Paper, Picture, Turn, PT};
use taper_core::project::Show as SavedShow;

use crate::help::HelpExt;
use crate::App;

/// Where the details and setlist come from.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum From {
    /// The Show info tab, with the Editor's tracks when there are any.
    #[default]
    ShowInfo,
    /// An info file of a finished show.
    InfoFile(Option<PathBuf>),
}

/// A picture as chosen, read once.
struct Loaded {
    path: PathBuf,
    picture: Result<Picture, String>,
    texture: Option<egui::TextureHandle>,
}

/// The section's state.
pub struct InsertsState {
    pub kinds: Vec<Kind>,
    pub paper: Paper,
    pub from: From,
    /// The front picture: Show info's album art until one is chosen here.
    pub picture: Option<PathBuf>,
    /// Whether `picture` was chosen here (else it follows the album art).
    pub picture_chosen: bool,
    /// The second picture, for the backs.
    pub picture2: Option<PathBuf>,
    loaded: [Option<Loaded>; 2],
    /// The preview's page.
    pub page: usize,
    /// The PDF last saved.
    pub saved: Option<PathBuf>,
    pub problem: Option<String>,
}

impl Default for InsertsState {
    fn default() -> Self {
        InsertsState {
            kinds: vec![Kind::CdFront, Kind::CdTray],
            paper: Paper::default(),
            from: From::default(),
            picture: None,
            picture_chosen: false,
            picture2: None,
            loaded: [None, None],
            page: 0,
            saved: None,
            problem: None,
        }
    }
}

impl InsertsState {
    /// Read picture `slot` when it changed; its preview texture too.
    fn load(&mut self, ctx: &egui::Context, slot: usize) {
        let path = if slot == 0 { self.picture.clone() } else { self.picture2.clone() };
        let same = match (&self.loaded[slot], &path) {
            (Some(l), Some(p)) => l.path == *p,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.loaded[slot] = path.map(|path| {
            let picture = inserts::load_picture(&path).map_err(|e| e.to_string());
            let texture = picture.as_ref().ok().map(|p| {
                let (w, h, rgba) = &p.preview;
                let img = egui::ColorImage::from_rgba_unmultiplied([*w as usize, *h as usize], rgba);
                ctx.load_texture(format!("insert-picture-{slot}"), img, egui::TextureOptions::LINEAR)
            });
            Loaded { path, picture, texture }
        });
    }

    fn picture(&self, slot: usize) -> Option<&Picture> {
        self.loaded[slot].as_ref().and_then(|l| l.picture.as_ref().ok())
    }
}

/// Pick a picture with the file dialog.
fn choose_picture() -> Option<PathBuf> {
    rfd::FileDialog::new().add_filter("Pictures (JPEG, PNG, GIF)", crate::art::IMAGE_EXTENSIONS).pick_file()
}

impl App {
    /// What goes on the inserts, from the chosen source.
    pub(crate) fn insert_content(&self) -> Result<Content, String> {
        match &self.inserts.from {
            From::ShowInfo => {
                // The Editor's tracks once a recording is open there.
                let open = self.editor.source_format().is_some();
                let tracks = if open { self.editor.planned_tracks() } else { Vec::new() };
                let info = self.show.info(self.current_profile(), &tracks, Default::default());
                Ok(if tracks.is_empty() {
                    Content::from_show(&SavedShow::from(&self.show), &info)
                } else {
                    Content::from_info(&info)
                })
            }
            From::InfoFile(None) => Err("Choose the info file.".into()),
            From::InfoFile(Some(p)) => std::fs::read(p)
                .map(|b| Content::from_info_file(&String::from_utf8_lossy(&b)))
                .map_err(|e| format!("{}: {e}", p.display())),
        }
    }

    pub(crate) fn inserts_section(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        ui.label(
            "Inserts for the cases of discs and tapes you trade or keep: the band, date, venue and setlist, \
             with a picture or two. They are laid out at their real sizes on plain paper: print the PDF at \
             100 % (actual size) and cut them out.",
        );
        let st = &mut self.inserts;
        ui.horizontal_wrapped(|ui| {
            ui.label("Print:").help("tools.inserts.kinds");
            for k in Kind::ALL {
                let mut on = st.kinds.contains(&k);
                if ui.checkbox(&mut on, k.label()).help("tools.inserts.kinds").changed() {
                    st.kinds.retain(|x| *x != k);
                    if on {
                        st.kinds.push(k);
                    }
                    st.page = 0;
                }
            }
        });
        ui.horizontal(|ui| {
            ui.label("Details and setlist from:").help("tools.inserts.from");
            let show = st.from == From::ShowInfo;
            if ui.radio(show, "Show info").help("tools.inserts.from").clicked() {
                st.from = From::ShowInfo;
            }
            if ui.radio(!show, "An info file").help("tools.inserts.from").clicked() && show {
                st.from = From::InfoFile(None);
            }
            if let From::InfoFile(p) = &mut st.from {
                let name = p.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "(none chosen)".into());
                ui.monospace(name);
                if ui.button("Choose…").help("tools.inserts.from").clicked() {
                    if let Some(f) = rfd::FileDialog::new().add_filter("Info file", &["txt"]).pick_file() {
                        *p = Some(f);
                    }
                }
            }
        });
        // The front picture follows Show info's album art until one is
        // chosen here.
        if !st.picture_chosen {
            st.picture.clone_from(&self.show.cover);
        }
        for slot in 0..2 {
            ui.horizontal(|ui| {
                let (label, key) = if slot == 0 {
                    ("Front picture:", "tools.inserts.picture")
                } else {
                    ("Second picture:", "tools.inserts.picture2")
                };
                ui.label(label).help(key);
                let path = if slot == 0 { &st.picture } else { &st.picture2 };
                match path {
                    Some(p) => {
                        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        ui.monospace(name).on_hover_text(p.display().to_string());
                        if slot == 0 && !st.picture_chosen {
                            ui.weak("(Show info's album art)");
                        }
                    }
                    None => {
                        ui.weak("none");
                    }
                }
                if ui.button("Choose…").help(key).clicked() {
                    if let Some(p) = choose_picture() {
                        if slot == 0 {
                            st.picture = Some(p);
                            st.picture_chosen = true;
                        } else {
                            st.picture2 = Some(p);
                        }
                    }
                }
                let set = if slot == 0 { st.picture.is_some() } else { st.picture2.is_some() };
                if set && crate::icons::remove(ui, "Leave this picture off").help(key).clicked() {
                    if slot == 0 {
                        st.picture = None;
                        st.picture_chosen = true;
                    } else {
                        st.picture2 = None;
                    }
                }
                if slot == 0 && st.picture_chosen && self.show.cover.is_some() && ui.button("Use album art").clicked() {
                    st.picture_chosen = false;
                }
            });
            st.load(ctx, slot);
            if let Some(Err(e)) = st.loaded[slot].as_ref().map(|l| &l.picture) {
                ui.colored_label(ui.visuals().error_fg_color, e);
            }
        }
        ui.horizontal(|ui| {
            let l = ui.label("Paper:").help("tools.inserts.paper");
            egui::ComboBox::from_id_salt("insert-paper")
                .selected_text(st.paper.label())
                .show_ui(ui, |ui| {
                    for p in [Paper::Letter, Paper::A4] {
                        ui.selectable_value(&mut st.paper, p, p.label());
                    }
                })
                .response
                .labelled_by(l.id)
                .help("tools.inserts.paper");
        });

        let content = self.insert_content();
        let st = &mut self.inserts;
        let content = match content {
            Ok(c) if c.is_empty() => {
                ui.weak("Nothing to print yet: fill in Show info (band, date, venue, setlist) or choose an info file.");
                return;
            }
            Ok(c) => c,
            Err(e) => {
                ui.weak(e);
                return;
            }
        };
        if st.kinds.is_empty() {
            ui.weak("Tick what to print.");
            return;
        }
        let sizes = [0, 1].map(|s| st.picture(s).map(|p| (p.width, p.height)));
        let pages = inserts::layout(&st.kinds, &content, sizes, st.paper);
        st.page = st.page.min(pages.len().saturating_sub(1));
        ui.horizontal(|ui| {
            if ui.button("Save PDF…").help("tools.inserts.save").clicked() {
                let name = format!(
                    "{}-inserts.pdf",
                    taper_core::util::safe_file_name(&[content.artist.as_str(), content.date.as_str()].join(" "), '_')
                        .trim()
                        .replace(' ', "_")
                );
                let mut dialog = rfd::FileDialog::new().add_filter("PDF", &["pdf"]).set_file_name(name);
                if let Some(dir) = default_folder(&st.from, self.info.folder.as_deref()) {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(path) = dialog.save_file() {
                    let pdf = inserts::pdf::write(&pages, [st.picture(0), st.picture(1)]);
                    match std::fs::write(&path, pdf) {
                        Ok(()) => {
                            self.status = format!("Saved {}", path.display());
                            st.saved = Some(path);
                            st.problem = None;
                        }
                        Err(e) => st.problem = Some(format!("{}: {e}", path.display())),
                    }
                }
            }
            if let Some(p) = st.saved.clone() {
                if ui.button("Open PDF").help("tools.inserts.save").clicked() {
                    if let Err(e) = crate::setlist_sources::open_with_system(&p, false) {
                        st.problem = Some(e.to_string());
                    }
                }
            }
            if pages.len() > 1 {
                ui.separator();
                for i in 0..pages.len() {
                    ui.selectable_value(&mut st.page, i, format!("Page {}", i + 1));
                }
            }
        });
        if let Some(e) = &st.problem {
            ui.colored_label(ui.visuals().error_fg_color, e);
        }
        ui.weak(format!(
            "{} tracks. Print at 100 % (actual size, not \u{201c}fit to page\u{201d}); cut on the solid lines, fold on the dashed ones.",
            content.tracks()
        ));
        if let Some(page) = pages.get(st.page) {
            let textures = [0, 1].map(|s| st.loaded[s].as_ref().and_then(|l| l.texture.as_ref()).map(|t| t.id()));
            preview(ui, page, textures);
        }
    }
}

/// The folder to offer for the PDF: the info file's, or the finished
/// show folder's.
fn default_folder(from: &From, info_folder: Option<&Path>) -> Option<PathBuf> {
    match from {
        From::InfoFile(Some(p)) => p.parent().map(Path::to_path_buf),
        _ => info_folder.map(Path::to_path_buf),
    }
}

/// Draw `page` as a sheet of paper, as wide as the panel allows. Text is
/// in the app's font, so it reads a little differently from the PDF's
/// Helvetica; positions and sizes are the same.
fn preview(ui: &mut egui::Ui, page: &Page, textures: [Option<egui::TextureId>; 2]) {
    let width = ui.available_width().min(if page.width > page.height { 760.0 } else { 560.0 });
    let k = width / page.width;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, page.height * k), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::WHITE);
    painter.rect_stroke(rect, 0.0, egui::Stroke::new(1.0, egui::Color32::from_gray(160)), egui::StrokeKind::Outside);
    let at = |x: f32, y: f32| rect.min + egui::vec2(x * k, y * k);
    let gray = |g: f32| egui::Color32::from_gray((g.clamp(0.0, 1.0) * 255.0) as u8);
    for op in &page.ops {
        match op {
            Op::Line { x1, y1, x2, y2, width, gray: g, dash } => {
                let stroke = egui::Stroke::new((width * PT * k).max(0.6), gray(*g));
                let pts = [at(*x1, *y1), at(*x2, *y2)];
                if *dash {
                    painter.extend(egui::Shape::dashed_line(&pts, stroke, 3.0 * PT * k, 2.0 * PT * k));
                } else {
                    painter.line_segment(pts, stroke);
                }
            }
            Op::Image { slot, x, y, w, h, uv } => {
                if let Some(Some(tex)) = textures.get(*slot) {
                    let r = egui::Rect::from_min_size(at(*x, *y), egui::vec2(w * k, h * k));
                    let uv = egui::Rect::from_min_max(egui::pos2(uv[0], uv[1]), egui::pos2(uv[2], uv[3]));
                    painter.image(*tex, r, uv, egui::Color32::WHITE);
                }
            }
            Op::Text { x, y, size, font, turn, gray: g, text } => {
                let px = size * PT * k;
                if px < 1.0 {
                    continue;
                }
                let mut job = egui::text::LayoutJob::single_section(
                    text.clone(),
                    egui::TextFormat {
                        font_id: egui::FontId::proportional(px),
                        color: if *font == Font::Bold { egui::Color32::BLACK } else { gray(*g) },
                        italics: *font == Font::Italic,
                        ..Default::default()
                    },
                );
                job.wrap.max_width = f32::INFINITY;
                let galley = painter.layout_job(job);
                // From the baseline to the galley's top, along the text's "up".
                let rise = px * 0.8;
                let (pos, angle) = match turn {
                    Turn::None => (at(*x, *y) - egui::vec2(0.0, rise), 0.0),
                    Turn::Up => (at(*x, *y) - egui::vec2(rise, 0.0), -std::f32::consts::FRAC_PI_2),
                    Turn::Down => (at(*x, *y) + egui::vec2(rise, 0.0), std::f32::consts::FRAC_PI_2),
                };
                painter.add(egui::epaint::TextShape::new(pos, galley, egui::Color32::BLACK).with_angle(angle));
            }
        }
    }
}
