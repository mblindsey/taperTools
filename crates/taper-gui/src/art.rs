//! The album art spot: a square that shows the chosen picture and takes one
//! dropped from Finder or Explorer, or picked with a click. Show info and
//! Edit tags each have one.
//!
//! Pictures dropped anywhere on the window arrive with the other dropped
//! files; [`App`](crate::App) passes them to the spot on the tab showing
//! (see [`is_image`]), since the window doesn't learn where a drop landed.

use std::path::{Path, PathBuf};

use eframe::egui;
use taper_core::tags::Cover;

use crate::help::HelpExt;
use crate::pick::FilterExt;

/// Extensions of the pictures album art can be.
pub const IMAGE_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif"];

/// Larger pictures are copied into every track, so they add up.
const LARGE_BYTES: u64 = 1024 * 1024;

/// Side of the square, in points.
const SIZE: f32 = 128.0;

/// The `file://` URI egui's loaders read `p` from. On Windows it must be
/// `file:///C:/...`: egui takes `file://C:\...` for a network (UNC) path,
/// and the picture never loads.
pub fn file_uri(p: &Path) -> String {
    if cfg!(windows) {
        format!("file:///{}", p.display().to_string().replace('\\', "/"))
    } else {
        format!("file://{}", p.display())
    }
}

/// Whether `p` looks like a picture to use as album art.
pub fn is_image(p: &Path) -> bool {
    taper_core::util::has_ext(p, IMAGE_EXTENSIONS)
}

/// Check that `p` is a picture album art can use (by its content, not its
/// name), ready to put in `cover`.
pub fn check(p: &Path) -> Result<PathBuf, String> {
    Cover::from_file(p).map(|_| p.to_path_buf()).map_err(|e| e.to_string())
}

/// Pick a picture with the file dialog.
fn choose() -> Option<PathBuf> {
    rfd::FileDialog::new().filter("Pictures (JPEG, PNG, GIF)", IMAGE_EXTENSIONS).pick_file()
}

/// The album art spot for `cover`. Returns a problem to show when a chosen
/// file isn't a picture TaperTools can embed.
pub fn spot(ui: &mut egui::Ui, cover: &mut Option<PathBuf>, help_key: &str) -> Option<String> {
    let mut problem = None;
    ui.horizontal(|ui| {
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(SIZE, SIZE), egui::Sense::click());
        let resp = resp.help(help_key).on_hover_cursor(egui::CursorIcon::PointingHand);
        // Highlight while a picture is being dragged over the window.
        let dragging = ui.ctx().input(|i| i.raw.hovered_files.iter().any(|f| f.path.as_deref().is_some_and(is_image)));
        let v = ui.visuals();
        let stroke = if dragging {
            egui::Stroke::new(2.0, v.selection.stroke.color)
        } else if resp.hovered() {
            v.widgets.hovered.bg_stroke
        } else {
            v.widgets.inactive.bg_stroke
        };
        let fill = if dragging { v.selection.bg_fill.gamma_multiply(0.3) } else { v.extreme_bg_color };
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, fill);
        match cover {
            Some(p) if !dragging => {
                let uri = file_uri(p);
                egui::Image::new(uri)
                    .maintain_aspect_ratio(true)
                    .fit_to_exact_size(rect.size() - egui::vec2(8.0, 8.0))
                    .corner_radius(4.0)
                    .paint_at(ui, rect.shrink(4.0));
            }
            _ => {
                let text =
                    if dragging { "Drop to use\nas album art" } else { "Drop a picture\nhere, or click\nto choose" };
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    text,
                    egui::FontId::proportional(13.0),
                    if dragging { v.strong_text_color() } else { v.weak_text_color() },
                );
            }
        }
        painter.rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);
        if resp.clicked() {
            if let Some(p) = choose() {
                match check(&p) {
                    Ok(p) => set(ui.ctx(), cover, Some(p)),
                    Err(e) => problem = Some(e),
                }
            }
        }

        ui.vertical(|ui| {
            match cover.as_ref() {
                Some(p) => {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.label(name).on_hover_text(p.display().to_string());
                    let bytes = std::fs::metadata(p).map(|m| m.len()).ok();
                    match bytes {
                        Some(b) => {
                            ui.weak(format!("{} KB", b.div_ceil(1024)));
                            if b > LARGE_BYTES {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    "Large: it's copied into every track.\n500 KB or less is plenty.",
                                );
                            }
                        }
                        None => {
                            ui.colored_label(ui.visuals().error_fg_color, "File not found");
                        }
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Change…").help(help_key).clicked() {
                            if let Some(p) = choose() {
                                match check(&p) {
                                    Ok(p) => set(ui.ctx(), cover, Some(p)),
                                    Err(e) => problem = Some(e),
                                }
                            }
                        }
                        if crate::icons::remove(ui, "Take this picture off (the file stays on disk)")
                            .help(help_key)
                            .clicked()
                        {
                            set(ui.ctx(), cover, None);
                        }
                    });
                }
                None => {
                    ui.weak("No album art");
                }
            }
            ui.weak("JPEG, PNG or GIF");
        });
    });
    problem
}

/// Change the picture, dropping the old one's preview so an edited file
/// with the same name shows its new content.
pub fn set(ctx: &egui::Context, cover: &mut Option<PathBuf>, new: Option<PathBuf>) {
    if let Some(old) = cover.take() {
        ctx.forget_image(&file_uri(&old));
    }
    *cover = new;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_recognised_by_extension() {
        assert!(is_image(Path::new("poster.JPG")));
        assert!(is_image(Path::new("/x/ticket.png")));
        assert!(!is_image(Path::new("t01.flac")));
        assert!(!is_image(Path::new("cover.webp")));
    }

    #[test]
    fn file_uris_egui_can_load() {
        if cfg!(windows) {
            assert_eq!(file_uri(Path::new(r"D:\a\IMG_2041.JPG")), "file:///D:/a/IMG_2041.JPG");
        } else {
            assert_eq!(file_uri(Path::new("/tmp/IMG_2041.JPG")), "file:///tmp/IMG_2041.JPG");
        }
    }

    #[test]
    fn check_looks_at_the_content() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("fake.jpg");
        std::fs::write(&fake, b"not a picture").unwrap();
        assert!(check(&fake).is_err());
        let real = dir.path().join("real.jpg");
        std::fs::write(&real, [0xFF, 0xD8, 0xFF, 0xE0, 0, 0]).unwrap();
        assert_eq!(check(&real).unwrap(), real);
    }
}
