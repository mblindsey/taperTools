# alac-encoder, vendored

This is [alac-encoder](https://crates.io/crates/alac-encoder) 0.3.0 by Linus
Unnebäck, a Rust port of Apple's open-source ALAC encoder. TaperTools uses
this copy under the Apache License 2.0 only (see below). The published crate
offers Apache-2.0 OR MIT (`LICENSE-APACHE` and `LICENSE-MIT`), but Apple's
original is Apache-2.0.

## Apple's notice

Apple's source files carry this notice, which the Apache License asks every
copy of a work derived from them to keep:

```
Copyright (c) 2011 Apple Inc. All rights reserved.

Licensed under the Apache License, Version 2.0 (the "License");
you may not use this file except in compliance with the License.
You may obtain a copy of the License at

    http://www.apache.org/licenses/LICENSE-2.0

Unless required by applicable law or agreed to in writing, software
distributed under the License is distributed on an "AS IS" BASIS,
WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
See the License for the specific language governing permissions and
limitations under the License.
```

Since the port is derived from Apple's Apache-2.0 code, TaperTools uses this
copy under the Apache License 2.0 (which GPL-3.0 accepts), not under the MIT
option of the published crate. Each source file names Apple's copyright and
Linus Unnebäck's (for the port, as in `LICENSE-APACHE` and `LICENSE-MIT`,
kept unchanged from the crate) and says that TaperTools changed it, as the
Apache License asks of changed files. Neither Apple's ALAC release nor the
crate has a `NOTICE` file, so there is none to carry on.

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
- `max_packet_size` (the size of the caller's packet buffer) counts the
  32-bit sample count of a partial packet, and is at least Apple's 5 bytes a
  sample, as the encoder's work buffer already was. Upstream's size was a few
  bits short for a 4095-frame last packet of incompressible mono audio, and
  had no room for a compressed attempt that overshoots before the encoder
  falls back to an escape packet.
- Formatted with the workspace's `rustfmt.toml`; clippy's style lints are
  allowed in `lib.rs` so the code stays close to upstream for comparison.
- Upstream's tests are left out: they need fixture files that the published
  crate does not ship. TaperTools tests the encoder in `taper-core` instead
  (round trips through the `alac` decoder at every supported depth, and
  `ffmpeg` cross-checks done by hand when this copy was made).
