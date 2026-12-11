//! Setting up the mixer's tracks for a multi-source show: FX groups
//! (tracks that share one plugin chain), stereo tracks joined from two mono
//! ones and split back, and tracks heard as mono. Pick tracks by clicking
//! their lane headers or mixer strips (Ctrl or Cmd adds one, Shift a run),
//! then right-click for the menu here.
//!
//! None of this changes a file: it is how the tracks are mixed, kept in the
//! project and applied when you render.

use eframe::egui;
use taper_core::effects::{FxGroup, Mixer, Track};

use crate::help::HelpExt;
use crate::processing::{FxTarget, ProcessState};

/// What the tracks' menu asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackOp {
    Group,
    Ungroup,
    Join,
    Split,
    Mono(bool),
    SelectAll,
}

/// Whether every channel of an `n_ch`-channel recording is in exactly one
/// track, and no track uses a channel it doesn't have.
pub(crate) fn fit(tracks: &[Track], n_ch: usize) -> bool {
    let mut seen = vec![false; n_ch];
    for c in tracks.iter().flat_map(|t| t.channels()) {
        match seen.get_mut(c) {
            Some(s) if !*s => *s = true,
            _ => return false,
        }
    }
    !tracks.is_empty() && seen.iter().all(|&s| s)
}

/// A click on track `i`'s lane header or strip: picks it alone, or with
/// Ctrl/Cmd adds or removes it, or with Shift picks the run from the last
/// one clicked.
pub(crate) fn click(p: &mut ProcessState, i: usize, m: egui::Modifiers) {
    if m.shift {
        let from = p.anchor.unwrap_or(i);
        let (a, b) = (from.min(i), from.max(i));
        if !m.command {
            p.selected.clear();
        }
        p.selected.extend(a..=b);
    } else if m.command {
        if !p.selected.remove(&i) {
            p.selected.insert(i);
        }
        p.anchor = Some(i);
    } else {
        let only = p.selected.len() == 1 && p.selected.contains(&i);
        p.selected.clear();
        if !only {
            p.selected.insert(i);
        }
        p.anchor = Some(i);
    }
}

/// A right-click on track `i`: the menu is for the picked tracks, so a
/// track that isn't picked yet becomes the only one.
pub(crate) fn right_click(p: &mut ProcessState, i: usize) {
    if !p.selected.contains(&i) {
        p.selected.clear();
        p.selected.insert(i);
        p.anchor = Some(i);
    }
}

fn picked(p: &ProcessState) -> Vec<usize> {
    p.selected.iter().copied().filter(|&i| i < p.tracks.len()).collect()
}

/// The tracks' right-click menu, for the picked tracks. Items that don't
/// apply are greyed out and say why.
pub(crate) fn menu(ui: &mut egui::Ui, p: &ProcessState) -> Option<TrackOp> {
    let sel = picked(p);
    let ts: Vec<&Track> = sel.iter().map(|&i| &p.tracks[i]).collect();
    let mut op = None;
    let heading = match sel.as_slice() {
        [i] => format!("Track {} {}", p.tracks[*i].channel_text(), p.labels.get(*i).map_or("", |l| l.as_str())),
        many => format!("{} tracks picked", many.len()),
    };
    ui.label(egui::RichText::new(heading.trim()).strong());
    ui.separator();

    let one_group = ts.first().and_then(|t| t.group).filter(|g| ts.iter().all(|t| t.group == Some(*g)));
    let r = ui
        .add_enabled(ts.len() >= 2 && one_group.is_none(), egui::Button::new("Group: share one FX chain"))
        .on_disabled_hover_text(if ts.len() < 2 {
            "Pick two or more tracks first: Ctrl-click (Cmd-click on a Mac) or Shift-click their names."
        } else {
            "These tracks already share one FX chain."
        })
        .help("tracks.group");
    if r.clicked() {
        op = Some(TrackOp::Group);
    }
    let r = ui
        .add_enabled(ts.iter().any(|t| t.group.is_some()), egui::Button::new("Ungroup"))
        .on_disabled_hover_text("None of these tracks is in a group.")
        .help("tracks.ungroup");
    if r.clicked() {
        op = Some(TrackOp::Ungroup);
    }
    ui.separator();
    let two_mono = ts.len() == 2 && ts.iter().all(|t| !t.is_stereo());
    let r = ui
        .add_enabled(two_mono, egui::Button::new("Join into one stereo track"))
        .on_disabled_hover_text("Pick two one-channel tracks, usually a pair's left and right.")
        .help("tracks.join");
    if r.clicked() {
        op = Some(TrackOp::Join);
    }
    let r = ui
        .add_enabled(ts.iter().any(|t| t.is_stereo()), egui::Button::new("Split into L and R tracks"))
        .on_disabled_hover_text("Only a stereo track can be split.")
        .help("tracks.split");
    if r.clicked() {
        op = Some(TrackOp::Split);
    }
    ui.separator();
    let all_mono = !ts.is_empty() && ts.iter().all(|t| t.mono);
    let (text, on) = if all_mono { ("Undo mono", false) } else { ("Make mono", true) };
    let r = ui.add_enabled(!ts.is_empty(), egui::Button::new(text)).help("tracks.mono");
    if r.clicked() {
        op = Some(TrackOp::Mono(on));
    }
    ui.separator();
    if ui.button("Pick all tracks").help("tracks.pick").clicked() {
        op = Some(TrackOp::SelectAll);
    }
    if op.is_some() {
        ui.close();
    }
    op
}

