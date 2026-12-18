# Third-party notices

TaperBench is free software under the GNU General Public License, version 3
or (at your option) any later version. See [LICENSE](LICENSE). Its complete
source code, including everything listed here, is at
<https://github.com/mblindsey/taperbench>, tagged for every release, and
each release on <https://github.com/mblindsey/taperbench/releases> comes
with `taperbench-VERSION-source.tar.xz` beside its programs: that version's
source together with the source of every Rust crate it is built from
(LAME's C source included), which builds with no network, following the
`BUILDING-FROM-THIS-ARCHIVE.md` inside it.

The `taper` and `taperbench` programs contain code from the projects below.
Their licenses all allow use in TaperBench, whose source code is
GPL-3.0-or-later; two LGPL-3.0-only crates (below, under LAME) make the
programs themselves GPL-3.0-only. Every notice and
license text that their licenses ask a binary distribution to carry is in this
file, in the [licenses](licenses/) folder, or in
[THIRD_PARTY_LICENSES.html](THIRD_PARTY_LICENSES.html) (every Rust crate,
generated from `Cargo.lock` with `cargo about`; see
[ci/about.toml](ci/about.toml) for how to rebuild it).

## Audio codec libraries written in C

| Library | Copyright | License | Text |
| --- | --- | --- | --- |
| WavPack 5.6.0 (vendored in `crates/taper-core/vendor/wavpack`) | © 1998-2022 David Bryant | BSD-3-Clause | [licenses/WavPack.txt](licenses/WavPack.txt) |
| libFLAC (built by the `libflac-sys` crate) | © 2000-2009 Josh Coalson, © 2011-2025 Xiph.Org Foundation | BSD-3-Clause | [licenses/libFLAC.txt](licenses/libFLAC.txt) |
| libogg (built by `ogg_next_sys` and `libflac-sys`) | © 2002 Xiph.org Foundation | BSD-3-Clause | [licenses/libogg.txt](licenses/libogg.txt) |
| libvorbis with aoTuV tuning (built by `aotuv_lancer_vorbis_sys`) | © 2003-2021 Aoyumi, © 2002-2020 Xiph.org Foundation | BSD-3-Clause | [licenses/libvorbis-aoTuV.txt](licenses/libvorbis-aoTuV.txt) |
| libopus (built by `opusic-sys`) | © 2001-2023 Xiph.Org, Skype Limited, Octasic, Jean-Marc Valin, Timothy B. Terriberry, CSIRO, Gregory Maxwell, Mark Borgerding, Erik de Castro Lopo, Mozilla, Amazon | BSD-3-Clause, with the Opus patent grants described in that file | [licenses/libopus.txt](licenses/libopus.txt) |
| LAME MP3 encoder (built by `mp3lame-sys`) | © the LAME project authors | LGPL-2.0-or-later | [licenses/LAME-LGPL-2.0.txt](licenses/LAME-LGPL-2.0.txt) |
| libdbus 1.14 (Linux desktop app only, built by `libdbus-sys` for the system keychain) | © Red Hat, Inc. and the D-Bus authors | AFL-2.1 or GPL-2.0-or-later; used here under GPL-2.0-or-later | [LICENSE](LICENSE) (the GPL branch TaperBench uses, taken as GPL-3.0-or-later) |

LAME is linked statically. Two sections of its license (the GNU Library
General Public License, version 2) cover this. Section 3 lets a copy of the
library be used under the ordinary GNU GPL instead, which TaperBench does:
the programs are under the GNU GPL version 3 (see below), and their complete source, including the
LAME source they are built from, is in each release's source archive
(above). And section 6(a) asks that a user can change the library and
relink the program: with that archive you can change LAME under
`vendor/` and rebuild with `cargo build --release --frozen --offline`.

LAME is reached through two Rust crates published by DoumanAsh,
`mp3lame-sys` 0.2 (which builds the LAME C source it carries) and
`mp3lame-encoder` 0.3, both under the GNU Lesser GPL version 3 only
(their text and copyright lines are in `THIRD_PARTY_LICENSES.html`). So
each layer has its own license: the LAME C library LGPL-2.0-or-later, as
above, and the two crates LGPL-3.0-only. TaperBench uses the crates under
the GNU GPL version 3, which the LGPL version 3 is (with extra
permissions); the complete source of the programs, the crates included,
is available as above, which is what LGPL-3.0 section 4(d)(0) asks for a
statically linked program. Because these crates are "version 3 only",
the released programs as a whole are under GPL version 3; TaperBench's
own code stays GPL-3.0-or-later.

AAC is encoded by the operating system's own encoder, Core Audio's
AudioToolbox on macOS and Media Foundation on Windows (through the
`windows` crate, MIT OR Apache-2.0). Neither is shipped with TaperBench,
and on Linux, which has no system AAC encoder, AAC output isn't offered.

## CD burning

| Library | Copyright | License | Text |
| --- | --- | --- | --- |
| libburn 1.5.6 of the libburnia project (Linux only; vendored unaltered in `crates/libburn-sys/vendor`) | © 2002-2006 Derek Foreman and Ben Jansens, © 2006-2017 Mario Danic and Thomas Schmitt | GPL-2.0-or-later; used here under GPL-3.0-or-later | [licenses/libburn.txt](licenses/libburn.txt) |

TaperBench burns CDs on Linux with libburn, built from its source into the
programs (its C shim in `crates/libburn-sys/src` is TaperBench's own,
GPL-3.0-or-later). On macOS it uses the system's Disc Recording framework
and on Windows the system's IMAPI2, through the `windows` crate (MIT OR
Apache-2.0); neither is shipped with TaperBench.

