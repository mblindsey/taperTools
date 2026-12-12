//! Text sizes, bold type and the main button: what makes the workflow
//! readable at a glance.
//!
//! - Page titles (each tab's name at the top) are 18 px **bold**, section
//!   titles 15 px **bold**, ordinary text and buttons 14 px, and code and
//!   paths 13 px.
//! - Every button, tick box and menu is at least 24 px tall (WCAG 2.2
//!   2.5.8 Target Size (Minimum)).
//! - Each workflow tab has one main button, filled with the theme's
//!   highlight colour and in bold, at the bottom right ([`primary`]).
//!
//! egui draws "strong" text only brighter, so the bold weight is a font
//! of its own: Ubuntu Bold, from the same family and under the same
//! Ubuntu Font Licence 1.0 as the Ubuntu Light egui already uses (see
//! THIRD_PARTY_NOTICES.md).

use eframe::egui::{self, FontFamily, FontId, RichText, TextStyle};

/// Ubuntu Bold (Canonical, Ubuntu Font Licence 1.0), from Google Fonts'
/// `ufl/ubuntu` folder.
const UBUNTU_BOLD: &[u8] = include_bytes!("../assets/fonts/Ubuntu-Bold.ttf");

/// The page title size (each tab's name at the top).
pub const TITLE: f32 = 18.0;
/// A section title's size.
pub const SECTION: f32 = 15.0;
/// Ordinary text and buttons.
pub const BODY: f32 = 14.0;
/// Code, paths and the log.
pub const MONO: f32 = 13.0;
/// The smallest height of a button, tick box or menu (WCAG 2.5.8).
pub const TARGET: f32 = 24.0;

/// The bold font family.
pub fn bold_family() -> FontFamily {
    FontFamily::Name("bold".into())
}

/// `text` in bold, at the ordinary size.
pub fn bold(text: impl Into<String>) -> RichText {
    RichText::new(text).family(bold_family())
}

/// A section title: 15 px bold.
pub fn section(text: impl Into<String>) -> RichText {
    RichText::new(text).font(FontId::new(SECTION, bold_family()))
}

/// Adds the bold font and sets the sizes. Called once a frame; does its
/// work once.
pub fn install(ctx: &egui::Context) {
    let id = egui::Id::unique("typography-installed");
    if ctx.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
        return;
    }
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("ubuntu-bold".into(), egui::FontData::from_static(UBUNTU_BOLD).into());
    // Bold text falls back to the ordinary fonts for what Ubuntu Bold
    // hasn't got (emoji and symbols).
    let mut bold = vec!["ubuntu-bold".to_string()];
    bold.extend(fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());
    fonts.families.insert(bold_family(), bold);
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(sizes);
    ctx.data_mut(|d| d.insert_temp(id, true));
}

/// The text sizes and the smallest target size.
fn sizes(style: &mut egui::Style) {
    use FontFamily::{Monospace, Proportional};
    style.text_styles = [
        (TextStyle::Heading, FontId::new(TITLE, bold_family())),
        (TextStyle::Body, FontId::new(BODY, Proportional)),
        (TextStyle::Button, FontId::new(BODY, Proportional)),
        (TextStyle::Monospace, FontId::new(MONO, Monospace)),
        (TextStyle::Small, FontId::new(11.0, Proportional)),
    ]
    .into();
    style.spacing.interact_size.y = TARGET;
}

/// egui's own smaller sizes, for the mixer strips and the Editor's track
/// headers: hand-laid-out controls, packed like a mixing desk's, whose
/// geometry is fixed in pixels (see `mixer.rs`). Everything else in the
/// app uses the sizes above.
pub fn compact(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    let plain = egui::Style::default();
    style.text_styles = plain.text_styles;
    style.spacing.interact_size.y = plain.spacing.interact_size.y;
}

/// The tab's main button: filled with the highlight colour, in bold, and
/// at least 24 px tall. The selection colours it uses are checked for
/// 4.5:1 contrast in both standard themes (`theme::standard_meets_aa`).
pub fn primary(ui: &mut egui::Ui, enabled: bool, text: &str) -> egui::Response {
    let sel = ui.visuals().selection;
    let label = bold(text).color(sel.stroke.color);
    ui.add_enabled(enabled, egui::Button::new(label).fill(sel.bg_fill).min_size(egui::vec2(120.0, TARGET + 6.0)))
}