/// Do `op` on the picked tracks, for a recording of `n_ch` channels. The
/// answer is a line for the Editor's status.
pub(crate) fn apply(p: &mut ProcessState, op: TrackOp, n_ch: usize) -> String {
    let msg = match op {
        TrackOp::Group => group(p),
        TrackOp::Ungroup => ungroup(p),
        TrackOp::Join => join(p),
        TrackOp::Split => split(p),
        TrackOp::Mono(on) => set_mono(p, on, n_ch),
        TrackOp::SelectAll => {
            p.selected = (0..p.tracks.len()).collect();
            return String::new();
        }
    };
    p.mixer_on = true;
    msg
}

/// "1+2 SBD", or "Ch 3" for a track with no label.
fn name(p: &ProcessState, i: usize) -> String {
    let t = &p.tracks[i];
    match p.labels.get(i).map(|l| l.trim()).filter(|l| !l.is_empty()) {
        Some(l) => format!("{} {l}", t.channel_text()),
        None => format!("Ch {}", t.channel_text()),
    }
}

fn and_list(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Put the picked tracks in one FX group. A group one of them is in
/// already takes the others; otherwise a new group takes the chain of the
/// first track that has one. The others' own plugins are set aside (kept,
/// but not run) until they leave the group.
fn group(p: &mut ProcessState) -> String {
    let sel = picked(p);
    if sel.len() < 2 {
        return String::new();
    }
    let g = match sel.iter().find_map(|&i| p.tracks[i].group).filter(|&g| g < p.groups.len()) {
        Some(g) => g,
        None => {
            let from = sel.iter().copied().find(|&i| !p.tracks[i].plugins.is_empty());
            let (plugins, fx_bypass) = match from {
                Some(i) => (std::mem::take(&mut p.tracks[i].plugins), std::mem::take(&mut p.tracks[i].fx_bypass)),
                None => (Vec::new(), false),
            };
            p.groups.push(FxGroup { name: new_group_name(&p.groups), plugins, fx_bypass });
            p.groups.len() - 1
        }
    };
    let aside: Vec<String> = sel
        .iter()
        .filter(|&&i| p.tracks[i].group != Some(g) && !p.tracks[i].plugins.is_empty())
        .map(|&i| name(p, i))
        .collect();
    for &i in &sel {
        p.tracks[i].group = Some(g);
    }
    let names: Vec<String> = sel.iter().map(|&i| name(p, i)).collect();
    let gname = p.groups[g].name.clone();
    drop_empty_groups(p);
    let mut msg = format!("{gname}: {} share one FX chain (FX on any of them opens it)", and_list(&names));
    if !aside.is_empty() {
        msg += &format!("; the own plugins of {} are set aside until you ungroup", and_list(&aside));
    }
    msg
}

/// "Group 1", or the next number no group has.
fn new_group_name(groups: &[FxGroup]) -> String {
    (1..).map(|n| format!("Group {n}")).find(|n| !groups.iter().any(|g| &g.name == n)).unwrap_or_default()
}

/// Take the picked tracks out of their groups. A track gets its own
/// plugins back, or a copy of the group's when it had none, so it sounds
/// the same.
fn ungroup(p: &mut ProcessState) -> String {
    let sel = picked(p);
    let mut names = Vec::new();
    for &i in &sel {
        let Some(g) = p.tracks[i].group.take() else { continue };
        if p.tracks[i].plugins.is_empty() {
            if let Some(group) = p.groups.get(g) {
                p.tracks[i].plugins = group.plugins.clone();
                p.tracks[i].fx_bypass = group.fx_bypass;
            }
        }
        names.push(name(p, i));
    }
    drop_empty_groups(p);
    p.clear_track_live();
    if names.is_empty() {
        return String::new();
    }
    format!("Ungrouped {}: each has its own FX chain again", and_list(&names))
}

/// Remove groups no track is in, and number the rest again.
pub(crate) fn drop_empty_groups(p: &mut ProcessState) {
    let used: Vec<bool> = (0..p.groups.len()).map(|g| p.tracks.iter().any(|t| t.group == Some(g))).collect();
    if used.iter().all(|&u| u) {
        return;
    }
    let mut new_index = Vec::new();
    let mut n = 0;
    for &u in &used {
        new_index.push(u.then_some(n));
        n += u as usize;
    }
    let mut k = 0;
    p.groups.retain(|_| {
        k += 1;
        used[k - 1]
    });
    for t in &mut p.tracks {
        t.group = t.group.and_then(|g| new_index.get(g).copied().flatten());
    }
    if let Some(FxTarget::Group(g)) = p.fx_open {
        p.fx_open = new_index.get(g).copied().flatten().map(FxTarget::Group);
    }
    p.reset_group_live();
}

/// A name for two tracks joined into one: what their names have in common
/// when the rest says left and right ("Omni L" and "Omni R" make "Omni"),
/// otherwise both.
fn joined_name(a: &str, b: &str) -> String {
    let side = |s: &str| {
        let s = s.trim_matches(|c: char| c.is_whitespace() || "-_.()[]".contains(c)).to_ascii_lowercase();
        matches!(s.as_str(), "l" | "r" | "left" | "right" | "lt" | "rt")
    };
    let common = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let cut = a.char_indices().nth(common).map_or(a.len(), |(i, _)| i);
    // Back to a word boundary, so "Left"/"Right" don't share an "L".
    let prefix = &a[..cut];
    let prefix = match prefix.rfind(|c: char| c.is_whitespace() || "-_.([".contains(c)) {
        Some(i) if cut < a.len() || cut < b.len() => &a[..i],
        _ => prefix,
    };
    let rest_a = &a[prefix.len()..];
    let rest_b = &b[prefix.len().min(b.len())..];
    let base = prefix.trim_end_matches(|c: char| c.is_whitespace() || "-_.([".contains(c)).trim();
    if !base.is_empty() && side(rest_a) && side(rest_b) {
        return base.to_string();
    }
    match (a.trim(), b.trim()) {
        ("", "") => String::new(),
        (x, "") | ("", x) => x.to_string(),
        (x, y) => format!("{x} + {y}"),
    }
}

/// Join the two picked mono tracks into one stereo track: the one on the
/// lower channel is its left. It keeps the left track's settings (or the
/// right one's EQ, plugins and group, where the left has none).
fn join(p: &mut ProcessState) -> String {
    let sel = picked(p);
    let [a, b] = sel.as_slice() else { return String::new() };
    let (a, b) = if p.tracks[*a].channel <= p.tracks[*b].channel { (*a, *b) } else { (*b, *a) };
    if p.tracks[a].is_stereo() || p.tracks[b].is_stereo() {
        return String::new();
    }
    let before = format!("{} and {}", name(p, a), name(p, b));
    let right = p.tracks.remove(b);
    let right_label = if b < p.labels.len() { p.labels.remove(b) } else { String::new() };
    let a = if b < a { a - 1 } else { a };
    let t = &mut p.tracks[a];
    t.right = Some(right.channel);
    t.pan = Some(0.0);
    t.mono = false;
    if t.eq.is_empty() {
        t.eq = right.eq;
    }
    if t.plugins.is_empty() && t.group.is_none() {
        t.plugins = right.plugins;
        t.fx_bypass = right.fx_bypass;
    }
    if t.group.is_none() {
        t.group = right.group;
    }
    if let Some(l) = p.labels.get_mut(a) {
        *l = joined_name(l, &right_label);
    }
    p.selected = [a].into();
    p.anchor = Some(a);
    after_tracks_changed(p);
    format!("Joined {before} into one stereo track: its EQ and plugins hear left and right together")
}

/// Split each picked stereo track into a left and a right track, side by
/// side, each with the stereo track's settings (its plugins copied).
fn split(p: &mut ProcessState) -> String {
    let sel = picked(p);
    let mut names = Vec::new();
    let mut picked_now = std::collections::BTreeSet::new();
    // From the end, so the indexes before stay put.
    for &i in sel.iter().rev() {
        let Some(r) = p.tracks[i].right else {
            picked_now.insert(i);
            continue;
        };
        names.push(name(p, i));
        let t = &mut p.tracks[i];
        t.right = None;
        let (pl, pr) = if t.mono { (0.0, 0.0) } else { (-1.0, 1.0) };
        t.pan = Some(pl);
        let right = Track { channel: r, pan: Some(pr), ..t.clone() };
        p.tracks.insert(i + 1, right);
        let base = p.labels.get(i).cloned().unwrap_or_default();
        let base = base.trim();
        let (ln, rn) =
            if base.is_empty() { (String::new(), String::new()) } else { (format!("{base} L"), format!("{base} R")) };
        if i < p.labels.len() {
            p.labels[i] = ln;
            p.labels.insert(i + 1, rn);
        }
        // The picks so far are all after this one: they move down one.
        picked_now = picked_now.into_iter().map(|j| j + 1).collect();
        picked_now.extend([i, i + 1]);
    }
    if names.is_empty() {
        return String::new();
    }
    p.selected = picked_now;
    p.anchor = p.selected.first().copied();
    after_tracks_changed(p);
    names.reverse();
    format!("Split {} into L and R tracks, each with its own copy of the plugins", and_list(&names))
}

/// Hear the picked tracks as mono (a stereo track's two channels averaged
/// into one), in the centre; or put them back as they were.
fn set_mono(p: &mut ProcessState, on: bool, n_ch: usize) -> String {
    let sel = picked(p);
    for &i in &sel {
        let t = &mut p.tracks[i];
        t.mono = on;
        t.pan = Some(if on || t.is_stereo() { 0.0 } else { Mixer::default_pan(t.channel, n_ch) });
    }
    let names: Vec<String> = sel.iter().map(|&i| name(p, i)).collect();
    if on {
        format!("{} heard as mono, in the centre", and_list(&names))
    } else {
        format!("{} back as recorded", and_list(&names))
    }
}

/// After tracks were joined or split: their live plugins and open FX
/// window belonged to the old tracks.
fn after_tracks_changed(p: &mut ProcessState) {
    p.clear_track_live();
    if matches!(p.fx_open, Some(FxTarget::Track(_))) {
        p.fx_open = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(tracks: Vec<Track>, labels: &[&str]) -> ProcessState {
        let mut p = ProcessState::default();
        p.tracks = tracks;
        p.labels = labels.iter().map(|l| l.to_string()).collect();
        p
    }

    fn slot(id: &str) -> taper_core::plugins::PluginSlot {
        taper_core::plugins::PluginSlot::new(taper_core::plugins::PluginInfo {
            format: taper_core::plugins::Format::Clap,
            path: Default::default(),
            id: id.into(),
            name: id.into(),
            vendor: String::new(),
            category: String::new(),
        })
    }

    /// A matrix: soundboard, cardioids and omnis, each a stereo pair.
    fn matrix() -> ProcessState {
        state(vec![Track::stereo(0, 1), Track::stereo(2, 3), Track::stereo(4, 5)], &["SBD", "Cardioid", "Omni"])
    }

    #[test]
    fn tracks_fit_when_every_channel_is_used_once() {
        assert!(fit(&matrix().tracks, 6));
        assert!(!fit(&matrix().tracks, 7));
        assert!(!fit(&matrix().tracks, 5));
        assert!(!fit(&[Track::stereo(0, 1), Track::new(1)], 2));
        assert!(fit(&[Track::new(1), Track::new(0)], 2));
        assert!(!fit(&[], 0));
    }

    #[test]
    fn clicks_pick_one_add_one_or_a_run() {
        let mut p = matrix();
        let none = egui::Modifiers::NONE;
        click(&mut p, 1, none);
        assert_eq!(p.selected, [1].into());
        click(&mut p, 1, none);
        assert!(p.selected.is_empty());
        click(&mut p, 0, none);
        click(&mut p, 2, egui::Modifiers::COMMAND);
        assert_eq!(p.selected, [0, 2].into());
        click(&mut p, 0, egui::Modifiers::SHIFT);
        assert_eq!(p.selected, [0, 1, 2].into());
        // Right-clicking a track that isn't picked picks only it.
        p.selected = [0].into();
        right_click(&mut p, 2);
        assert_eq!(p.selected, [2].into());
        right_click(&mut p, 2);
        assert_eq!(p.selected, [2].into());
    }

    #[test]
    fn a_group_shares_the_first_chain_and_ungrouping_keeps_the_sound() {
        let mut p = matrix();
        p.tracks[1].plugins = vec![slot("eq")];
        p.tracks[2].plugins = vec![slot("comp")];
        p.selected = [1, 2].into();
        let msg = apply(&mut p, TrackOp::Group, 6);
        assert!(p.mixer_on);
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.groups[0].name, "Group 1");
        assert_eq!(p.groups[0].plugins, vec![slot("eq")]);
        assert_eq!((p.tracks[1].group, p.tracks[2].group, p.tracks[0].group), (Some(0), Some(0), None));
        // The first track's chain moved to the group; the second's is set aside.
        assert!(p.tracks[1].plugins.is_empty());
        assert_eq!(p.tracks[2].plugins, vec![slot("comp")]);
        assert!(msg.contains("set aside"), "{msg}");
        // As mixed, both run the group's.
        let mixed = taper_core::effects::with_groups(&p.tracks, &p.groups);
        assert_eq!(mixed[1].plugins, vec![slot("eq")]);
        assert_eq!(mixed[2].plugins, vec![slot("eq")]);

        // The soundboard joins the group.
        p.selected = [0, 1].into();
        apply(&mut p, TrackOp::Group, 6);
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.tracks[0].group, Some(0));

        // Ungrouping: a track with none of its own takes a copy of the
        // group's; one with its own gets those back.
        p.selected = [1, 2].into();
        apply(&mut p, TrackOp::Ungroup, 6);
        assert_eq!(p.tracks[1].plugins, vec![slot("eq")]);
        assert_eq!(p.tracks[2].plugins, vec![slot("comp")]);
        assert_eq!(p.groups.len(), 1);
        // The last track out takes the group with it.
        p.selected = [0].into();
        apply(&mut p, TrackOp::Ungroup, 6);
        assert!(p.groups.is_empty());
        assert_eq!(p.tracks[0].plugins, vec![slot("eq")]);
    }

    #[test]
    fn empty_groups_go_and_the_rest_are_numbered_again() {
        let mut p = matrix();
        p.groups = vec![
            FxGroup { name: "A".into(), ..Default::default() },
            FxGroup { name: "B".into(), ..Default::default() },
        ];
        p.tracks[2].group = Some(1);
        p.fx_open = Some(FxTarget::Group(1));
        drop_empty_groups(&mut p);
        assert_eq!(p.groups.len(), 1);
        assert_eq!(p.groups[0].name, "B");
        assert_eq!(p.tracks[2].group, Some(0));
        assert_eq!(p.fx_open, Some(FxTarget::Group(0)));
        assert_eq!(new_group_name(&p.groups), "Group 1");
    }

    #[test]
    fn split_then_join_gives_the_pair_back() {
        let mut p = matrix();
        p.tracks[1].eq.push("hp:80".parse().unwrap());
        p.tracks[1].plugins = vec![slot("eq")];
        p.selected = [1].into();
        apply(&mut p, TrackOp::Split, 6);
        assert_eq!(p.tracks.len(), 4);
        assert_eq!(p.labels, ["SBD", "Cardioid L", "Cardioid R", "Omni"]);
        assert_eq!((p.tracks[1].channel, p.tracks[1].pan), (2, Some(-1.0)));
        assert_eq!((p.tracks[2].channel, p.tracks[2].pan), (3, Some(1.0)));
        assert!(!p.tracks[1].is_stereo() && !p.tracks[2].is_stereo());
        assert_eq!(p.tracks[2].plugins, vec![slot("eq")]);
        assert_eq!(p.tracks[2].eq.len(), 1);
        assert_eq!(p.selected, [1, 2].into());
        assert!(fit(&p.tracks, 6));

        apply(&mut p, TrackOp::Join, 6);
        assert_eq!(p.tracks.len(), 3);
        assert_eq!(p.labels, ["SBD", "Cardioid", "Omni"]);
        assert_eq!((p.tracks[1].channel, p.tracks[1].right, p.tracks[1].pan), (2, Some(3), Some(0.0)));
        assert_eq!(p.selected, [1].into());
        assert!(fit(&p.tracks, 6));
    }

    #[test]
    fn splitting_several_keeps_them_in_order() {
        let mut p = matrix();
        p.selected = [0, 2].into();
        apply(&mut p, TrackOp::Split, 6);
        let chans: Vec<usize> = p.tracks.iter().map(|t| t.channel).collect();
        assert_eq!(chans, [0, 1, 2, 4, 5]);
        assert_eq!(p.labels, ["SBD L", "SBD R", "Cardioid", "Omni L", "Omni R"]);
        assert_eq!(p.selected, [0, 1, 3, 4].into());
    }

    #[test]
    fn joining_takes_the_lower_channel_as_left_and_keeps_its_settings() {
        let mut p = state(vec![Track::new(0), Track::new(1), Track::new(2)], &["Vox", "Omni R", "Omni L"]);
        p.tracks[1].plugins = vec![slot("comp")];
        p.tracks[2].gain_db = -3.0;
        p.selected = [2, 1].into();
        apply(&mut p, TrackOp::Join, 3);
        assert_eq!(p.tracks.len(), 2);
        let t = &p.tracks[1];
        assert_eq!((t.channel, t.right), (1, Some(2)));
        // The left (channel 2) had no plugins: the right's come along.
        assert_eq!(t.plugins, vec![slot("comp")]);
        assert_eq!(p.labels[1], "Omni");
        // Only two one-channel tracks join.
        p.selected = [0, 1].into();
        assert_eq!(apply(&mut p, TrackOp::Join, 3), "");
        assert_eq!(p.tracks.len(), 2);
    }

    #[test]
    fn mono_centres_and_undo_puts_them_back() {
        let mut p = state(vec![Track::stereo(0, 1), Track::new(2), Track::new(3)], &["SBD", "Vox", "Gtr"]);
        p.tracks[2].pan = Some(1.0);
        p.selected = [0, 2].into();
        apply(&mut p, TrackOp::Mono(true), 4);
        assert!(p.tracks[0].mono && p.tracks[2].mono && !p.tracks[1].mono);
        assert_eq!((p.tracks[0].pan, p.tracks[2].pan), (Some(0.0), Some(0.0)));
        apply(&mut p, TrackOp::Mono(false), 4);
        assert!(!p.tracks[0].mono && !p.tracks[2].mono);
        assert_eq!((p.tracks[0].pan, p.tracks[2].pan), (Some(0.0), Some(1.0)));
    }

    #[test]
    fn joined_names() {
        assert_eq!(joined_name("Omni L", "Omni R"), "Omni");
        assert_eq!(joined_name("omni-left", "omni-right"), "omni");
        assert_eq!(joined_name("SBD (L)", "SBD (R)"), "SBD");
        assert_eq!(joined_name("Left", "Right"), "Left + Right");
        assert_eq!(joined_name("Ch 1", "Ch 2"), "Ch 1 + Ch 2");
        assert_eq!(joined_name("Vox", ""), "Vox");
        assert_eq!(joined_name("Schoeps L", "Neumann R"), "Schoeps L + Neumann R");
    }
}