## Code ported from other programs

| Code | Copyright | License | Text |
| --- | --- | --- | --- |
| Audacity's `InterpolateAudio.cpp` (the Repair effect), ported to Rust in `crates/taper-core/src/repair.rs` | © Dominic Mazzoni and the Audacity authors | GPL-2.0-or-later; used here under GPL-3.0-or-later | [LICENSE](LICENSE) |
| libebur128's K-weighting filter constants (the BS.1770 analog prototypes), used in `crates/taper-core/src/dsp.rs` for loudness and ReplayGain | © 2011 Jan Kokemüller | MIT | [licenses/libebur128.txt](licenses/libebur128.txt) |

TaperBench fills in clicks and a rip's problem sectors (`taper repair`,
Repair clicks and Repair problem spots) with Audacity's least squares
autoregression method. The port keeps the method; it solves the equations
differently (banded Cholesky factorization) and uses fixed-seed noise, so
a repair gives the same file on every system.

## Codecs written in Rust

| Crate | What it does in TaperBench | License | Notes |
| --- | --- | --- | --- |
| `ape-decoder` (OMBS.IO) | Reads Monkey's Audio (.ape) | MIT OR Apache-2.0 | Its authors state it is based on the Monkey's Audio SDK by Matthew T. Ashland, which is BSD-3-Clause. That notice is in [licenses/MonkeysAudio-BSD-3-Clause.txt](licenses/MonkeysAudio-BSD-3-Clause.txt). |
| `oxideav-ape` (Mark Karpeles) | Writes Monkey's Audio | MIT | A clean-room implementation, by its own description. |
| `oxideav-shorten` (Mark Karpeles) | Writes Shorten (.shn) | MIT | A clean-room implementation from a written specification, by its own description. It contains no code from Tony Robinson's `shorten` program, whose license restricts commercial use. TaperBench reads Shorten, and makes and checks Shorten seek tables, with its own decoder (`crates/taper-core/src/shorten.rs`, GPL-3.0-or-later), which also contains no `shorten` code. Seek tables store `shorten`'s reader state, so the decoder keeps the same state and uses the file format's own names for the format's constants and those fields; its tables are checked against files `shorten` 3.6.1 made. |
| `alac` 0.5.0 (Edward Barnard), vendored in `crates/alac-decoder` | Reads Apple Lossless (ALAC) | MIT OR Apache-2.0 | Copyright (c) 2016 Edward Barnard. TaperBench's copy fixes a bit-reader bug that broke some files with 3 or more channels and leaves out the crate's unused CAF and MP4 readers; the changes are listed in its `VENDORED.md`, each changed file says so, and the license files are in that folder. |
| `alac-encoder` 0.3.0 (Linus Unnebäck), vendored in `crates/alac-encoder` | Writes Apple Lossless | Apache-2.0 (the crate also offers MIT, but Apple's code it is derived from is Apache-2.0 only) | A Rust port (Copyright (c) 2019 Linus Unnebäck) of Apple's ALAC encoder, Copyright (c) 2011 Apple Inc., which Apple published under the Apache License 2.0. TaperBench's copy has small changes, listed in its `VENDORED.md` with Apple's notice; each changed file says so, and the license files are in that folder. |
| `oxideav-tta` (Mark Karpeles) | Reads True Audio (.tta) | MIT | |
| `symphonia` 0.6 (Philip Deljanov and the Symphonia contributors) | Reads MP3, AAC (in `.m4a` and ADTS) and Ogg Vorbis, only to convert them | MPL-2.0 | Used unmodified from crates.io; its source, under the MPL-2.0, is at <https://github.com/pdeljanov/Symphonia> and in TaperBench's own source release. The MPL-2.0 lets it be combined with GPL-3.0-or-later code. Opus is decoded with libopus (above). |
| `lofty` | Tags | MIT OR Apache-2.0 | |
| `zune-heic` (Caleb Etemesi) | Reads phones' HEIC photos, for Upload › Show photos | MIT OR Apache-2.0 OR Zlib | Its own HEIF reader and HEVC decoder, in Rust. JPEG, PNG and GIF photos are read and written with the `image` crate (MIT OR Apache-2.0). |

## VST 3

TaperBench hosts VST 3 effect plugins through the `vst3` crate (MIT OR
Apache-2.0), whose bindings are generated from the headers of the Steinberg
VST 3 SDK 3.8.0 (the bindings report `VST 3.8.0`). Since version 3.8.0 the
VST 3 SDK is published by Steinberg under the MIT license
(<https://github.com/steinbergmedia/vst3sdk/blob/v3.8.0_build_66/LICENSE.txt>);
versions 3.7.x and earlier were offered under GPL-3.0 or Steinberg's own
license instead, and TaperBench uses none of them. The SDK's copyright
notice and MIT license, as Steinberg publishes them, are in
[licenses/VST3-SDK-MIT.txt](licenses/VST3-SDK-MIT.txt), in case the
generated bindings count as a copy of part of the SDK.

VST® is a registered trademark of Steinberg Media Technologies GmbH.
TaperBench uses the word only to say which plugin format it loads, and does
not use the VST logo.

The small gain plugin in `crates/test-plugin` is used only by the tests and
is not shipped. Its VST3 side is adapted from the `vst3` crate's example, ©
Micah Johnston, MIT OR Apache-2.0; its CLAP and VST2 sides were written for
the tests (MIT OR Apache-2.0), the VST2 side from TaperBench's own
`vst2_abi.rs` (see VST 2 below).

## VST 2

TaperBench also hosts VST 2.4 effect plugins. This support uses no third-party
code at all: no file of Steinberg's VST 2 SDK (which Steinberg no longer
licenses), and no code from any other VST2 host, plugin framework or binding
(such as the `vst2-sys` or `vst` crates, JUCE or DPF) was copied, translated
or adapted into it, and it adds no dependency. The interface description
(`crates/taper-core/src/plugins/vst2_abi.rs`) and the host
(`crates/taper-core/src/plugins/vst2.rs`) were written for TaperBench by
Claude, an AI model. Only the interface's numbers and memory layout, which
every VST2 host and plugin must share to work together at all, match other
implementations. The values were checked against the `vst2-sys` 0.2.0
(MIT OR Apache-2.0) and `vst` 0.4.0 (MIT) crates, and the code was reviewed
line by line against them to confirm that none of their code is in it. The
user guide's "How TaperBench's VST2 support was written"
(`docs/src/vst2-provenance.md`) gives the details.

`vst2_abi.rs` is offered under GPL-3.0-or-later OR MIT OR Apache-2.0, so
that the test plugin below can compile it too.

## CLAP

TaperBench hosts CLAP effect plugins through the `clap-sys` crate (MIT OR
Apache-2.0, © Micah Johnston and Robbert van der Helm), Rust bindings of the CLAP
headers. CLAP itself is published by Free Audio under the MIT license:

```
MIT License

Copyright (c) 2021 Alexandre BIQUE

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Audio Units

On macOS, TaperBench hosts Audio Unit effects through Apple's AudioToolbox
and CoreAudioKit frameworks, which are part of macOS. No Apple code is
included in TaperBench.

## Fonts in the desktop app

The desktop app's user interface (egui) embeds these fonts:

| Font | License | Text |
| --- | --- | --- |
| Hack | MIT (Source Foundry Authors); its DejaVu parts are public domain, Bitstream Vera parts under the Bitstream Vera license | [licenses/egui-fonts-Hack-Regular.txt](licenses/egui-fonts-Hack-Regular.txt) |
| Ubuntu Light | Ubuntu Font Licence 1.0 | [licenses/egui-fonts-UFL.txt](licenses/egui-fonts-UFL.txt) |
| Noto Emoji | SIL Open Font License 1.1 | [licenses/egui-fonts-OFL.txt](licenses/egui-fonts-OFL.txt) |
| emoji-icon-font, and the egui-icons subset of it | MIT, © 2014 John Slegers | [licenses/egui-fonts-emoji-icon-font-mit-license.txt](licenses/egui-fonts-emoji-icon-font-mit-license.txt), [licenses/egui-fonts-egui-icons.txt](licenses/egui-fonts-egui-icons.txt) |

TaperBench adds one font of its own, for bold titles and the main
buttons (`crates/taper-gui/assets/fonts/Ubuntu-Bold.ttf`, used by
`crates/taper-gui/src/typography.rs`):

| Font | License | Text |
| --- | --- | --- |
| Ubuntu Bold, © 2011 Canonical Ltd., by Dalton Maag; the file from Google Fonts' `ufl/ubuntu` folder (github.com/google/fonts), unchanged | Ubuntu Font Licence 1.0, the same licence as egui's Ubuntu Light | [licenses/egui-fonts-UFL.txt](licenses/egui-fonts-UFL.txt) |

The fonts are embedded as data under their own licences, not combined with
TaperBench's code. The Ubuntu Font Licence permits embedding them, but it
isn't on the FSF's list of GPL-compatible licences, and some distributions
(Debian, for one) treat the Ubuntu fonts as non-free. A packager who wants
a build without them replaces egui's default fonts (its `default_fonts`
feature, on in `crates/taper-gui/Cargo.toml`) and
`crates/taper-gui/assets/fonts/Ubuntu-Bold.ttf` with free fonts of the same
roles.

## Font metrics for printed inserts

The PDFs of case inserts (Tools › Print case inserts, `taper insert`) name
PDF's built-in Helvetica faces without embedding any font. To measure text,
`crates/taper-core/src/inserts/metrics.rs` holds the character widths of
Helvetica and Helvetica-Bold from Adobe's Core 14 AFM font metrics files,
© 1985-1997 Adobe Systems Incorporated, which "may be used, copied, and
distributed for any purpose and without charge, with or without
modification". Only the widths are used, rearranged as tables by WinAnsi
code; the AFM files themselves are not included.

## The app icon's label

The handwritten "TaperBench" on the app icon's tape label
(`crates/taper-gui/assets/icon/source.png`) was drawn with the Caveat font
(weight 600; © 2014 The Caveat Project Authors,
github.com/googlefonts/caveat, SIL Open Font License 1.1, from the
`@fontsource/caveat` 5.3.1 package). Only the picture is included, not the
font; the OFL doesn't apply to pictures made with a font.

## Screenshots in the guide

`docs/src/images/plugin-window-linux.png` shows the window of the Dragonfly
Room Reverb plugin by Michael Willis (GPL-3.0-or-later), to show how plugin
windows open. It is not part of TaperBench.

## Online services

TaperBench contains no API keys. Lookups run only when you ask for one.

- **setlist.fm**: you use your own free key, under the
  [setlist.fm API terms](https://www.setlist.fm/help/api-terms) (for
  non-commercial use, with a link back to the setlist on setlist.fm, which
  TaperBench writes into info files). Its terms allow keeping its data only
  for short periods, so TaperBench uses a saved setlist.fm answer for 7 days,
  then deletes it and asks again. setlist.fm is a trademark of its owner.
- **phish.net**: you use your own free key from
  <https://phish.net/api/keys>. Info files credit phish.net and link to the show.
- **Band and fan sites** (jerrybase.com, allthings.umphreys.com and
  others): TaperBench reads them with the user agent `TaperBench`, first
  checks each site's `robots.txt` and skips pages and APIs it disallows,
  stops at a bot check, and keeps what it found on your computer so the
  site is not asked again. Info files link to the page the setlist came
  from.
- **etree BitTorrent tracker** (bt.etree.org): never read. TaperBench only
  builds a search link that opens in your browser. The band numbers it
  uses (`crates/taper-core/src/setlists/btetree.rs`) are the tracker's own
  band list, copied from the band menu on its search page in December
  2026; they belong to the tracker.
- **Internet Archive / Live Music Archive**: searches and uploads use
  archive.org's public API with your own account keys.

The pages in `crates/taper-core/tests/setlist_pages` are short excerpts of
public show pages, cut down to the parts the readers need, and kept only so
the readers can be tested offline. They belong to their sites.

## Acknowledgments

TaperBench follows a long line of programs made for tapers, traders and
people who edit audio, and thanks their developers. Its relationship to
them is one of three kinds:

- **Inspiration:** xACT, Trader's Little Helper, CD Wave, Exact Audio Copy
  (EAC) and X Lossless Decoder (XLD) inspired many of TaperBench's features
  and workflows, and REAPER (Cockos Incorporated) inspired how the Editor
  works.
- **Compatibility:** TaperBench deliberately matches the output of shntool's
  `len`, `hash` (`.st5` files) and `fix` (CD sector boundaries), which the
  tests check byte for byte against shntool, and reads and writes the
  formats traders share: `.md5`, `.ffp` and `.sfv` checksum files, cue
  sheets, and plain-text info files. It does this by implementing the same
  behavior, not by using these programs' code.
- **Dependencies:** the third-party code and assets TaperBench actually
  includes are the libraries, ports and fonts listed above, under their own
  licenses.

TaperBench is developed independently and contains no source code, icons,
images or text from xACT, Trader's Little Helper, CD Wave, shntool, EAC,
XLD or REAPER.

## Other names

TaperBench is an independent project. It is not affiliated with, sponsored
by or endorsed by the authors of xACT, Trader's Little Helper, CD Wave,
shntool, Exact Audio Copy or X Lossless Decoder, by Cockos Incorporated
(REAPER), by Steinberg, by the Internet Archive, by setlist.fm, phish.net or
any band or fan site, or by Dropbox, Google or any other cloud storage
provider. Their names are used only to say what TaperBench is compatible
with, works alongside or was inspired by, and remain the property of their
owners. Where TaperBench matches shntool's output, it does so by
reimplementing the same documented behavior; shntool (© Jason Jordan) is
GPL-2.0-or-later.
