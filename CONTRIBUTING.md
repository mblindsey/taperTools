# Contributing to TaperBench

Thanks for helping. TaperBench is a free, GPL-3.0-or-later program for
getting live concert recordings ready to share, and reports from tapers
who use it are just as welcome as code.

## Reporting a problem or asking for something

[Open an issue](https://github.com/mblindsey/taperbench/issues). For a
problem, paste the version info from **Help › About TaperBench › Copy
version info** (or the output of `taper --version`) and say what you did,
what you expected and what happened. If a particular file causes it, say
what kind of file it is (format, bit depth, sample rate, the recorder or
program that made it); please don't attach recordings you don't have the
right to share.

For a security problem, don't open an issue: report it privately with
GitHub's **Report a vulnerability** (on the repository's Security tab), as
[SECURITY.md](SECURITY.md) explains.

## Before you start on a change

Read [SPEC.md](SPEC.md) first: it says what TaperBench does, what's out of
scope and what 1.0 means. A few things are deliberately left out and pull
requests adding them won't be merged: live recording or microphone input,
lookups in commercial-disc databases (MusicBrainz, GnuDB/freedb,
AccurateRip) and other features aimed at copying commercial CDs. For
anything bigger than a small fix, open an issue first so we can agree on
the approach. [STATUS.md](STATUS.md) says what's being worked on now.

[CLAUDE.md](CLAUDE.md) holds the project's working rules. It is written
for the AI assistant that does much of the work here, but the rules apply
to every contributor, and the sections below sum up the ones that matter
most.

## Building and testing

Install Rust (the version in `rust-version` in [Cargo.toml](Cargo.toml) or
later, from <https://rustup.rs>), CMake and a C compiler; on Linux also the
ALSA headers (`libasound2-dev` on Debian and Ubuntu). Then:

```sh
cargo build --release      # target/release/taper and target/release/taperbench
cargo test
```

While working, `cargo check -p <crate>` and `cargo test -p <crate>` on the
crates you changed (`taper-core`, `taper-cli`, `taper-gui`, ...) are
quicker. [TESTING.md](TESTING.md) describes every kind of test and how to
add one. Make test audio with the generators in
`crates/taper-cli/tests/support`; never commit real recordings.

If your change alters what an encoder or audio process writes, update
the golden checksums and say why in the pull request:

```sh
TAPERBENCH_BLESS=1 cargo test -p taper-cli --test golden
```

A golden test that fails on only one platform is a bug, not a checksum to
update.

Be extra careful, and test with real files, when changing real-time
playback, the DSP chain, streaming SHN/APE/TTA decoding, plugin hosting
(VST3, CLAP, VST2, Audio Unit) or anything that must match `shntool`
byte for byte.

## Before opening a pull request

Run what CI runs:

```sh
cargo fmt --all --check
cargo clippy --all-targets -- -D warnings
cargo test --all
cargo deny check licenses
```

CI runs these on Linux, macOS and Windows for every pull request (see
[Building from source](README.md#building-from-source) in the README for
which jobs run when).

Then check that:

- **The docs match the change.** Update, in the same pull request,
  everything it affects: [README.md](README.md), the user guide in
  [`docs/src/`](docs/src/) (the app's tooltips and F1 help open it), the
  tooltips in `crates/taper-gui/help/tooltips.toml`, code comments, and
  screenshots. [Editing this guide and the tooltips](docs/src/contributing.md)
  explains how the guide, tooltips and screenshots fit together.
- **New dependencies fit the license.** Every dependency must be
  compatible with GPL-3.0-or-later and pass `cargo deny check licenses`
  ([deny.toml](deny.toml)).
- **Nothing is copied without saying so.** Code, pictures, fonts, test data
  or text taken or translated from another project needs its source,
  version and license named in a comment and in
  [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), with its copyright
  notice kept, and its license must fit GPL-3.0-or-later (`shorten`'s,
  for one, doesn't). To match another program's behavior or file format,
  work from its documentation, the format and its output, not its code.
  This applies whether a person or an AI assistant wrote the change.
- **The CHANGELOG says what changed for users**, under **Unreleased** in
  [CHANGELOG.md](CHANGELOG.md), when the change is one they'd notice.

## License

TaperBench is licensed under the GNU General Public License, version 3 or
later ([LICENSE](LICENSE)). By contributing, you agree that your
contribution is licensed under the same terms.

To be thanked in the app's About window, the guide and the README, see
[ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md).
