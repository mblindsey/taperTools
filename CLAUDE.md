# TaperTools: rules for Claude

## Scope
TaperTools is for live music: recording, editing, archiving and trading
tapers' recordings. CD ripping exists only to archive live recordings
stored on CD-R and CD-RW, bit for bit and with error checking. It is not a
tool for copying commercial CDs (or burned copies of them), so don't add
lookups in commercial-disc databases (MusicBrainz, GnuDB/freedb,
AccurateRip), ISRC or catalog-number handling, or other features aimed at
commercial discs. Recordable DVD and Blu-ray discs are out of scope.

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

## Before opening a PR
Run what CI runs (`.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
cargo deny check licenses
```

## Docs stay in sync
Every change updates, in the same PR, everything it affects: `README.md`,
the user guide in `docs/` (also used for F1 / Cmd+? help), code comments,
and screenshots/images. Out-of-date docs or images are not acceptable.

## Michael's local folders
Local folders (xACT, credits, or any folder he grants access to) are
read-only reference. Never commit, upload or share anything from them,
except audio test files he has approved.
