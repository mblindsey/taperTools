# alac, vendored

This is [alac](https://crates.io/crates/alac) 0.5.0 by Edward Barnard
(<https://github.com/ebarnard/alac.rs>), an Apple Lossless decoder in Rust,
Copyright (c) 2016 Edward Barnard. The crate is offered under the MIT
license or the Apache License 2.0 (`LICENSE-MIT` and `LICENSE-APACHE`, kept
unchanged from the crate); both can be combined with TaperBench's
GPL-3.0-or-later. Neither the crate nor its repository has a `NOTICE` file.

TaperBench keeps its own copy to fix a bug in the bit reader. Changes from
0.5.0:

- `src/bitcursor.rs`: `read_u32` shifted the next word right by 32 when a
  32-bit read began on a word boundary. Debug builds panicked; release
  builds ORed the next word into the value. ALAC reads a 32-bit sample count
  for the last (partial) packet, and in files with 3 or more channels it can
  start on a word boundary, so about one such file in ten failed to read
  back, or read back wrong. A test of the fix was added
  (`word_aligned_32_bit_read`).
- `src/lib.rs`: only the packet decoder is kept. The CAF and MP4 readers
  (`caf.rs`, `mp4.rs`, `reader.rs`, behind the crate's `caf` and `mp4`
  features, which TaperBench never turned on) and the tests that read the
  crate's test files are left out, with the `caf` and `mp4parse`
  dependencies. Clippy's lints are turned off for the crate, as for any
  dependency.
- `Cargo.toml`: rewritten for the copy (version `0.5.0+taper.1`, not
  published).

- All source files: reformatted by `cargo fmt` (TaperBench's CI checks the
  formatting of every crate in the workspace). `src/dec.rs` has no other
  change.

Each changed file says that TaperBench changed it.
