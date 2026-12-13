# libburn, vendored

`vendor/` holds libburn 1.5.6 of the [libburnia project](https://libburnia-project.org)
(the CD, DVD and BD writing library behind cdrskin and xorriso), unaltered:
the `libburn/` source folder of the release tarball `libburn-1.5.6.tar.gz`,
with its `COPYING`, `COPYRIGHT`, `AUTHORS`, `CONTRIBUTORS` and `README`.
libburn is GPL-2.0-or-later; TaperBench uses it under GPL-3.0-or-later.

`vendor.sha256` lists every vendored file's SHA-256. CI's Dependency
licenses job checks them (`sha256sum -c`), so a change to the vendored copy
can't go in unnoticed. Checked on 2026-12-11 against the release tarball as
Ubuntu carries it (`libburn_1.5.6.orig.tar.gz`, SHA-256
`7295491b4be5eeac5e7a3fb2067e236e2955ffdc6bbd45f546466edee321644b`): every
file is identical.

`build.rs` compiles it with the `cc` crate on Linux only (on macOS and
Windows TaperBench burns through the system's own Disc Recording and
IMAPI2, and this crate builds nothing). For musl builds, which have no
Linux kernel headers of their own, it adds a copy of the system's
`linux/`, `scsi/` and `asm/` headers after musl's.

`src/shim.c` is TaperBench's own (GPL-3.0-or-later): the few calls it needs
to scan for writers, read the disc's state, blank a CD-RW and write an
audio CD disc-at-once (index points, pre-emphasis and copy flags, CD-Text),
in plain C types so the Rust side (`src/lib.rs`,
`taper-core/src/burn/linux.rs`) needs no copy of libburn's structures.

To update libburn, replace `vendor/libburn/` (and the files beside it) with
a newer release's, check `SOURCES` in `build.rs` against its
`Makefile.am`, regenerate `vendor.sha256` from the repository root with
`find crates/libburn-sys/vendor -type f | LC_ALL=C sort | xargs sha256sum > crates/libburn-sys/vendor.sha256`,
bump this crate's version (`1.5.6+taper.1`) and the version
in `THIRD_PARTY_NOTICES.md` and `licenses/libburn.txt`, and burn a real
disc on Linux before releasing.
