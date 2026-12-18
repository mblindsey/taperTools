# About, license and privacy {#licenses}

## About TaperBench {#about}

**Help › About TaperBench** shows the app's icon (a DAT cassette labelled
TaperBench), which version you have and where it came from:

- the **version** (such as 0.1.9) and the **build**: the commit it was built
  from, for copies built by the project, and your platform. **Copy version
  info** puts all of that on the clipboard, ready to paste into a bug report;
- links to the **source code** on GitHub, this version's **release notes**,
  the **issue list** for reporting a problem, and this guide;
- the copyright and license notices, under the Team Kansasouri slogan, with buttons that show the **License**
  and the **Third-party notices** right in the window, with no internet
  needed;
- the **Acknowledgements**: the people TaperBench thanks (see
  [below](#acknowledgements));
- the **Privacy** and **No warranty** notes below.

On a Mac, the TaperBench menu's own **About TaperBench** shows the system's
About panel instead, with the version, build, copyright, acknowledgements
and the same links.

![The About window: version and build, links, copyright and license, acknowledgements, and the Privacy and No warranty notes](images/about-window.png)

## Acknowledgements {#acknowledgements}

TaperBench thanks these people for being part of the project:

{{#include ../../ACKNOWLEDGEMENTS.md:list}}

The list lives in
[ACKNOWLEDGEMENTS.md](https://github.com/mblindsey/taperbench/blob/main/ACKNOWLEDGEMENTS.md),
which also says how to add someone.

## License {#license}

TaperBench is free software: you can use, share and change it under the
[GNU General Public License](https://github.com/mblindsey/taperbench/blob/main/LICENSE).
Its source code is under version 3 or later (GPL-3.0-or-later). The
programs you download are built with two crates under the Lesser GPL
version 3 only (the Rust bindings to the LAME MP3 encoder), so each
release download as a whole is under version 3 only (GPL-3.0-only).
Its source code is at <https://github.com/mblindsey/taperbench>, and
each release comes with `taperbench-VERSION-source.tar.xz`: that version's
source with the source of everything it's built from, ready to build
without a network connection.
Copyright © 2026 Michael B Lindsey.

**TEAM KANSASOURI - ARCHIVING SINCE 1997**

TaperBench is built on the work of other projects, whose licenses all allow
this:

- **Codecs:** libFLAC, libogg, libvorbis (aoTuV), libopus and WavPack (BSD
  licenses), LAME (LGPL-2.0-or-later, through the `mp3lame-sys` and
  `mp3lame-encoder` crates, LGPL-3.0-only), and Rust decoders and encoders for Monkey's Audio,
  Shorten, TTA and Apple Lossless (MIT and Apache-2.0; the Apple Lossless
  encoder is derived from Apple's own, © 2011 Apple Inc.; TaperBench keeps
  lightly changed copies of the Apple Lossless encoder and decoder).
- **Loudness:** the K-weighting filter constants of libebur128 (MIT), for
  ReplayGain.
- **Plugins:** VST 3 hosting through the `vst3` crate, made from Steinberg's
  VST 3 SDK (MIT), and CLAP hosting through the `clap-sys` crate, made from
  the CLAP headers (MIT). Audio Units are hosted through macOS's own
  AudioToolbox. VST2 hosting contains no code from Steinberg's VST2 SDK or
  any other project: it was written for TaperBench, and
  [How TaperBench's VST2 support was written](vst2-provenance.md) says how
  that was checked. VST® is a registered trademark of Steinberg Media
  Technologies GmbH.
- **CD burning:** libburn of the libburnia project on Linux (GPL-2.0 or
  later), and the system's own Disc Recording on macOS and IMAPI2 on
  Windows.
- **The app's look:** egui, with the Hack, Ubuntu Light and Noto Emoji fonts.

The notices are in
[THIRD_PARTY_NOTICES.md](https://github.com/mblindsey/taperbench/blob/main/THIRD_PARTY_NOTICES.md).
The license texts are in
[THIRD_PARTY_LICENSES.html](https://github.com/mblindsey/taperbench/blob/main/THIRD_PARTY_LICENSES.html)
(every Rust crate's), the
[licenses](https://github.com/mblindsey/taperbench/tree/main/licenses)
folder (the C libraries', fonts' and SDKs') and
[LICENSE](https://github.com/mblindsey/taperbench/blob/main/LICENSE)
(TaperBench's own). Each release comes with all of them: `LICENSE.txt`,
`THIRD_PARTY_NOTICES.md`, `THIRD_PARTY_LICENSES.html` and
`third-party-license-texts.zip` (the licenses folder) beside the
downloads, and inside the Mac app's Resources folder. On the command line,
`taper licenses` prints the notices and says where the texts are.

### Acknowledgments {#acknowledgments}

TaperBench thanks the developers of xACT, Trader's Little Helper, CD Wave,
Exact Audio Copy (EAC) and X Lossless Decoder (XLD), whose features and
workflows inspired many of its own, and Cockos, whose REAPER inspired how
the [Editor](editor.md) works. It is
also deliberately compatible with shntool's `len`, `hash` and `fix` and with
the checksum, cue and info files traders share, by doing the same things
rather than by using these programs' code.

TaperBench is developed independently and contains none of their code. It
isn't affiliated with, sponsored by or endorsed by any of them or their
developers.

## Privacy {#privacy}

TaperBench collects nothing about you. It has no account, no analytics, no
ads and no tracking, and it doesn't check for updates on its own.

It goes online only when you ask it to:

- to check for a newer TaperBench, once a day at most, if you turn on
  **Check for updates automatically** in [Settings](settings.md#updates),
  or when you press **Check now** there: it asks GitHub for its list of
  TaperBench releases;

- to look up a setlist ([Show info](show-info.md)), from setlist.fm,
  phish.net, another fan site, a Songfish site you added, or archive.org's
  Live Music Archive;
- to look up a band's abbreviation (**Look up online** in Show info), on
  the etree wiki and archive.org;
- to find a band on archive.org, and other recordings of the same show
  there, when you open Upload's archive.org section or click **Find the
  band** (a band changed on Show info is looked up again the same way),
  or to upload a show there ([Upload](upload.md));
- to open a link (this guide, GitHub, a show's page at one of your own
  setlist sources) in your web browser.

Each request carries only what that lookup or upload needs, and that site's
own privacy policy covers it. Your settings, [taper profiles](profiles.md)
and [projects](projects.md) stay on your computer (uploading, making a
torrent and copying a show folder to another folder leave its project file
behind). archive.org keys are kept
in the system's keychain (the macOS Keychain, the Windows Credential Manager,
or GNOME Keyring or KWallet on Linux); setlist site API keys are kept with
your taper profiles. Plugins you load are other people's programs, with
their own rules.

## No warranty, and sharing responsibly {#no-warranty}

There's no separate user agreement to accept. The GNU GPL is TaperBench's
only license, and you don't need to accept it to run the program, only to
share or change it.

TaperBench comes with no warranty, to the extent the law allows (see
sections 15 and 16 of the license). Keep your masters, and back them up
before you process them.

What you share is up to you: follow the band's taping and trading policy,
and the rules of the sites you upload to, such as archive.org's
[terms of use](https://archive.org/about/terms.php) and the Live Music
Archive's rules.

## Credits {#credits}

TaperBench is an independent project. It is not affiliated with xACT,
Trader's Little Helper, CD Wave, shntool, setlist.fm, phish.net, the Internet
Archive, or any band, fan site or cloud storage service it works with.
Setlists you look up come from those sites, under their terms, and your info
files link back to them.
