//! Show info's Photos: the show's photos (stage, band, ticket, rig), one of
//! them the cover. The cover is every track's album art and the case
//! insert's front picture; Render writes it into the show folder as
//! `<name>_cover.jpg`, the picture archive.org shows next to its player,
//! and the others as `<name>_photo01.jpg` and on (see
//! [`taper_core::upload::photos::write_show_photos`]).
//!
//! Photos dropped on the window (except on the Upload and Tools tabs) join
//! the list; the first becomes the cover when there is none.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;
use taper_core::upload::photos::{self, Kind};

use crate::help::HelpExt;
use crate::pick::FilterExt;

/// Side of a thumbnail, in points.
const SIZE: f32 = 112.0;

/// Previews of HEIC photos, which egui can't load: converted to JPEG on
/// a thread of their own, once each.
#[derive(Clone, Default)]
pub(crate) struct Thumbs(Arc<Mutex<HashMap<PathBuf, Thumb>>>);

#[derive(Clone)]
enum Thumb {
    Loading,
    Ready(Arc<[u8]>),
    Failed,
}

impl Thumbs {
    /// The image to show for `p`, or `None` while there's nothing to show.
    fn image(&self, ctx: &egui::Context, p: &Path) -> Option<egui::Image<'static>> {
        if !matches!(Kind::of_file(p), Ok(Kind::Heif)) {
            return Some(egui::Image::new(crate::art::file_uri(p)));
        }
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(p).cloned() {
            Some(Thumb::Ready(b)) => Some(egui::Image::from_bytes(format!("bytes://heic/{}.jpg", p.display()), b)),
            Some(Thumb::Loading | Thumb::Failed) => None,
            None => {
                map.insert(p.to_path_buf(), Thumb::Loading);
                let p_key = p.to_path_buf();
                let (all, p, ctx) = (self.0.clone(), p.to_path_buf(), ctx.clone());
                // HEVC decoding takes more stack than a thread's default
                // (Windows' especially), above all in debug builds.
                let spawned =
                    std::thread::Builder::new().name("heic-preview".into()).stack_size(16 << 20).spawn(move || {
                        let opts = photos::Options { remove_location: true, shrink: true };
                        let t = match photos::prepare(&p, opts) {
                            Ok(r) => Thumb::Ready(r.data.into()),
                            Err(_) => Thumb::Failed,
                        };
                        all.lock().unwrap_or_else(|e| e.into_inner()).insert(p, t);
                        ctx.request_repaint();
                    });
                if spawned.is_err() {
                    map.insert(p_key, Thumb::Failed);
                }
                None
            }
        }
    }
}

/// Whether `p` looks like a show photo (JPEG, HEIC, PNG or GIF).
pub(crate) fn is_photo(p: &Path) -> bool {
    taper_core::util::has_ext(p, photos::PHOTO_EXTENSIONS)
}

/// Add `paths` to the show's photos: the first becomes the cover when
/// there is none. Returns the files that aren't photos TaperTools can use.
pub(crate) fn add(cover: &mut Option<PathBuf>, list: &mut Vec<PathBuf>, paths: Vec<PathBuf>) -> Vec<String> {
    let mut problems = Vec::new();
    for p in paths {
        if let Err(e) = photos::prepared_ext(&p) {
            problems.push(e.to_string());
            continue;
        }
        if cover.as_ref() == Some(&p) || list.contains(&p) {
            continue;
        }
        if cover.is_none() {
            *cover = Some(p);
        } else {
            list.push(p);
        }
    }
    problems
}

/// What a click in the strip asked for.
enum Action {
    MakeCover(usize),
    Remove(Option<usize>),
}

