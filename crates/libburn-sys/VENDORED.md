# libburn, vendored

`vendor/` holds libburn 1.5.6 of the [libburnia project](https://libburnia-project.org)
(the CD, DVD and BD writing library behind cdrskin and xorriso), unaltered:
the `libburn/` source folder of the release tarball `libburn-1.5.6.tar.gz`,
with its `COPYING`, `COPYRIGHT`, `AUTHORS`, `CONTRIBUTORS` and `README`.
libburn is GPL-2.0-or-later; TaperTools uses it under GPL-3.0-or-later.

`build.rs` compiles it with the `cc` crate on Linux only (on macOS and
Windows TaperTools burns through the system's own Disc Recording and
IMAPI2, and this crate builds nothing). For musl builds, which have no
Linux kernel headers of their own, it adds a copy of the system's
`linux/`, `scsi/` and `asm/` headers after musl's.

`src/shim.c` is TaperTools' own (GPL-3.0-or-later): the few calls it needs
to scan for writers, read the disc's state, blank a CD-RW and write an
audio CD disc-at-once (index points, pre-emphasis and copy flags, CD-Text),
in plain C types so the Rust side (`src/lib.rs`,
`taper-core/src/burn/linux.rs`) needs no copy of libburn's structures.

To update libburn, replace `vendor/libburn/` (and the files beside it) with
a newer release's, check `SOURCES` in `build.rs` against its
`Makefile.am`, bump this crate's version (`1.5.6+taper.1`) and the version
in `THIRD_PARTY_NOTICES.md` and `licenses/libburn.txt`, and burn a real
disc on Linux before releasing.
