# Testing TaperBench

Every test below runs on every pull request, every push to `main` and
every release, on Linux, macOS (Apple silicon) and Windows, in GitHub
Actions (`.github/workflows/ci.yml`). A pull request that changes only
documentation (`docs/`, Markdown files, screenshots) runs the tests on
Linux only, which still checks every tooltip's help link, and skips the
builds; see the `changes` job in `ci.yml` for exactly which files count.

Pull requests run the fast lane: the tests on all three systems, the
license check and one release build (the static Linux x86_64 `taper`).
The full build matrix (every Linux, Windows and macOS universal build,
desktop app included) runs on pushes to `main`, on `v*` tags and
releases, and on pull requests that change `Cargo.toml`, `Cargo.lock`, a
`build.rs`, `ci/`, `.github/` or the license files the downloads carry.
The tests are the same in both. To run
the full matrix on any branch:

```sh
gh workflow run ci.yml --ref <branch>
```

A run started this way never publishes a release.

GitHub's macOS (Apple silicon) runners are often busy, and a job that
waits about 15 minutes without one is cancelled ("The job was not
acquired by Runner"), which fails the run though nothing is wrong.
`.github/workflows/retry-no-runner.yml` re-runs such a run's failed jobs
by itself, when a CI or Release run ends and again every 15 minutes,
using `ci/retry-no-runner.sh`. It re-runs only when every job that failed
or was cancelled got no runner, so a failing test is never re-run; it
stops after 6 attempts in all; and it leaves a run that a newer one
replaces (a pull request with newer commits, or `main` after a later
merge). Release runs are retried up to the cap. To see what it would do
with a past run, without re-running anything:

```sh
GH_REPO=mblindsey/taperbench RUN_ID=<run id> DRY_RUN=1 ci/retry-no-runner.sh
```

All the Mac downloads are built in one job (`macos-universal`), so a full
run needs two Mac runners (tests and builds) rather than three.

The repository is public, so the runs cost nothing. No test needs a real
recording, a disc drive or a disc: the audio is generated as the tests run,
and stand-ins take the place of drives and discs.

To run it all on your own computer:

```sh
cargo test --all
```

## What is tested {#what}

| Kind | Where | What it checks |
| --- | --- | --- |
| Unit tests | `#[cfg(test)]` modules in `crates/*/src` | One function or module at a time |
| Library tests | `crates/taper-core/tests/*.rs` | Formats, tags, BWF, effects, plugins, Shorten (byte for byte against `shorten` 3.6.1), disc import, show photos (HEIC, GPS removal, names), fuzzed input (every format TaperBench reads, plus show photos) |
| Command tests | `crates/taper-cli/tests/cli.rs` | Each `taper` command and its options |
| **Feature tests** | `crates/taper-cli/tests/features.rs` | Whole taper workflows through the real `taper` program, bit for bit (below) |
| **Same bytes everywhere** | `crates/taper-cli/tests/golden.rs` | Every encoder and audio process makes identical files on every platform (below) |
| **Reference programs** | `crates/taper-cli/tests/reference.rs` | taper agrees with `flac`, `shntool`, WavPack and `ffmpeg` (below) |
| **Desktop app** | `crates/taper-gui/src/gui_tests.rs` | The app, clicked through headlessly, with screenshots compared (below) |
| **Disc image** | `ci/disc-image-test.py` | Import from disc with an ISO image mounted as a real read-only disc (below) |
| Guide | `.github/workflows/docs.yml` | The user guide builds; `cargo test -p taper-gui` checks every tooltip's link |
| Advisories | `.github/workflows/advisories.yml` | No crate in `Cargo.lock` has a RustSec security advisory or is yanked (weekly, and on dependency changes) |

### Feature tests {#features}

Each test is a taper workflow from start to finish, run through the `taper`
program the way a taper would, on small recordings made on the fly
(`crates/taper-cli/tests/support/mod.rs`), and checks that the audio comes
out exactly as it went in wherever that is the promise:

- a 24-bit/48 kHz Broadcast WAV field recording split, encoded to FLAC with
  `.ffp` and `.md5`, tested, verified, tagged, and joined back to the
  original, sample for sample;
- every lossless format (FLAC, WavPack, Monkey's Audio, Shorten, TTA, ALAC,
  AIFF, WAV, Wave64, CAF, AU) to and from WAV at 16/44.1, 24/48, 24/96, mono and 32/192;
- DSD (DSF, DSDIFF and WSD, made by a delta-sigma modulator in the test)
  converted to PCM at 88.2 and 176.4 kHz that follows the signal it was
  made from, in level and in time, and refused by everything but
  conversion; `ffmpeg` reads the test's DSD files channel for channel as
  taper does;
- MP3, AAC (`.m4a` and ADTS) and Ogg Vorbis files made by `ffmpeg` decoded
  as `ffmpeg` decodes them (above 50 dB SNR), and lossy files refused as a
  source for FLAC and other lossless formats but converted to another
  lossy format or to a marked listening WAV that the Editor and render
  refuse;
- AAC made through the system's encoder (Mac and Windows) read back by
  TaperBench's own decoder in line with the source
  (44.1 kHz stereo as is, 96 kHz mono resampled to 48 kHz), and refused
  with the reason on Linux;
- CD tracks with sector boundary errors found, fixed, joined, given a cue
  sheet and split by it again;
- Shorten files with appended and separate seek tables, converted to FLAC;
- a CD-R ripped through the demo drive (`TAPERBENCH_DEMO_DRIVE`, a folder
  of WAV files played as a disc), compared with the disc bit for bit;
- a show burned from its cue sheet (hidden audio, a gap, CD-Text) through
  the demo burner (`TAPERBENCH_DEMO_BURNER`, which writes the disc as a
  folder the demo drive reads), checked, ripped back bit for bit, and a
  wrong write offset caught;
- an audio CD image (BIN/CUE) imported track by track;
- a show copied off a data disc with ISO 9660 8.3 names (`TB2024_1.FLA;1`),
  its long names restored from the checksum files, and a damaged file
  caught;
- a 24/96 master resampled and dithered to CD, processed, de-emphasized,
  and made into MP3, Ogg Vorbis and Opus;
- `taper render` of a field recording into tagged, checksummed tracks;
- what happens to your files when something goes wrong
  (`crates/taper-cli/tests/safety.rs`, each test naming the finding of the
  independent review of 0.1.28 it covers): Split never writes over the
  file it splits or two tracks to one file; `--delete-source` keeps a
  truncated source, and any source until the checksum files are written;
  a second batch encoded into a folder adds to its `.ffp` and `.md5`; a
  checksum file is never made where its names wouldn't find the files,
  and a damaged line in one fails the check; `taper render` asks for
  `--force` on every run, never replaces another show's project, never
  resizes the original photo, uses a copied show folder's own recording,
  and its `--dry-run` refuses what the render would.

The generated recordings use integer arithmetic only, so they are the same
bytes on every platform.

### Same bytes on every platform {#golden}

`golden.rs` runs about 40 jobs (every lossless encoder, resampling with each
dither, de-emphasis, EQ, loudness and true-peak limiting, width,
recentering, SBE fixing, join, pad, trim, split, a full render, checksum
files) on fixed generated recordings and compares the MD5 of every output
with `crates/taper-cli/tests/golden/outputs.md5`. CI runs it on Linux and
Windows (Intel) and macOS (ARM) against that one file, so a show rendered on
a Mac is byte for byte the show rendered on Windows. Two things that differ
on purpose are evened out first: taper's version where a file names it (a
FLAC's coding history), so a release changes nothing, and the line endings
of checksum files (CRLF on Windows).

When a change is meant to change an output (a new encoder version, a fix to
a filter), write the new checksums and commit them with the change, saying
why in the pull request:

```sh
TAPERBENCH_BLESS=1 cargo test -p taper-cli --test golden
```

If it fails on only one platform, the output depends on the platform (most
often floating-point math that a compiler or CPU does differently): that is
a bug to fix, not a checksum to update. Listening copies (MP3, Ogg, Opus)
aren't in the list: Ogg and Opus files carry a random stream number.

### Reference programs {#reference}

`reference.rs` checks taper against the programs tapers have trusted for
decades:

- taper's FLAC and WavPack files decode to the same samples in `flac` and
  `wvunpack`, the `.ffp` holds the MD5 `metaflac` reads, and files the
  reference encoders write decode the same in taper;
- `ffmpeg` decodes taper's Monkey's Audio, TTA, ALAC, Shorten, Wave64, CAF
  and AU files to the same samples, and the listening copies are the right
  length; taper reads the Wave64, AU and CAF files `ffmpeg` writes (CAF as
  PCM in both byte orders and as Apple Lossless) sample for sample;
- `taper len` prints exactly what `shntool len` prints (CD and other rates,
  mono, FLAC, lengths at the rounding points, mixed sets);
- `taper fix` (every mode), `join`, `pad`, `trim`, `split` by cue sheet and
  `.st5` files are byte for byte the same as `shntool fix`, `join`, `pad`,
  `trim`, `split` and `hash`.

A test whose program isn't installed is skipped, with a note. CI installs
them on Linux, where `TAPERBENCH_REQUIRE_REFERENCE_TOOLS=1` makes a missing
one a failure, and on macOS where it can. To run them yourself:

```sh
sudo apt-get install flac shntool wavpack ffmpeg   # or: brew install flac shntool wavpack ffmpeg
TAPERBENCH_REQUIRE_REFERENCE_TOOLS=1 cargo test -p taper-cli --test reference
```

### Desktop app {#gui}

`gui_tests.rs` runs the real desktop app with no window, driving it
through its accessibility tree the way a person clicks (egui_kittest), and
renders its frames with wgpu. It checks that:

- every control a person can use has a name a screen reader can read
  (egui_kittest's accessibility check, run each time the app settles and
  before every screenshot);
- Cmd+1 to Cmd+6 open the tabs and Tab moves the keyboard focus;
- every tab opens and draws, and looks as it did (screenshots in
  `crates/taper-gui/tests/snapshots/`);
- every section of the Tools tab opens;
- files added to the Files tab are listed, with their SBEs found;
- **Tools › Convert** encodes files to FLAC with an `.ffp`, bit for bit;
- **Tools › Fix SBEs** finds SBEs with **Check** and writes sector-aligned
  copies with **Fix**;
- **Tools › Checksums** makes an `.md5`, and **Test files** passes;
- **Tools › Burn a CD** burns the Files tab's files through the demo
  burner and the check passes;
- the Editor opens a recording without a sound device;
- the split list's trash can deletes a split, and Undo brings it back.
- the Upload tab won't upload until archive.org's rules are read and every
  statement is ticked, stops a soundboard for a `NoSBD` band and a nugs
  source, and takes only the band's own LMA collection (or the closest
  one, when you say it's the same band).
- **Upload › Show photos** puts a JPEG and a HEIC photo in the show
  folder, shrunk, upright and named after it, the one picked for the
  player as `…_cover.jpg`, and the archive.org section names it.
- a job's progress window shows sizes, speed and time left, hides and
  comes back, and Stop stops it, with a summary in the log; while stopping
  would do harm (a burn writing), Stop asks first.

The tests run on all three platforms. Screenshots are compared on Linux
only (Mesa's software Vulkan driver, `mesa-vulkan-drivers`, draws the same
pixels on CI as on a developer's Linux machine); on macOS and Windows they
are drawn but not compared. When a change is meant to change how the app
looks, write the new screenshots on Linux, look at them, and commit them
with the change:

```sh
UPDATE_SNAPSHOTS=1 cargo test -p taper-gui gui_tests
```

When a screenshot differs on CI, the run keeps the new picture and a
picture of the difference as an artifact named `gui-snapshots-Linux`.

Most of the guide's own pictures (`docs/src/images/`) are made by hand
(see the guide's [contributing page](docs/src/contributing.md#screenshots)):
these tests show when the app changed, which is the reminder to update
them. The Show info, Render, Editor, retro theme, Upload (archive.org),
progress window, checksum check, shntool len, Files tab, light theme and
focus ring pictures come from ignored tests,
`docs_show_info_pictures`, `docs_editor_pictures`, `docs_theme_pictures`,
`docs_upload_pictures`, `docs_upload_photos_picture`,
`docs_progress_picture`, `docs_verify_picture`, `docs_shntool_picture` and
`docs_accessibility_pictures`, run by hand. `video_frames` (in
`gui_tests/video.rs`), also ignored, saves the frames of one demo video,
following the capture steps of the script `TAPERBENCH_VIDEO_SCRIPT` names;
`docs/video/make_video.py` runs it for each script (see
[docs/video/README.md](docs/video/README.md)).

The theme's unit tests (`theme.rs`) measure the contrast of every text and
control colour in Light and Dark against WCAG 2.2 AA (4.5:1 for text, 3:1
for control edges and the focus ring).

### Disc image {#disc-image}

`ci/disc-image-test.py` burns a generated show of FLACs with `.ffp` and
`.md5` files into an ISO 9660 image with old-style 8.3 names (using
`pycdlib`), has the operating system mount it as a read-only disc
(`mount -o loop` on Linux, `hdiutil` on macOS, `Mount-DiskImage` on
Windows), and checks that `taper import --list` finds the disc, that the
import restores the long names and verifies, and that a disc with a
damaged file fails with a MISMATCH. Mounting needs administrator rights,
which GitHub's runners have. To run it on your computer:

```sh
pip install --require-hashes -r ci/requirements-disc-test.txt
cargo build -p taper-cli
python3 ci/disc-image-test.py target/debug/taper
```

### Demo video scripts and tools {#video}

`video_scripts_are_well_formed` (in the desktop app's tests) checks every
script in `docs/video/scripts` without starting the app, and
`docs/video/test_make_video.py` tests the video tools with none of their
packages installed; the Linux test job runs both on every pull request
(see `docs/video/README.md`):

```sh
python3 -m unittest discover -s docs/video -p 'test_*.py'
```

### Oldest supported Rust {#msrv}

Full CI runs (main, tags, build or CI changes) also build the workspace
with the Rust that `rust-version` in `Cargo.toml` names, so the README's
"oldest Rust that builds TaperBench" stays true.

### Release downloads {#downloads}

Each release attaches `SHA256SUMS.txt` and GitHub build provenance for
every download. After a release, check one by hand:
`gh attestation verify taper-linux-x86_64 --repo mblindsey/taperbench`.

## What still needs a person {#manual}

Some things can't be stood in for, and are worth checking by hand before a
release: a real CD drive and worn or scratched discs (ripping and import's
re-reads), your own VST 3, CLAP, VST2 and Audio Unit plugins (the tests
use a small gain plugin built from `crates/test-plugin`; VST2 support was
also checked by hand with real Linux plugins, listed in
`docs/src/vst2-provenance.md`, and is worth trying on Windows and macOS
with plugins such as REAPER's ReaPlugs), audio playback through
real speakers or headphones, uploads to the Live Music Archive and cloud
folders, file and folder pickers (the tests set what a picker would
return), and the desktop app on a real screen (high-DPI scaling, system
fonts for other languages, dragging files from the file manager).

## Writing a new test {#writing}

- Make audio with `support::recording` (or `support::pcm`): never add
  recordings to the repository, and never use files from your own folders.
- Use made-up bands and shows, never real people's details.
- Compare audio with `support::wav_pcm` (the samples) rather than whole
  files, unless the bytes themselves are the point.
- A new encoder option or audio process should get a line in `golden.rs`.
- A new shntool-style command should get a parity check in `reference.rs`.
- A new button or section in the app should be clicked in `gui_tests.rs`,
  and its job's result checked, not only that it drew.
