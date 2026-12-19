# TaperBench status

Updated for the 0.1.29 release (December 2026); the sections below 0.1.11
were not rewritten in between. The next coordinator reads
this with SPEC.md and CLAUDE.md. Details of each release are in CHANGELOG.md.

## Done
- **0.1.0-0.1.7**: the Files, Editor, Render, Show info, Tools and Upload
  tabs; shntool functions; plugin hosting (VST3, CLAP, Audio Unit);
  projects and `taper render`; secure ripping of live CD-Rs; data disc
  import; review fixes. Details in CHANGELOG.md.
- **0.1.8-0.1.9**: plain tab names, automatic releases on a version bump,
  feature/golden/reference-parity tests on every platform, headless GUI
  screenshot tests, pinned actions and Dependabot (#46-#52).
- **0.1.10** (pre-release): CD ripping to EAC's standard and burning
  disc-at-once with read-back check (#61); five EAC FAQ features: peak
  level, track quality, slow-down, disc image, click repair and DC offset
  (#69); etree file and folder names with band abbreviations (#67); a
  fuller info file on Show info; a simpler split list (#72); Upload warns
  that WAV uploads get untagged MP3 copies (#68); About window and tape
  icon (#70); dark mode (#71) and five retro themes (#73); CI fast lane
  for PRs (#60), with main runs left to finish so caches save (#74);
  Dependabot bumps of ureq, sha1, sha2 and md-5 (#63-#66).
- **0.1.11** (pre-release): fixes from a full code review and security
  review (triage in the project files, `reviews/triage.md`). Security:
  #76, #78, #81, #83, #85 (crafted-file hangs and crashes, temp files,
  cue sheet paths, projects from other folders, archive.org keys no
  longer in profiles, RustSec advisory workflow). Bugs: #77, #79, #80,
  #82, #84, #86-#92 (Shorten LPC, ALAC, ripping re-reads, burning,
  naming, Show info, CLI, polywav, GUI).
- **0.1.12-0.1.17**: see CHANGELOG.md.
- **0.1.18** (pre-release): VST2 effect hosting with no SDK code (#133);
  your own plugin folders and plugin search (#130); Editor FX groups,
  stereo join/split and mono (#132); set-break cuts and Split into shows
  (#131); zoom/pan without a wheel (#135); one setlist search and
  bt.etree.org in the browser (#129); Render's finished-render error
  fixed (#134). A CI run stuck in the queue since 0.1.17 held main's
  concurrency group, so every main CI run was cancelled until it was
  cancelled by hand; check for one if main's CI stops reporting.
- **0.1.19** (pre-release): accessibility foundation, screen readers via
  AccessKit, named controls, WCAG AA contrast, focus ring (#146); DSD to
  PCM (#139); Wave64, CAF and AU (#137); MP3, AAC, Ogg and Opus along set
  paths (#140); AAC encoding through the system encoder on Mac and
  Windows (#141); recorder split facts (#142); README rework (#143);
  acknowledgements (#144). The rest of the "workflow obvious and
  accessible" plan follows #146.
- **0.1.20** (pre-release): the rest of the "workflow obvious and
  accessible" plan: Settings window and text size (#148, shipped in
  0.1.19), numbered steps with one main button and Upload's Send to
  (#149), pre-render check (#150), High contrast theme (#151), Editor
  screen reader and keyboard use, 24 px mixer controls (#152); demo video
  made from the repo (#145).
- **0.1.21** (pre-release): show photos on Show info, written by Render
  (#155, with Windows picture previews fixed); no doubled files on
  re-add, squeezed lane controls kept, FX buttons say FX (#154).
- **0.1.22** (pre-release): renamed TaperTools to TaperBench, with
  settings, keychain keys, env vars and right-click menus carried over
  (#158, #159); guide at taperbench.com (#162) with link previews (#163);
  opt-in update check against mblindsey/taperbench's releases (#161);
  Export markers for other editors (#157); more recorder split sizes
  (#164); Mac About panel UTF-8 fix (#160); 34 demo videos built and
  attached by each release, on the guide's Videos page (#170). Release
  notes now start with the version's CHANGELOG section (ci.yml release
  job).
- **0.1.23** (pre-release): lofty 0.26, symphonia 0.6 (decoded output
  byte-identical to 0.5), windows/windows-core 0.101 (#172); CI actions
  bump (#165). Rendered FLACs lose the redundant ENCODER comment.
- **0.1.24** (pre-release): review fixes, MIDI markers never go back in
  time, update-check test, SPEC.md lists shipped features (#174); Files
  tab joins parts below 1 GB only when named as the recorder's next, and
  the bare `taperbench-macos-universal` binary is no longer published
  (#175).
- **0.1.25** (pre-release): Render's Folder name help explains `{extra}`
  and `{format}`, no double dot after a Name extra (#177); releases remake
  only demo videos whose pictures, script or tools changed, copying the
  rest by the hashes in the last release's `video-inputs.txt` (#178).
  0.1.24 has no `video-inputs.txt`, so 0.1.25 still makes all 34.
- **0.1.26** (pre-release): fixes from an outside code review (Lumo):
  setlist links to this computer or the local network refused,
  plain-text archive.org keys in `profiles.toml` found however spelled
  and reported, private temp file for settings, archive.org downloads
  keep MD5-less files by size and count progress honestly, faster
  torrent verify, robots.txt per port and exact agent token; the video
  pipeline's Python packages pinned with hashes (`requirements.in` ->
  `requirements.txt`, `--require-hashes` in videos.yml) and the Kokoro
  model checked by SHA-256. make_video.py changed, so 0.1.26 makes all
  videos again (done: all 34 attached to v0.1.26 with its
  `video-inputs.txt`).
- **0.1.27** (pre-release): fixes from Lumo's second review: a FLAC whose
  recorder chunks can't be stored fails instead of losing them; MP3
  encoder license layers spelled out (LAME LGPL-2.0-or-later, its Rust
  crates LGPL-3.0-only); r-efi credited under MIT (about.toml now matches
  deny.toml) (#181). Its Videos job copied 23 of the 34 videos.
- **0.1.28** (pre-release): polish and review round (#183-#188): damaged
  newer formats and photos fuzzed and fixed; rust-version 1.95, checked in
  CI; VST3 latency that follows a setting (P14); security pass since
  0.1.10 plus a Fable review (project seal, VST2 state, UNC paths, cue
  and CSV injection); Shorten byte parity with shorten 3.6.1 in CI;
  network-share safety (K-1, K-2, reviewed twice); split warnings back to
  callers (L3); dependency update with mp3lame-sys held at 0.2.0 (0.2.1
  doesn't link in the musl build).
- **0.1.29** (pre-release): four independent reviews of 0.1.28 and
  their fixes: #191 (file safety, checks, privacy), #192 (source
  archive, GPL versions, setlist.fm credit), #193 (security, CI
  hardening, release attestations, videos), #198 (from running the
  commands), #199 (code no earlier review had read: codecs, DSP and
  render, plugin hosts, CD rip/burn/import, projects, tags, cue,
  torrents; IDs `R4 ...`). The ALAC decoder is now a fixed copy in
  `crates/alac-decoder`.

## In flight
- Dependabot PRs #194-#197 (oxideav-shorten/ape/tta, actions) are open;
  check Shorten byte parity before merging #194.

## Follow-ups from 0.1.11
- Hand-test on real hardware: macOS burn capacity units (BR-37, kept
  conservative), drive short-read checks (BR-34), case-only renames on
  Mac volumes (BR-19 fixed; BR-38 GUI `same_path` deferred).
- Deferred review items: unsigned-16 SHN (BR-33, no reference files).

## Follow-ups from 0.1.10
- Hand-test burning on each OS, and click repair on worn CD-Rs (Michael's
  friends with old drives).
- From the naming work: a CLI batch rename, a check for archive.org
  identifier collisions, and BTAT taping policies.

## Next (in priority order)
There are no GitHub issues yet; the IDs below are from the review triage.
1. Plugin hosting: Windows mixed-DPI windows (P10), X11 resize read-back
   (P13).
2. Network shares, what PR 187 left: on macOS, Windows and Linux without
   /proc, encoders still write their temp file by path (a folder swapped
   mid-write can redirect the write before publish refuses it); Windows
   checks only the folder path and moves by path.
3. Security leftovers from the 0.1.10 security review: archive.org
   downloads with no size and no MD5 have no size limit, and files whose
   MD5 differs are replaced; Windows DLL search order
   (`SetDefaultDllDirectories`). (Render replacing another show's
   `.ttproj` was fixed after 0.1.28, review TB-07.)
4. From the independent review of 0.1.28 (fixed items are in CHANGELOG
   under their IDs, with tests in `crates/taper-cli/tests/safety.rs`;
   LIC-01 source archive, LIC-02 license wording and LIC-04 setlist.fm
   credit done as Michael chose). Still open: a relink step for
   projects whose recording is outside their folder (TB-10 now prefers
   the local copy and says so), and a per-file and total size limit for
   downloads with no listed size. setlist.fm's terms allow only short
   caching; setlists saved in projects and info files carry the credit
   and link, which Michael approved; revisit if setlist.fm objects.
5. Smaller deferred items: VST3 threading, symlink reads, project version,
   `cargo audit` (FU-3..5); path canonicalization on Windows/macOS (L7);
   upload retry vs Stop (L9); recapture `plugin-window-linux.png` by hand
   (no test makes it).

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
- **Mac builds in one Apple Silicon job** (CLI and desktop app together,
  to need fewer of the scarce runners): `macos-latest` builds both
  `aarch64` and `x86_64` (cross-compiled), then lipo, bundle, codesign
  and zip in the same job. No Intel runners,
  which GitHub is phasing out. PRs run a fast lane; the full matrix runs
  on main, tags, releases, `workflow_dispatch` and PRs touching build or
  CI files (see CLAUDE.md, "CI rules"). Trade-off: a release again
  waits on the Apple Silicon queue that delayed 0.1.8 and 0.1.12;
  `retry-no-runner.yml` re-runs jobs that got no runner (up to 6
  attempts), rather than moving back to Intel.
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
