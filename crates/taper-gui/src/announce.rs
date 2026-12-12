//! What a screen reader says on its own, without the focus moving: new
//! lines in the log and a running job's progress. They go into one status
//! line that's a polite live region (WCAG 2.2's Status Messages, 4.1.3),
//! so the screen reader reads each change when it's done speaking.

use eframe::egui;

/// At most this many new log lines are read at once; more are summed up.
const MAX_LINES: usize = 3;

#[derive(Default)]
pub struct Announcer {
    /// Log lines already read.
    seen: usize,
    /// The running job and the last tenth of it read (0 to 10).
    job: Option<(String, u32)>,
    /// What the status line says now.
    pub text: String,
}

impl Announcer {
    /// Takes in the log and the running job (its name and how much is
    /// done), and sets [`Announcer::text`] when there's something new.
    ///
    /// The log's own progress lines (indented) aren't read: the job's
    /// progress is, at each tenth done. Each job's "--- name" line reads as
    /// its name.
    pub fn update(&mut self, log: &[String], job: Option<(&str, Option<f32>)>) {
        if log.len() < self.seen {
            // Cleared.
            self.seen = 0;
        }
        let new: Vec<&str> = log[self.seen..]
            .iter()
            .filter(|l| !l.starts_with(char::is_whitespace))
            .map(|l| l.strip_prefix("--- ").unwrap_or(l).trim())
            .filter(|l| !l.is_empty())
            .collect();
        self.seen = log.len();
        let mut said = Vec::new();
        match new.len() {
            0 => {}
            n if n <= MAX_LINES => said.extend(new.iter().map(|l| l.to_string())),
            n => {
                said.push(format!("{n} new lines in the log, the last: {}", new[n - 1]));
            }
        }
        match job {
            Some((name, fraction)) => {
                let tenth = fraction.map_or(0, |f| (f * 10.0).floor() as u32);
                let was = self.job.as_ref().filter(|(n, _)| n == name).map(|(_, t)| *t);
                if was.is_some_and(|t| tenth > t) {
                    said.push(format!("{name} {}%", tenth * 10));
                }
                self.job = Some((name.to_string(), tenth));
            }
            None => self.job = None,
        }
        if !said.is_empty() {
            self.text = said.join(". ");
        }
    }

    /// The status line: no size and nothing drawn, only read (and taking
    /// no room from what's beside it).
    pub fn show(&self, ui: &mut egui::Ui) {
        let at = egui::Rect::from_min_size(ui.cursor().min, egui::Vec2::ZERO);
        let resp = ui.interact(at, ui.scope_id().with("announcer"), egui::Sense::hover());
        let text = self.text.clone();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Status, true, &text));
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_live(egui::accesskit::Live::Polite));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_new_lines_and_each_tenth_of_a_job() {
        let mut a = Announcer::default();
        let mut log = vec!["--- Render".to_string()];
        a.update(&log, Some(("Render", Some(0.0))));
        assert_eq!(a.text, "Render");
        // Progress lines in the log aren't read; the job's tenths are.
        log.push("        12% done".into());
        a.update(&log, Some(("Render", Some(0.12))));
        assert_eq!(a.text, "Render 10%");
        a.update(&log, Some(("Render", Some(0.19))));
        assert_eq!(a.text, "Render 10%", "nothing new");
        log.push("FAILED  01.flac: disk full".into());
        a.update(&log, Some(("Render", Some(0.31))));
        assert_eq!(a.text, "FAILED  01.flac: disk full. Render 30%");
        // A burst of lines is summed up.
        log.extend((1..=5).map(|i| format!("line {i}")));
        a.update(&log, None);
        assert_eq!(a.text, "5 new lines in the log, the last: line 5");
        // After Clear log, new lines are read from the top.
        a.update(&["Done".to_string()], None);
        assert_eq!(a.text, "Done");
    }
}
