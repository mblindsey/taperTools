# WavPack, vendored

`wavpack/` holds WavPack 5.6.0 by David Bryant (<https://www.wavpack.com>),
unaltered: the `src/` and `include/` folders and `COPYING` of the release
tarball `wavpack-5.6.0.tar.xz` from
<https://github.com/dbry/WavPack/releases/tag/5.6.0> (SHA-256
`af8035f457509c3d338b895875228a9b81de276c88c79bb2d3e31d9b605da9a9`).
`license.txt` is a copy of `COPYING`. WavPack is BSD-3-Clause; its notice is
also in `licenses/WavPack.txt` and `THIRD_PARTY_NOTICES.md`.

`build.rs` compiles it with the `cc` crate, with DSD support.

`wavpack.sha256` lists every file's SHA-256. CI's Dependency licenses job
checks them (`sha256sum -c`), so a change to the vendored copy can't go in
unnoticed. Checked against the release tarball on 2026-12-11: every file is
identical.

To update WavPack, replace `wavpack/` with a newer release's files, check
the file list in `build.rs`, regenerate the sums from the repository root
with

    find crates/taper-core/vendor/wavpack -type f | LC_ALL=C sort | xargs sha256sum > crates/taper-core/vendor/wavpack.sha256

and update the version and tarball hash here and in `THIRD_PARTY_NOTICES.md`.