/// The Photos strip on Show info: the cover first, then the other photos,
/// then a square to add more. `base` names them as Render will. Returns
/// problems with photos picked here.
pub(crate) fn strip(
    ui: &mut egui::Ui,
    cover: &mut Option<PathBuf>,
    list: &mut Vec<PathBuf>,
    thumbs: &Thumbs,
    base: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    let mut action = None;
    let dragging = ui.ctx().input(|i| i.raw.hovered_files.iter().any(|f| f.path.as_deref().is_some_and(is_photo)));
    ui.horizontal_wrapped(|ui| {
        let all: Vec<(Option<usize>, PathBuf)> = cover
            .iter()
            .map(|c| (None, c.clone()))
            .chain(list.iter().cloned().enumerate().map(|(i, p)| (Some(i), p)))
            .collect();
        for (n, (i, p)) in all.into_iter().enumerate() {
            ui.vertical(|ui| {
                ui.set_width(SIZE);
                let (rect, resp) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::hover());
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let size = std::fs::metadata(&p).map(|m| m.len());
                resp.on_hover_text(format!(
                    "{}\n{}",
                    p.display(),
                    size.as_ref()
                        .map(|b| format!("{} KB", b.div_ceil(1024)))
                        .unwrap_or_else(|_| "File not found".into())
                ));
                let v = ui.visuals();
                ui.painter().rect_filled(rect, 6.0, v.extreme_bg_color);
                match thumbs.image(ui.ctx(), &p) {
                    Some(img) if size.is_ok() => img
                        .maintain_aspect_ratio(true)
                        .fit_to_exact_size(rect.size() - egui::vec2(8.0, 8.0))
                        .corner_radius(4.0)
                        .paint_at(ui, rect.shrink(4.0)),
                    _ => {
                        let text = if size.is_err() { "File not found" } else { "…" };
                        ui.painter().text(
                            rect.center(),
                            egui::Align2::CENTER_CENTER,
                            text,
                            egui::FontId::proportional(13.0),
                            if size.is_err() { v.error_fg_color } else { v.weak_text_color() },
                        );
                    }
                }
                let stroke = if i.is_none() {
                    egui::Stroke::new(2.0, v.selection.stroke.color)
                } else {
                    v.widgets.inactive.bg_stroke
                };
                ui.painter().rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
                ui.add(egui::Label::new(egui::RichText::new(name).small()).truncate());
                ui.horizontal(|ui| {
                    match i {
                        None => {
                            ui.label(egui::RichText::new("Cover").strong()).help("show.cover");
                        }
                        Some(k) => {
                            if ui.small_button("Make cover").help("show.cover").clicked() {
                                action = Some(Action::MakeCover(k));
                            }
                        }
                    }
                    let what = if n == 0 && i.is_none() {
                        "Take the cover off (the file stays on disk)"
                    } else {
                        "Take this photo off (the file stays on disk)"
                    };
                    if crate::icons::remove(ui, what).help("show.photos").clicked() {
                        action = Some(Action::Remove(i));
                    }
                });
            });
        }

        // The square to add more.
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::click());
        let resp = resp.help("show.photos").on_hover_cursor(egui::CursorIcon::PointingHand);
        let v = ui.visuals();
        let stroke = if dragging {
            egui::Stroke::new(2.0, v.selection.stroke.color)
        } else if resp.hovered() {
            v.widgets.hovered.bg_stroke
        } else {
            v.widgets.inactive.bg_stroke
        };
        let fill = if dragging { v.selection.bg_fill.gamma_multiply(0.3) } else { v.faint_bg_color };
        ui.painter().rect_filled(rect, 6.0, fill);
        ui.painter().rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
        let text = if dragging {
            "Drop to add\nto the photos"
        } else if cover.is_none() {
            "Drop photos\nhere, or click\nto choose"
        } else {
            "Drop more\nhere, or click\nto choose"
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::proportional(13.0),
            if dragging { v.strong_text_color() } else { v.weak_text_color() },
        );
        if resp.clicked() {
            if let Some(picked) =
                rfd::FileDialog::new().filter("Photos (JPEG, HEIC, PNG, GIF)", photos::PHOTO_EXTENSIONS).pick_files()
            {
                problems = add(cover, list, picked);
            }
        }
    });

    match action {
        Some(Action::MakeCover(k)) => {
            let new = list.remove(k);
            if let Some(old) = cover.replace(new) {
                list.insert(0, old);
            }
        }
        Some(Action::Remove(None)) => {
            // The next photo becomes the cover.
            *cover = (!list.is_empty()).then(|| list.remove(0));
        }
        Some(Action::Remove(Some(k))) => {
            list.remove(k);
        }
        None => {}
    }

    let base = photos::safe_base(base);
    if cover.is_none() {
        ui.weak(
            "Photos from the show (the stage, the band, the ticket), straight from your phone: JPEG and HEIC are \
             both fine. The one you make the cover is every track's album art.",
        );
    } else {
        ui.weak(format!(
            "The cover is every track's album art and the case insert's front picture. Render writes it into the \
             show folder as {base}_cover.jpg, the picture archive.org shows next to its player, and the others as \
             {base}_photo01.jpg and on (see Render › Show photos)."
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(path: &Path) {
        image::RgbImage::from_pixel(8, 6, image::Rgb([10, 20, 30])).save(path).unwrap();
    }

    #[test]
    fn the_first_photo_added_is_the_cover() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b, c) = (dir.path().join("a.jpg"), dir.path().join("b.JPG"), dir.path().join("c.jpeg"));
        for p in [&a, &b, &c] {
            jpeg(p);
        }
        let fake = dir.path().join("fake.heic");
        std::fs::write(&fake, b"not a photo").unwrap();
        let (mut cover, mut list) = (None, Vec::new());
        let problems = add(&mut cover, &mut list, vec![a.clone(), b.clone(), fake, a.clone()]);
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert_eq!((cover.as_ref(), list.as_slice()), (Some(&a), [b.clone()].as_slice()));
        add(&mut cover, &mut list, vec![c.clone(), b.clone()]);
        assert_eq!((cover.as_ref(), list.as_slice()), (Some(&a), [b, c].as_slice()));
        assert!(is_photo(Path::new("IMG_0001.HEIC")) && !is_photo(Path::new("t01.flac")));
    }
}
