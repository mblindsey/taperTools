# TaperTools status

Updated for the 0.1.9 release (December 2026). The next coordinator reads
this with SPEC.md and CLAUDE.md. Details of each release are in CHANGELOG.md.

## Done
- **0.1.0**: first test release.
- **0.1.1**: Editor tab (waveform, playback, splits, cue export), level
  meters and clip detection, tooltips and the user guide (F1), plugin
  scanning fixes, damaged files reported instead of crashing.
- **0.1.2**: more setlist sources and pasted links, setlist cache, live FX
  while playing, Recenter stereo, DAW-style Editor (lanes, mixer dock),
  FX chains on every track.
- **0.1.3**: S adds a split, song names on splits from the setlist.
- **0.1.4**: plugins' own windows on macOS, FX chain in its own window.
- **0.1.5**: workflow tabs (Files, Editor, Render, Show info, Tools),
  Upload tab (Live Music Archive, copy, torrent), shntool functions in
  Tools, projects (`.ttproj`) and `taper render`, plugin windows on Windows
  and Linux, only installed plugins load from a project.
- **0.1.6**: fixes from the independent code reviews (atomic, no-replace
  writes; batch output checks; exact splits; album gain), bundled licenses.
- **0.1.7**: suggested splits, trims and fades, right-click menus, CLAP and
  Audio Unit plugins, LMA Taper's Section, Shorten seek tables, ALAC,
  secure ripping of live CD-R/RW, recorder metadata (BWF, iXML, RF64), data
  disc import, pane resizing fixes, scope limited to recorded tapes.
- **0.1.8** (tagged, never published): plain tab names, Editor pane buttons
  at top left, clearer bit depths, automatic releases on a version bump.
- **0.1.9** (pre-release, published 2026-12-08): everything in 0.1.8;
  feature, golden-output and reference-parity tests on every platform
  (#46); headless GUI tests with screenshots (#50); `taper len` matches
  shntool exactly; ALAC and BIN/CUE hardening (#49); disc import and batch
  check fixes (#51); actions on Node 24, pinned to commits, Dependabot
  (#47); Mac packaging on Intel runners (#52).

## In flight
- Cut redundant CI runs (branch `claude/project-thread-9z9wxt`, PR open):
  CI runs once per PR; docs-only changes skip all but the Linux tests.
- Otherwise none. Checked 2026-12-08: no open issues. About 45 branches
  remain on the remote, most of them merged; delete the merged ones.

## Next (in priority order)
There are no GitHub issues yet; the IDs below are from the review triage.
1. Accessible labels: many checkboxes, text boxes, sliders and combo boxes
   have their label beside them, so screen readers can't name them.
   egui_kittest's accessibility check is switched off until fixed (#50).
   Offered, not started.
2. Network-share safety: fail closed on shares with no atomic no-replace
   move (K-1); do checks, temp create and rename relative to one folder
   handle (K-2).
3. Plugin hosting: re-read latency after `restartComponent` (P14), Windows
   mixed-DPI windows (P10), X11 resize read-back (P13).
4. Shorten parity in CI: SPEC.md requires output byte-identical to the
   original `shorten`; add it to `reference.rs`.
5. Library diagnostics channel so `taper-core` stops using `eprintln!` (L3).
6. ~~Mac runners: move packaging off Intel runners~~ (done: both Mac
   architectures build and package on one `macos-latest` job each).
7. Smaller deferred items: VST3 threading, symlink reads, project version,
   MSRV, `cargo audit` (FU-3..5); path canonicalization on Windows/macOS
   (L7); upload retry vs Stop (L9).

## Decisions
- **Recorded tapes only**: no recording or input capture, to keep the tool
  focused on processing and sharing.
- **No commercial-disc features** (MusicBrainz, GnuDB, AccurateRip, ISRC):
  ripping is for archiving live CD-Rs, not copying commercial CDs.
- **Legacy formats stay first-class** (SHN, APE, TTA, WavPack, seek tables,
  SBE checks): old tapes still turn up in them.
- **Exact parity with shntool and reference tools**, checked in CI
  (`reference.rs`), because tapers compare outputs byte for byte.
- **Golden MD5s for every encoder and process**, identical on all
  platforms; a one-platform failure is a bug.
- **Originals are never changed**; writes go to a temp file and are
  published without replacing unless asked.
- **Projects only load installed plugins**: a shared `.ttproj` must not run
  code from a show folder.
- **GPL-3.0-or-later**, checked by `cargo deny`; codecs built in so there
  is nothing else to install.
- **Releases on a version bump** to main; `v0.x` are pre-releases; never
  retag.
- **Mac builds on one Apple Silicon job each** (CLI and desktop app):
  `macos-latest` builds both `aarch64` and `x86_64` (cross-compiled),
  then lipo, bundle, codesign and zip in the same job. No Intel runners,
  which GitHub is phasing out. PRs run a fast lane; the full matrix runs
  on main, tags, releases, `workflow_dispatch` and PRs touching build or
  CI files (see CLAUDE.md, "CI rules"). Trade-off: a release again
  waits on the Apple Silicon queue that delayed 0.1.8; if that recurs,
  re-run the release's CI run rather than moving back to Intel.
- **D4 left as is** (#51): every source file is written once, so the
  disc import free-space check is right.
- **CI skips by job-level `if:`, not paths filters**: a `changes` job
  decides "docs only", and the tests are three jobs (not a matrix) so the
  required `Test (...)` checks report as skipped, which counts as passing.
  Pushes run CI only for `main` and `v*` tags; PRs run from `pull_request`.
- **US-style m/d/y dates** (L8): a swap heuristic could misread real dates.

## Open questions
- What 1.0 requires (see SPEC.md, "What 1.0 means").
- Signing: Mac builds are ad-hoc signed, not notarized; Windows builds are
  unsigned (SmartScreen warns). Is signing needed before 1.0?
- Should the deferred review items above get GitHub issues?

## Known gaps (CI can't test these)
- Real CD and DVD drives, worn or scratched discs, C2 and re-read behaviour.
- Your own VST3, CLAP and Audio Unit plugins (CI uses `test-plugin`).
- Playback through real speakers or headphones, and audio interfaces.
- Real uploads to the Live Music Archive and cloud folders.
- File pickers, drag and drop, high-DPI and system fonts on a real screen;
  screenshots are compared on Linux only.
- Network shares (SMB/NFS) and FAT/exFAT cards from real recorders.
