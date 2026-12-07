# alac-encoder, vendored

This is [alac-encoder](https://crates.io/crates/alac-encoder) 0.3.0 by Linus
Unnebäck, a Rust port of Apple's open-source ALAC encoder, licensed
Apache-2.0 OR MIT (see `LICENSE-APACHE` and `LICENSE-MIT`). Apple's original
is Apache-2.0.

TaperTools keeps its own copy because the published crate only accepts
16-bit input. Changes from 0.3.0:

- `FormatDescription::pcm_with_bit_depth` and
  `FormatDescription::alac_with_bit_depth` let the caller encode 20-, 24- and
  32-bit audio. The encoder already supported those depths internally.
- 20- and 24-bit input is read as little-endian packed samples (the layout of
  a WAV file's data chunk), like the 16- and 32-bit paths already were.
  Upstream read 24-bit input as big-endian.
- Every `unsafe` block is gone: sample reads and bit-buffer writes are
  bounds-checked, and a `transmute` became a `match`.
- Formatted with the workspace's `rustfmt.toml`; clippy's style lints are
  allowed in `lib.rs` so the code stays close to upstream for comparison.
- Upstream's tests are left out: they need fixture files that the published
  crate does not ship. TaperTools tests the encoder in `taper-core` instead
  (round trips through the `alac` decoder at every supported depth, and
  `ffmpeg` cross-checks done by hand when this copy was made).
