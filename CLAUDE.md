# TaperTools: rules for Claude

## Scope
TaperTools processes concert tapes that were already recorded, in the field,
with microphones and a recorder, and gets them ready to share. It does no
live recording or input capture: no Record tab, no audio-interface input, no
microphone access. Don't add any.

The main path, which must work well: most shows today are recorded as WAV
(often BWF, with bit depth and sample rate varying from show to show) and
shared as FLAC.

Why the format and integrity features matter: tapers have recorded to reel
to reel, cassette, DAT, MiniDisc and now memory cards (CompactFlash, SD,
SDHC, SDXC). Shows were traded on CD, where tracks that don't end on a CD
sector boundary cause clicks and pops when burned back to back, so sector
boundary checks and fixes (as CDWave did, long the gold standard) still
matter. FLAC is today's standard for sharing; SHN came before it, and other
formats came and went in between, so old tapes still turn up in SHN and
other legacy formats. Utilities for older files (SHN, APE, TTA, WavPack,
seek tables, CD sector boundary checks and the like) stay first-class:
tapers still need them.

CD ripping exists only to archive live recordings stored on CD-R and
CD-RW, bit for bit and with error checking. It is not a tool for copying
commercial CDs (or burned copies of them), so don't add lookups in
commercial-disc databases (MusicBrainz, GnuDB/freedb, AccurateRip), ISRC or
catalog-number handling, or other features aimed at commercial discs.
Copying shows off data discs of any kind (CD-R/RW, DVD±R/RW, BD-R) and
checking the copies against their checksum files is in scope (Tools ›
Import from disc, `taper import`): those discs hold SHN, FLAC and other
files, not disc audio. Ripping audio from DVD-Audio, SACD or Blu-ray is out
of scope.

## Take extra care here
These areas are easy to break and hard to notice. Read the surrounding code
first, keep changes small, and test thoroughly (including real audio files):
real-time audio playback, lock-free DSP chains, streaming SHN/APE/TTA
decoding, VST3/CLAP/Audio Unit hosting, and sample-accurate `shntool` / SBE
byte parity.

## Rust workspace
- Crates live in `crates/` (`taper-core`, `taper-cli`, `taper-gui`,
  `test-plugin`). While working, run `cargo check -p <crate>` and
  `cargo test -p <crate>` on the crates you changed instead of the whole
  workspace.
- Any new dependency must be compatible with `GPL-3.0-or-later` and pass
  `cargo deny check licenses` (`deny.toml`).

## Code and assets from elsewhere
Generated code is not presumed original. Never translate or paste code from
another project (C to Rust included) without saying so: name its source,
version and license in a comment and in THIRD_PARTY_NOTICES.md, keep its
copyright and license notices, and check the license fits
GPL-3.0-or-later; never use code whose license doesn't (such as
`shorten`'s). When matching another program's behavior or file format,
work from its documentation, file format and output, and record what the
tests compare against. The same goes for icons, images, fonts, test data
and text copied from websites.

## Tests
See `TESTING.md`. Generate test audio (`crates/taper-cli/tests/support`);
never commit recordings. A change that alters an encoder's or audio
process's output must update `crates/taper-cli/tests/golden/outputs.md5`
(`TAPERTOOLS_BLESS=1 cargo test -p taper-cli --test golden`) and say why;
a golden failure on only one platform is a bug, not a checksum to update.

## Before opening a PR
Run what CI runs (`.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
cargo deny check licenses
```

Don't add Claude-Session links or claude.ai session URLs to commit
messages, PR titles or PR descriptions.

## CI rules
- The main ruleset requires Test (ubuntu-latest), Test (macos-latest),
  Test (windows-latest) and Dependency licenses. Don't rename them or
  turn them into a matrix; list any ruleset change in the PR.
- In ci.yml, skip jobs with job-level if:, never workflow-level paths
  or branches filters (docs.yml has no required checks, so its paths
  filters are fine).
- PRs run the fast lane; the full matrix runs on main, v* tags,
  release.yml's workflow_call, workflow_dispatch, and PRs touching
  build or CI files. The release job never runs on workflow_dispatch.
- Caches are saved only from main, so main's runs are never cancelled
  in progress (a newer merge replaces only a waiting run). Never write
  secrets into cached paths.
- Pin every action to a full-length commit SHA with a version comment;
  Dependabot updates them.

## Releases
To release, bump `[workspace.package] version` in `Cargo.toml`, rename
the CHANGELOG's Unreleased section to that version and regenerate
`THIRD_PARTY_LICENSES.html` (see `ci/about.toml`) in one PR. On merge,
`release.yml` tags `v<version>` and calls `ci.yml` to build and publish
(`v0.x` = pre-release). Don't push tags or edit releases by hand from a
session; never retag an existing version: bump to a new one instead.

## Docs stay in sync
Every change updates, in the same PR, everything it affects: `README.md`,
the user guide in `docs/` (also used for F1 / Cmd+? help), code comments,
and screenshots/images. Out-of-date docs or images are not acceptable.

## Michael's local folders
Local folders (xACT, credits, or any folder he grants access to) are
read-only reference. Never commit, upload or share anything from them,
except audio test files he has approved.

## Coordinator handoff (applies only to the coordinator thread)
Each coordinator runs for one release. When preparing a release PR:
1. In the same PR, update STATUS.md for the next coordinator: Done
   (this release), In flight (thread, branch, PR, state), Next,
   Decisions, Open questions. Keep it under about 100 lines.
2. After the release PR merges and the release is published, start
   no new work. Reply to Michael with exactly this message to paste
   into a new thread:
   "You're the coordinator for TaperTools. Read STATUS.md, SPEC.md
   and CLAUDE.md, check open PRs and issues on GitHub, delete merged
   branches, then continue from 'Next'."
3. Let in-flight worker threads finish; don't hand them new tasks.
Worker threads ignore this section.
