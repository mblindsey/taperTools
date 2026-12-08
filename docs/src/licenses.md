# License and credits {#licenses}

TaperTools is free software: you can use, share and change it under the
[GNU General Public License, version 3 or later](https://github.com/mblindsey/tapertools/blob/main/LICENSE).
Its source code is at <https://github.com/mblindsey/tapertools>.

TaperTools is built on the work of other projects, whose licenses all allow
this:

- **Codecs:** libFLAC, libogg, libvorbis (aoTuV), libopus and WavPack (BSD
  licenses), LAME (LGPL), and Rust decoders and encoders for Monkey's Audio,
  Shorten, TTA and Apple Lossless (MIT and Apache-2.0).
- **Plugins:** VST 3 hosting through the `vst3` crate, made from Steinberg's
  VST 3 SDK (MIT), and CLAP hosting through the `clap-sys` crate, made from
  the CLAP headers (MIT). Audio Units are hosted through macOS's own
  AudioToolbox. VST® is a registered trademark of Steinberg Media
  Technologies GmbH.
- **CD burning:** libburn of the libburnia project on Linux (GPL-2.0 or
  later), and the system's own Disc Recording on macOS and IMAPI2 on
  Windows.
- **The app's look:** egui, with the Hack, Ubuntu Light and Noto Emoji fonts.

The full list, with every license text, is in
[THIRD_PARTY_NOTICES.md](https://github.com/mblindsey/tapertools/blob/main/THIRD_PARTY_NOTICES.md)
and comes with each release. On the command line, `taper licenses` prints it.

TaperTools is an independent project. It is not affiliated with xACT,
Trader's Little Helper, CD Wave, shntool, setlist.fm, phish.net, the Internet
Archive, or any band, fan site or cloud storage service it works with.
Setlists you look up come from those sites, under their terms, and your info
files link back to them.
