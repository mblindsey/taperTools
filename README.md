<div align="center">

<img src="crates/taper-gui/assets/icon/taperbench-128.png" width="112" alt="The TaperBench icon">

# TaperBench

**Get your live concert recordings ready to share.**<br>
Split, fix, tag, render and upload a show in one free program for Windows, macOS and Linux.<br>
<sub>Formerly TaperTools. Settings from the old name carry over by themselves.</sub>

[![Latest release](https://img.shields.io/github/v/release/mblindsey/taperbench?include_prereleases&label=release)](https://github.com/mblindsey/taperbench/releases)
[![CI](https://github.com/mblindsey/taperbench/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mblindsey/taperbench/actions/workflows/ci.yml)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](LICENSE)
[![Windows | macOS | Linux](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux-informational)](#download)
[![User guide](https://img.shields.io/badge/user%20guide-online-brightgreen)](https://taperbench.com/)

**[Download](#download)** · **[Quick start](#quick-start)** · **[Features](#features)** · **[User guide](https://taperbench.com/)** · **[Command line](#command-line)** · **[Build from source](#building-from-source)** · **[Contributing](CONTRIBUTING.md)**

![The TaperBench editor: a four-channel show with track lanes, the mixer along the bottom and the split list on the right](docs/src/images/taperbench-editor.png)

</div>

## The bottom line

- **What it is:** everything a taper does between the memory card and the
  Live Music Archive, in one program. Add the recording, fill in the show's
  details, split it into tracks, render FLAC with tags, checksums and an
  info file, then upload it or make a torrent.
- **What it replaces:** it brings together the features of
  [xACT](http://xact.scottcbrown.org/),
  [Trader's Little Helper](https://tlh.easytree.org/) and
  [CD Wave](http://www.milosoftware.com/en/index.php?body=cdwave.php). It is
  a new program: none of their code or binaries are included.
- **Nothing else to install:** every codec is built in (libFLAC, WavPack,
  LAME, libvorbis, libopus, Symphonia for MP3/AAC/Vorbis decoding, and
  pure-Rust Monkey's Audio, Shorten, TTA and Apple Lossless; AAC is
  encoded by the Mac's or Windows' own encoder). Old SHN, APE and TTA tapes and CD sector boundary
  checks are first-class, not afterthoughts.
- **Two programs, same engine:** `taperbench`, the desktop app, and
  `taper`, the command-line tool for scripts and batches.
- **Free and private:** free software (the source code GPL-3.0-or-later,
  the release downloads GPL-3.0-only), collects nothing about you, and
  goes online only when you ask it to.
- **Status:** `v0.x` pre-releases, changing quickly. See the
  [CHANGELOG](CHANGELOG.md) and [STATUS.md](STATUS.md).

## Contents

- [Download](#download)
- [Quick start](#quick-start)
- [Features](#features)
- [User guide](#user-guide)
- [Command line](#command-line)
  - [Mastering a set](#mastering-a-set)
  - [Rendering a show](#rendering-a-show)
  - [Splitting a show into tracks (desktop app)](#splitting-a-show-into-tracks-desktop-app)
  - [Levels and clipping (desktop app)](#levels-and-clipping-desktop-app)
  - [Example: prepare a show for trading](#example-prepare-a-show-for-trading)
- [Roadmap](#roadmap)
- [Building from source](#building-from-source)
- [Making a release](#making-a-release)
- [License](#license)

## Download

Get the newest version from the
**[Releases page](https://github.com/mblindsey/taperbench/releases)**.
Every `v0.x` version is a pre-release.

| System | Desktop app | Command line |
| --- | --- | --- |
| Windows 10/11 (x64) | `taperbench-windows-x86_64.exe` | `taper-windows-x86_64.exe` |
| macOS 11+ (Apple Silicon and Intel) | `TaperBench-macos-universal.zip` (the app) | `taper-macos-universal` |
| Linux x64 | `taperbench-linux-x86_64` (glibc, Ubuntu 22.04 or newer), with `taperbench.desktop` and `taperbench.png` for its launcher | `taper-linux-x86_64` (static, any distribution) |
| Linux arm64 | | `taper-linux-arm64` (static, any distribution) |

Each release also has `taperbench-VERSION-source.tar.xz`: that version's
complete source with the source of every crate it's built from, which
builds without a network connection (see `BUILDING-FROM-THIS-ARCHIVE.md`
inside it).

Every push to `main` builds the same files; builds of other commits are
under the Actions tab, in each run's artifacts.

### Opening it the first time

The downloads aren't signed with a paid developer certificate yet, so each
system warns you once:

- **Windows**: SmartScreen says "Windows protected your PC". Click
  **More info**, then **Run anyway**.
- **macOS**: unzip `TaperBench-macos-universal.zip` and move TaperBench to
  Applications. Double-click it: macOS says it can't check it for
  malicious software; click **Done** (not Move to Trash). Then open
  **System Settings › Privacy & Security**, scroll down to the line
  about TaperBench and click **Open Anyway**, confirm with your password,
  and click **Open**. Since macOS 15 (Sequoia), right-clicking and
  choosing Open no longer gets past this warning; on older macOS it still
  does.
- **Linux**: make the file executable (`chmod +x taperbench-linux-x86_64`).
  To give it a launcher with its icon, rename it `taperbench` and put it on
  your `PATH` (`~/.local/bin`, say), then copy `taperbench.desktop` to
  `~/.local/share/applications/` and `taperbench.png` to
  `~/.local/share/icons/hicolor/256x256/apps/`.

To check that a download is the one GitHub's CI built from this
repository, download `SHA256SUMS.txt` from the same release and run
`sha256sum -c --ignore-missing SHA256SUMS.txt` in that folder (on a Mac,
compare `shasum -a 256 FILE` with the file's line), or, with the GitHub
CLI, `gh attestation verify FILE --repo mblindsey/taperbench`, which
checks GitHub's signed record of the build.

## Quick start

**In the desktop app**, the tabs follow a taping session from left to right:

1. **Files**: add the recording (drag its files onto the window).
2. **Show info**: the band, date, venue, setlist and your taper profile,
   for the tags and the info file.
3. **Editor**: listen, trim the head and tail, fix the sound and mark the
   songs (press **S**, or accept the suggested splits).
4. **Render**: write the finished tracks as FLAC with tags, an `.ffp` and
   an info file. Your original files are never changed.
5. **Upload**: send the show to the Live Music Archive or its Taper's
   Section, copy it to a NAS or cloud folder, or make a torrent.

**On the command line**, the same render is one command:

```sh
taper render ZOOM0001.WAV --at 4:12 9:30.500 \
    --titles songs.txt --artist "The Band" --date 2024-05-04
taper len --by-disc goose2026-11-04/   # lengths and problems, like shntool len
```

Run `taper --help`, or `taper COMMAND --help`, for every option.

## Features

| | |
|---|---|
| ![The Files tab](docs/src/images/files-tab.png) **Files**: a recorder's parts, joined into one recording | ![The Render tab](docs/src/images/render-tab.png) **Render**: format, tags, checksums and info file in one pass |
| ![The Upload tab](docs/src/images/upload-lma.png) **Upload**: straight to the Live Music Archive or the Taper's Section | ![Tools › shntool functions](docs/src/images/tools-shntool-len-by-disc.png) **Tools**: shntool's jobs, such as len by disc |

- **Editor laid out like a recording program**: a lane per channel, a
  mixer, EQ, VST® 3, CLAP, VST2 and Audio Unit plugins heard live, fades,
  stereo recentering, peak meters and clip finding, suggested splits in the
  gaps between songs, set breaks cut out, and a recording of two bands
  split into two shows.
- **Every format tapers meet**: WAV and Broadcast WAV (recorder metadata
  and timecode kept), FLAC, SHN with seek tables, APE, WavPack, TTA, ALAC,
  AIFF, Wave64, CAF, AU, polywav ISO tracks, 32-bit float, DSD to PCM, and
  MP3, AAC (Mac and Windows), Ogg Vorbis and Opus listening copies, with
  [clear rules](https://taperbench.com/convert.html#what-converts-to-what)
  on what converts to what.
- **Integrity first**: `.ffp`, `.md5`, `.st5` and `.sfv` checksums made and
  verified, sector boundary errors found and fixed byte for byte like
  `shntool fix`, full test decodes, and an MP3-source check.
- **Show info done for you**: setlists from setlist.fm, band fan sites and
  the Live Music Archive, band abbreviations, etree-style file and folder
  names, taper profiles and info files.
- **Sharing**: uploads to archive.org that check the Live Music Archive's
  rules and the band's policy first, plus torrents and NAS or cloud
  folders.
- **Discs**: secure ripping of live CD-Rs, burning shows to audio CD,
  copying shows off aging data discs with checksum checks, and printable
  case inserts and J-cards.
- **Right-click menus** in Finder, Explorer and Linux file managers, five
  retro themes after old taping gear, and projects (`.ttproj`) that save the
  whole show.
- **Accessible**: Light and Dark meet WCAG 2.2 AA contrast, a High
  contrast theme meets AAA for text, every control
  is named for screen readers (the waveform, faders, pan knobs and meters
  included, with new log lines read out), the keyboard reaches everything,
  every button is at least 24 pixels, and text
  goes up to 200% (Cmd/Ctrl +) (see
  [Accessibility](docs/src/accessibility.md)).
- **Clear steps**: the tabs are numbered 1 to 5 in the order a show goes
  through them, each with one bold main button at the bottom right (Next,
  Render, Upload); go back and forth as often as you like. Render first
  checks the show (dither, CD sector boundaries, etree names, missing
  details and show photos) and lists what it finds in the log.
- **Settings** (Cmd/Ctrl+,): text size, theme, reduce motion, checking
  for updates (off unless you turn it on), and what every new project
  starts with (see [Settings](docs/src/settings.md)).

## User guide

A beginner-friendly guide to every tab is at
**<https://taperbench.com/>** (sources in [`docs/`](docs/)).
In the app, hover any control for a tooltip with a **Learn more** link, or
press **F1** (**Cmd+?** on macOS) to open the guide at that control.
Tooltips appear only while TaperBench is the app in front.

There are short narrated videos too, one for each part of the app, on the
guide's [Videos](https://taperbench.com/videos.html) page. They're built
from the repo for every release (see [`docs/video/`](docs/video/README.md)).

## Command line

`taper` does the same jobs from a terminal, one command each, so they fit
in scripts and batches.


| Task | Command | Notes |
| --- | --- | --- |
| Show lengths and problems | `taper len FILES` | Same columns as `shntool len`: SBEs, short tracks, non-canonical headers, extra chunks, truncation. `--totals` shows only the total, `--by-disc` a subtotal per disc (`d1t01` names) |
| Show details | `taper info FILES` | Includes the FLAC MD5 (ffp), and what the recorder wrote: Broadcast WAV (`bext`), iXML, timecode and marks |
| Encode to FLAC | `taper encode FILES [-l 0-8] [--ffp] [--md5]` | Verifies while encoding; `--ffp`/`--md5` write checksum files per folder |
| Decode to WAV | `taper decode FILES` | |
| Convert between formats | `taper convert -f FORMAT FILES` | Reads WAV, AIFF, Wave64, CAF (PCM or Apple Lossless), AU, FLAC, WavPack, APE, SHN, TTA and ALAC (`.m4a`); writes those plus MP3, Ogg Vorbis, Opus and, on Mac and Windows, AAC (`.m4a`, through the system's own encoder; `--aac-kbps`). Converts DSD (`.dsf`, `.dff`, `.wsd`, DSD64 to DSD512) to 24-bit PCM at 88.2 or 176.4 kHz (`--dsd-rate`); DSD can't be edited, only converted. Also decodes MP3, AAC (`.m4a`, `.aac`), Ogg Vorbis and Opus, to another lossy format or to a 16-bit "listening" WAV named `.from-mp3.wav` (etc.) and marked inside, which the Editor, render and upload refuse; lossy to FLAC or any lossless format is refused. See [What converts to what](https://taperbench.com/convert.html#what-converts-to-what). Tags and album art are copied (not into WAV/AIFF, and Wave64, CAF and AU hold none). SHN files get a seek table appended, as `shorten` does (`--no-seek-table` leaves it out) |
| Listening copies | `taper convert -f mp3 --mp3 V0 FILES` | MP3 V0-V9 or CBR (gapless LAME tag), `--vorbis-quality`, `--opus-kbps`, `--aac-kbps` (Mac and Windows) |
| Test files | `taper test FILES` | Full decode with MD5 check (FLAC, WavPack, APE); a SHN's seek table is checked against its audio |
| Checksum files | `taper checksum create -t md5\|ffp\|st5\|sfv FILES` | `.st5` matches `shntool hash -m` |
| Verify checksum files | `taper checksum verify FILES` | In the app, Tools › Checksums and checks lists each file as OK or FAILED with a summary; pick checksum files or a show folder, or drop checksum files on the window |
| Fix sector boundary errors | `taper fix FILES -d OUTDIR` | Output is byte-identical to `shntool fix`, from TaperBench's own code, not shntool's (`--forward` = `-f`, `--nearest` = `-u`, `--no-pad` = `-n`). Without `-d` the fixed files go beside the originals as `NAME-fixed.wav`, as shntool names them; the originals are never replaced, even with `--force` |
| Check for SBEs | `taper fix --check FILES` | |
| Join | `taper join FILES -o show.flac` | Pads CD audio to a sector boundary like `shntool join`. The joined file is never one of the files joined, even with `--force` |
| Split | `taper split FILE --cue show.cue` | Also `--points FILE`, `--at 3:12.37 ...`, `--every 10` (minutes); names with `-n "%n %t"` |
| Suggest splits | `taper gaps FILE -o points.txt` | One per gap between songs, applause and crowd noise included; check them, then `taper split FILE --points points.txt`. `--sensitivity 1-10`, `--songs N` |
| Cue sheet | `taper cue FILES [--per-file]` | |
| Markers for other editors | `taper markers PROJECT [-f audition\|reaper\|audacity\|protools\|midi\|cue\|csv] [-o FILE]` | A project's splits as markers for Adobe Audition, REAPER, Audacity, Pro Tools, Logic Pro (MIDI), a cue sheet or CSV |
| Compare audio | `taper cmp A B` | |
| Trim silence | `taper trim FILES [--sector-aligned]` | |
| Pad | `taper pad FILES [--begin]` | |
| Strip headers | `taper strip FILES` | Canonical 44-byte WAV header, extra chunks (recorder metadata too) removed |
| Shorten seek tables | `taper skt add\|check\|remove FILES` | The tables players use to jump around a `.shn`, byte-identical to `shorten` 3.6.1's, from TaperBench's own code, not `shorten`'s: appended to the file (`add`, like `shorten -k`) or in a `.skt` beside it (`add --skt`, like `shorten -s`); `remove` is `shorten -e`. `taper info` shows which a file has |
| Torrents | `taper torrent create FOLDER -t URL [--private]`, `taper torrent info`, `taper torrent verify` | |
| Tags | `taper tags show\|set\|copy\|remove FILES` | FLAC, WavPack, APE, MP3, M4A, Ogg, Opus, WAV, AIFF. Album art (`--cover`, `--no-cover`), taper fields (`--venue`, `--source`, `--lineage`, `--taper`, `--field KEY=VALUE`), `--number`, `--titles FILE`, `--from-cue` |
| ReplayGain | `taper replaygain FILES [-n]` | ReplayGain 2.0 (EBU R128 loudness); album gain per folder |
| Resample | `taper resample FILES -r 44100 -b 16 [--dither shaped]` | High-quality sinc resampler; dither `none`, `rpdf`, `tpdf` (default) or `shaped` (noise-shaped) |
| Render a show | `taper render show.ttproj`, `taper render PARTS... --at 4:12 9:30 --titles songs.txt` | The app's Render in one command: joins the parts a recorder split at its file size limit, applies the processing, cuts the tracks and writes them with tags, `.ffp`, info file and a project file. See [Rendering a show](#rendering-a-show) |
| Fades, EQ, normalize | `taper process FILES --fade-in 3 --fade-out 8 --eq highpass:40 --normalize lufs:-16 --true-peak -1` | See [Mastering a set](#mastering-a-set) |
| VST3, CLAP, VST2 and Audio Unit plugins | `taper plugins list`, `taper plugins params NAME`, `taper plugins add-folder FOLDER`, `taper process FILES --plugin "NAME\|PARAM=0.5"` | Effect plugins in the processing chain, with latency compensated |
| Loudness and peaks | `taper levels FILES [-c 7,8]` | Integrated LUFS, sample peak and true peak (dBTP) per file and for the set |
| Clipping | `taper clips FILES [--list]` | Clips (3+ samples in a row at full scale), sample and true peak, and inter-sample overs per channel; `--list` gives each clip's time. Exits 1 if any file clips |
| Polywav ISO tracks | `taper polywav info FILE`, `taper polywav split FILE [-c 1,2] [-g 7,8]` | Channel names from iXML, levels per channel; mono ISO files or stereo pairs |
| De-emphasis | `taper deemph FILES` | For CDs and DATs recorded with 50/15 µs pre-emphasis |
| DC offset | `taper dc [--measure] FILES` | Measures each channel's DC offset, or writes copies without it (each channel's average, rounded to a whole step, subtracted) |
| Repair clicks | `taper repair FILES --at 1:23.450[+MS]`, `taper repair --log RIP.log` | Fills in clicks and short damage (up to 53 ms) from the audio around them, with Audacity's Repair method (least squares autoregression); `--log` repairs the problem sectors a rip log lists, into a `Repaired` folder |
| Batch rename | `taper rename FILES -p "gd77-05-08d1t%n"` | Tokens from tags or position; `-n` previews |
| MP3-source check | `taper lossy-check FILES` | Finds the brick-wall lowpass that lossy encoders leave behind |
| Taper profiles | `taper profile set NAME --taper ... --email ... --source ... --lineage ...` | Saved gear and credits fill in info files; also holds your setlist.fm and phish.net API keys (`list`, `show`, `remove`, `path`); archive.org upload keys live only in the system keychain |
| Band abbreviation | `taper abbr "Grateful Dead" [--online] [--set gd]` | Your list, a built-in list, then the etree wiki's Band Abbreviations page and the Live Music Archive's own item names |
| Setlist | `taper setlist "Goose" 2023-12-31`, `taper setlist --url LINK`, `taper setlist --sources` | From the band's fan site when TaperBench knows one (phish.net, jerrybase.com, allthings.umphreys.com, davematthewsband.com, livefootsteps.org, cure-concerts.de ...), then setlist.fm, then the track titles of the show's recording in the Live Music Archive; or from any show page you link. In the app one search asks them all and offers each site's setlist. Sites whose robots.txt asks programs to stay away (the etree tracker bt.etree.org, and now El Goose and other Songfish sites' APIs) or that answer with a bot check are never read: **Search in your browser** opens them at the show (the tracker's search by date and band), and **Read pasted setlist** reads a torrent description or info file you paste. `--nearby 3` falls back to the band's nearest show, as a guide to what they were playing. Sites of your own go in `setlist-sources.txt` (Show info › My setlist sources), a plain text file in a folder you choose that starts with 31 fan, archive, trading and Usenet sites. Saved on your computer once found (setlist.fm answers for 7 days and then deleted, as its terms ask) |
| Taper naming | `taper name FOLDER --artist ... --date ... [--rename-folder]` | `gd1977-05-08d1t01.flac` tracks and `gd1977-05-08.sbd.miller.flac16` folders (`sts9-2026-11-04` when the abbreviation has a digit, as Render writes); `--two-digit-year`, `-n` previews |
| Right-click menus | `taper integrate install\|uninstall\|status [--app PATH]` | Adds TaperBench to Finder (Quick Actions), Explorer and Linux file managers: open, lengths, test, verify checksums, encode to FLAC, make .ffp/.md5. Also in the app under Tools. See [the guide](https://taperbench.com/right-click.html) |
| Rip a CD | `taper rip [--offset N] [--find-offset FILE] [--test-drive] [--recovery LEVEL] [--speed X] [--no-slow-down] [--image] [--deemphasize] [--burst] [--check-log LOG] [-f FORMAT] [-d DIR]` | Secure, bit-exact ripping of live music from CD-R and CD-RW, to EAC's standard: every sector read twice and re-read where the reads differ (error recovery levels up to 8 identical reads of 82), cache defeat, C2 error pointers, slowing down where reads keep disagreeing, read offset correction (found from a reference rip), overread into the lead-out, a drive test (C2, accurate stream, cache, overread), slower reads for CD-RW; names and tags from the disc's CD-Text; gaps and hidden audio before track 1 kept (and in the cue sheet); pre-emphasis flagged or removed; a file per track or the whole disc as one image with a cue sheet; a log with test and copy CRCs, peak level and track quality and a checksum, a cue sheet and `.ffp`; problem spots repaired into a copy (`taper repair --log`). Linux, macOS and Windows. For archiving live recordings, not for copying commercial CDs |
| Burn a CD | `taper burn CUE\|FILES [--drive D] [--speed X] [--write-offset N] [--blank\|--blank-full] [--simulate] [--no-verify] [--no-cd-text] [--dry-run] [--log FILE]` | Burns a show to an audio CD disc-at-once, exactly as its cue sheet lays it out: gaps (index 00) with their audio, hidden audio before track 1, `PREGAP`/`POSTGAP`, index points, pre-emphasis and copy flags, CD-Text; or files in order, gapless, with tracks off a sector boundary kept seamless. Write offset correction (found by the check), test write, CD-RW blanking. Then reads the disc back securely and compares the table of contents and every track's CRC with the show, in a log with a checksum. libburn on Linux, Disc Recording on macOS, IMAPI2 on Windows (no index 00 marks, CD-Text or test write there). See [the guide](https://taperbench.com/burn.html) |
| Import from disc | `taper import [DISC] --to DIR [--list] [--show NAME] [--retries N]`, `taper import IMAGE.cue --to DIR [-f FORMAT]` | Copies the shows on a data disc (CD-R/RW, DVD±R/RW, BD-R of `.shn`, `.flac`, ... files) to DIR, re-reading spots that don't read and saving unreadable files only as `NAME.damaged`, then checks every copy against the show's `.md5`/`.ffp`/`.st5`/`.sfv` (case-insensitive names, shortened ISO 9660/Joliet names found by checksum and renamed back). Discs of a multi-disc set merge into one folder. Also writes out the tracks of an audio CD image (BIN/CUE) gaplessly. See [the guide](https://taperbench.com/import.html) |
| Download from archive.org | `taper download ITEM --to DIR [--list] [--all]` | Downloads an archive.org item (identifier or link) into DIR/IDENTIFIER, the uploader's files only unless `--all`, checking each against archive.org's MD5 and size; a file that arrives damaged or stalls is tried again, and files already there and matching are kept, so a stopped download can be run again. See [the guide](https://taperbench.com/import.html#download-archive) |
| Case inserts | `taper insert INFO.txt [-k cd,dvd,cassette,dat] [--picture FILE] [--picture2 FILE] [--paper letter\|a4] [-o FILE.pdf]` | Printable CD jewel case front inserts and tray cards, DVD case wraps and cassette and DAT J-cards, at their real sizes on plain paper with cut and fold lines, as a PDF: band, date, venue, the setlist (shrunk and put in columns to fit) and up to two pictures (phone photos turned upright). Also in the app under Tools. See [the guide](https://taperbench.com/inserts.html) |
| Info file | `taper infofile FOLDER [--venue ... --city ...] [--checksums] [--write-tags]` | Etree-style .txt from tags, file names, lengths, your profile and the setlist and show notes (`--setlist-url LINK` to pick the page) |

**32-bit float audio** (common from field recorders such as the Zoom F-series
and Sound Devices MixPre in 32-bit float mode) is kept exactly in WAV, AIFF-C,
Wave64, CAF, AU and WavPack, and can be encoded to MP3, AAC, Ogg Vorbis or Opus. FLAC, APE, SHN,
TTA and ALAC can't store float, so convert with `taper resample -b 24` first (TPDF
dither by default; at 24-bit it's optional, so `--dither none` is just as
good, see the guide's [Dither](docs/src/render.md#dither-24-bit) page). `taper resample -b 32f` goes the other way. 64-bit float WAV is read
and written too.

Folders given as inputs are expanded to the audio files inside them, in the
same order Finder and Explorer show them. Run `taper COMMAND --help` for every option.

Common output options: `-d DIR` (output folder, default: next to the input),
`-f wav|aiff|flac|wv|ape|shn|tta|alac|mp3|ogg|opus`, `-l LEVEL` (FLAC 0-8, default 8), `--force` (replace existing files),
`-j N` (files processed at once for `encode`/`decode`/`convert`/`test`),
`--keep-meta drop|flac|all` (see below).

**Progress.** Long jobs (renders, uploads, rips, burns, copies off data
discs, torrents, batches) show how far they've got: the percent, how much
is done and left (gigabytes, audio time or files), the speed (MB/s, or
"42× real time") and the time left, measured over the last 20 seconds. In
the desktop app this is a progress window you can hide while you keep
working, with **Stop** where stopping is safe; the log gets a progress line
every tenth of the way and a summary at the end. `taper render`, `rip`,
`burn`, `import` and `download` show the same line on the terminal. See
[the guide](https://taperbench.com/getting-started.html#progress).

**Recorder metadata and timecode.** What a field recorder writes into its
WAV files (Broadcast WAV `bext`, iXML, marks, and the timecode video editors
sync by) is kept in FLAC output the way `flac --keep-foreign-metadata` keeps
it, and in WAV output with `--keep-meta all`. Each split track, trimmed or
padded file gets its own time reference (where it starts, to the sample),
resampling rescales it, and processed audio gets a coding history line. RF64
and BW64 files over 4 GB are read, and WAV output past 4 GB is written as
RF64. See [the guide](https://taperbench.com/recorder-metadata.html).

### Mastering a set

TaperBench isn't a full audio workstation, but `taper process` (and the
desktop app's Editor tab) does the common finishing steps. The files given are
one set, in order. When they share a format they are treated as one recording
cut into tracks: EQ, resampling and plugins run straight across the track
changes, so music that carries on over a split comes out without a click
(`--per-track` processes each file on its own):

- **Fades**: `--fade-in S` on the start of the first file and `--fade-out S` on
  the end of the last, in seconds; `--fade-curve linear|sine|log`.
- **EQ** (repeat `--eq`): `highpass:40`, `lowpass:18k`, `low-shelf:120:-2`,
  `high-shelf:8k:+1.5`, `peak:3k:-1.5:1.4` (type:frequency:gain dB:Q).
- **Normalization**: `--normalize lufs:-16` (integrated loudness, EBU R128),
  `peak:-1` (sample peak) or `tp:-1` (true peak). One gain for the whole set,
  so the songs keep their levels relative to each other; `--per-track` does each
  file on its own. `--true-peak -1` lowers the gain if inter-sample peaks would
  go over -1 dBTP. `--gain DB` adds a fixed change. `-n` measures without writing.
- **Dither**: `-b 16 --dither shaped` (or `none`, `rpdf`, `tpdf`). Noise shaping
  moves the dither noise above 15 kHz at 44.1/48 kHz. Dither matters going to
  16-bit. Going to 24-bit (32-bit float to 24-bit FLAC, say) it's optional:
  the rounding is about 140 dB down, far under any recording's own noise, so
  `tpdf` (the default) and `none` sound the same.
- **Tracks** (`-t`, repeatable): `-t CH[,pan=P][,gain=DB][,eq=BAND]...[,mute][,solo][,invert][,mono]`
  splits a recording into per-channel tracks, each with its own EQ, gain, pan
  (-1 to 1, or L, C, R, L30, R75), polarity, mute and solo, then mixes them back
  to stereo (or `--mono`). The source files are never changed. Without `pan=` a
  channel stays where it is, so `-t 1,eq=low-shelf:200:+3 -t 2` changes only the
  left side of a stereo file. Channels without a `-t` are left out.
  `-t 3+4` makes channels 3 and 4 one stereo track (its EQ on both sides, its
  pan a balance), and `,mono` averages a stereo track into one channel in the
  centre (or centres a one-channel track).
- **Combine files** (`--combine`): reads the inputs side by side as one
  recording, for example separate left and right mic files, with their channels
  numbered one after another for `-t`. `-o show.flac` names the output.
- **Plugins** (`--plugin`, repeatable, in order): VST3, CLAP and VST2 effect
  plugins from the standard folders, your own plugin folders (`taper plugins
  add-folder FOLDER`, or **Plugin folders** in the app), `TAPERBENCH_PLUGIN_PATH`,
  `VST3_PATH`, `CLAP_PATH`, `VST_PATH` or `LXVST_PATH`, and on macOS the installed Audio Units, as
  `"NAME|PARAM=VALUE|..."` with values from 0 to 1. `taper plugins params
  NAME` lists a plugin's parameters. NAME is the plugin's name or ID, or the
  path of its bundle or library (`.vst3`, `.clap`, `.vst`, `.dll`, `.so`); a plain name is never
  looked for as a folder where the command runs. In the app, each plugin opens in its own
  window with its real interface (macOS, Windows and Linux; an Audio Unit
  without one of its own gets Apple's generic view), with sliders as a
  fallback. Only VST3, CLAP and VST2 plugins in the standard folders, your own
  plugin folders, `TAPERBENCH_PLUGIN_PATH`, or a bundle or folder you name
  (`-p`) are loaded,
  never one a project file points at elsewhere; Audio Units are only ever
  taken from macOS's own list of installed ones. Each file goes through the
  plugins on its own, so a reverb tail doesn't carry from one track into the
  next; join first if you need that. VST2 support contains no code from
  Steinberg's VST2 SDK (no longer licensed) or any other project; see
  [How the VST2 support was written](docs/src/vst2-provenance.md). The Linux command-line build is fully static and can't
  load plugins: use the desktop app there.
- **Stereo width** (`-w`): 0 is mono, 1 as recorded, above 1 wider (mid/side).
- **Recenter** (`--recenter[=PERCENT]`): automatically pulls an off-center
  stereo image back to the middle, following a lean that drifts. Only each
  side's level changes, so width and mono compatibility are kept.
  `--recenter-response SECS` sets how fast it follows, `--recenter-bands`
  corrects four frequency bands separately, and `--mono-bass HZ` makes the
  low end mono. Also in the Editor tab, with a switch to compare.
- **Polywav ISO tracks**: `-c 7,8` keeps only those channels of a multitrack
  recorder file (count from 1), for example the audience pair from a 32-bit
  float polywav.

Loudness and true peak match ffmpeg's `ebur128` filter. Order of processing:
channels, tracks (per-track EQ, gain, pan), sample rate, recenter, width, EQ, plugins, fades, gain,
dither. Samples that come through untouched stay bit-exact (no dither is added
to them).

```sh
taper process d1t*.flac d2t*.flac --fade-in 2 --fade-out 10 \
    --eq highpass:30 --normalize lufs:-16 --true-peak -1 -d mastered
taper process SD_0001.wav -c 7,8 -b 24 -f flac -d aud   # 32-bit float poly to 24-bit FLAC
taper process show.wav -t 1,eq=hp:120 -t 2 -w 1.2       # EQ the left channel only, widen a little
taper process --combine L.wav R.wav -t 1,pan=L80 -t 2,pan=R80 -o show.flac
```

### Rendering a show

The desktop app follows a taping session: **Files** (the recording: one
WAV, the parts a recorder split at its file size limit, or a polywav), **Show
info** (the details for the tags and the info file), **Editor** (listen,
fix the sound, mark the songs), **Render** (write the finished tracks) and
**Upload** (share them: the Live Music Archive or its Taper's Section, a
copy to a NAS or a Dropbox / Google Drive / Box / OneDrive / iCloud Drive /
Proton Drive folder, or a
.torrent). Photos from the show go on Show info with the details: one is the
cover (the tracks' album art and the picture archive.org shows next to its
player), and Render writes them all into the show folder, named after the
show (phones' HEIC photos become JPEGs, shrunk and without their GPS
position). Nothing is written
until you render, and your original files are never changed. **Save project**
keeps all of it in a `.ttproj` file, and Render saves one with the tracks.

`taper render` does the same render from the command line, so a project can be
rendered again (after fixing a split or a tag in the app), in another format,
or on another computer:

```sh
taper render "1977-05-08 Grateful Dead.ttproj"               # as the app saved it
taper render show.ttproj -f mp3 -d ~/Music/mp3s --no-project  # listening copies
taper render show.ttproj --dry-run                            # what it would write
taper render show.ttproj --cover stage.heic --photos ticket.jpg rig.jpg  # with show photos
```

Or give it the recording's files and the splits, without the app:

```sh
taper render ZOOM0001.WAV ZOOM0001_002.WAV --at 4:12 9:30.500 \
    --titles songs.txt --artist "The Band" --date 2024-05-04
taper render SD_0001.wav --channels 7,8 --cue show.cue -b 16 --dither shaped
taper render show.wav --at 4:12 9:30.500 --start 0:21.400 --end 118:02
```

Files are joined end to end (`--side-by-side` puts each on its own track
instead, for separate mic files). `--titles` reads one song per line;
blank lines (between sets) are skipped, and a line of just `-` leaves a
track untitled. Tracks are named the etree way,
`goose2026-11-04t01.flac` (`d1t01` with discs, `s1t01` with
`--set-numbers`), and go into a folder named the same way
(`goose2026-11-04`), next to the recording (`-d` names the exact folder).
`-n` and `--folder` take wildcard patterns such as
`{abbr}{date}{extra}{disc}{set}t{track}`, `--abbr` and `--extra` set the
abbreviation and the Name extra, and song titles stay out of file names
unless the pattern has `{title}` (see [File names](docs/src/render.md#file-names)).
Each comes with tags, an `.ffp`, an info file (once `--artist` and
`--date` say whose show it is) and a project file to open in the app; `--md5`, `--write-cue`, `--no-info`,
`--no-tags` and `--no-project` change what goes with them, and `--force`
replaces tracks already there. `--start` and `--end` trim the head and tail
off the show, and `--cut FROM-TO` cuts out a set break in the middle. `--tracks 3,7` writes only those tracks, exactly as a whole
render would (to redo a fixed song in the show's folder). Settings that don't apply to the format take no effect, as on
the app's Render tab: MP3, AAC, Ogg and Opus get the audio at full precision (no
`-b` or `--dither`), Opus always runs at 48 kHz and AAC at 44.1 or 48 kHz (no `-r`), the `.ffp` is
FLAC's alone, and SHN, TTA, Wave64, CAF and AU get no tags; `taper render` warns when one is
given.

### Splitting a show into tracks (desktop app)

The Editor tab is laid out like a recording program: one waveform lane per
channel, with its track's mute, solo, polarity, pan, level and FX at its left end (a stereo
file is one stereo track across its two lanes), a
mixer dock along the bottom (a strip per track plus the master), the
processing panel (fades, EQ, plugins, level) on the left, and the split list on
the right (number, set, start, length and title of each track, with a trash
can to delete a split; the set column fills down, so one pick places a whole
set). Drag the lines between the parts to resize them: the panes, the
track controls' width, the overview strip's height and each lane's height
(double-click a line to put it back); squeezed, a mixer strip keeps its
buttons and name in place and only its fader gets shorter, and nothing in
the window is ever drawn over anything else. Scroll to zoom, scroll sideways (Shift+wheel, or
drag the overview strip, or right- or middle-drag the waveform, so a mouse
without a wheel can too) to move, Page Up / Page Down and F to move and fit from the keyboard, click to place the playhead and press Space to play; Space again stops and puts the playhead back where you started (turn off **Return on stop** to have it stay where it stopped). Drag the playhead to **scrub**: the audio follows your hand like tape on a reel to reel, slow and low or fast and high, backwards when you drag back (turn off **Scrub** to drag silently). While it plays, the
mixer, every track's and the master's **FX chain** (VST3, CLAP, VST2 and Audio Unit plugins, switched on
and off live, picked from a list you can search by name, maker or kind of effect and group by kind or maker),
stereo width, EQ and extra gain are heard live. For a matrix of several
sources, pick tracks (click, Ctrl/Cmd-click, Shift-click) and right-click to put them in an
**FX group** that shares one plugin chain (one EQ for both cardioids, one compressor for both
omnis), **join** two tracks into one stereo track or **split** a stereo track into L and R,
or **make them mono**. **Recenter
stereo** fixes a recording that leans to one side, live while it plays, with a
gauge showing the lean.

Press S (or double-click) to start a new track, drag a split to move it, and
Delete to remove it (**Keep names in order** then moves the setlist names
back down if the deleted split was a false one). Splits snap to CD frames (1/75 s) by default. Drag the
brackets at the ends of the waveform (or press [ and ] at the playhead) to
trim off the tape that ran before and after the show, and the small squares
inside them, or beside a split, to fade the show or a single track in and
out; the fades are drawn as curves over the lanes, and Undo takes any of it
back. A set break left running between two splits is cut out the same way
(**Cut set break**, B), and a recording of the opener and the headliner
(or a festival stage's whole day of acts) is divided into a show for each with **Split into shows…**: each gets its own
folder, its part of the audio copied sample for sample into a new WAV, and
its own project. A cue sheet
next to the file is loaded automatically and **Import cue…** reads one;
**Export markers…** saves the splits, with titles and sets, as markers for
Adobe Audition, REAPER, Audacity, Pro Tools, Logic Pro (MIDI markers), a
cue sheet or a spreadsheet, to fine-tune them in another editor (also
`taper markers`). The Render tab writes one file per
track, named the etree way (`goose2026-11-04t01.flac`); titles go in the
tags, and into file names only when you add `{title}` to the pattern.

### Levels and clipping (desktop app)

On the Editor's master strip (or under the transport buttons when the mixer
is hidden), two peak meters (left and right) show what you hear, after the
mixer, EQ, FX and gain. They jump up at
once and fall back slowly, like a recorder's meters; the number beside each is
the loudest peak so far. **CLIP** lights when three samples in a row hit full
scale (0 dBFS), or the sound goes over it, and stays lit until you click it.

The editor also checks the whole file for clipping as soon as it opens it.
Clips show as red bands on the waveform (and red ticks on the overview strip),
and **Previous clip** / **Next clip** (Shift+C / C) move the playhead from one
to the next. Hover over the summary for each channel's peak and true peak.

### Example: prepare a show for trading

```sh
taper fix --check wav/                 # any sector boundary errors?
taper fix -d fixed wav/                # fix them
taper encode -d flac16 --ffp --md5 fixed/
taper test flac16/
taper torrent create flac16 -t https://tracker.example/announce --private
```

## Roadmap

1. **Command-line core** (done): WAV, AIFF and FLAC; checksums; all shntool
   functions (`len` with `--totals` and `--by-disc`); torrents.
2. **More formats and tags** (done): SHN (with seek tables), APE, WavPack,
   TTA, ALAC; MP3, Opus, Vorbis, AAC (Mac and Windows); 32- and 64-bit float; tag editing with
   album art; ReplayGain, de-emphasis, resampling, batch rename, MP3-source
   detection; fades, EQ, LUFS/true-peak normalization, dither, polywav ISO
   tracks; VST3, CLAP, VST2 and Audio Unit plugins; recorder metadata
   (Broadcast WAV, iXML, marks, timecode) and RF64 kept through every
   step.
3. **Info files and naming** (done, command line and app): etree-style info
   .txt generation, taper file naming, band abbreviation lookup, setlist
   lookup from setlist.fm, band fan sites (phish.net, jerrybase.com and
   more) and the Live Music Archive, your own setlist sources in a plain
   text file, browser searches for sites that keep programs out (the etree
   tracker), pasted torrent descriptions, saved taper profiles (name,
   email, gear).
4. **Desktop app** (done): numbered tabs that follow the taping workflow
   (1 Files, 2 Show info, 3 Editor, 4 Render, 5 Upload, plus Tools), each
   with one main button at the bottom right, with drag and
   drop, a job queue, tooltips with Learn more links into the user guide,
   light and dark themes that follow the computer's setting (or a fixed
   choice, under Theme) plus five retro themes after old taping gear and
   screens, a Settings window (text size, reduce motion, new-project
   defaults), and projects (`.ttproj`) that save the whole show. Files joins the
   parts a recorder split at its size limit and handles polywavs; Render writes tracks, tags,
   checksums, cue sheet and info file in one pass (also `taper render`),
   the info file saying what the show was recorded in (down to the poly
   WAV's ISO tracks), the encoder settings and briefly what was done;
   Show info holds the tags, show photos and their cover (drag and drop), profile and setlist;
   Tools has Convert, checksums, Fix SBEs, Edit tags, ReplayGain, resample,
   rename, torrents, CD ripping and burning, import from disc, printable
   case inserts and J-cards and the shntool functions, and
   adds right-click menus to Finder, Explorer and Linux file managers.
5. **Waveform editor** (first version done): track lanes and a mixer dock,
   waveform with zoom, playback with the live mixer, EQ, FX chains (plugins
   open in their own windows on macOS, Windows and Linux) and stereo
   recentering, peak meters and clip finding, split markers, suggested
   splits in the gaps between songs (applause included) for you to accept
   or dismiss, trimming the head and tail and fading the show or single
   tracks by dragging on the waveform, cutting out set breaks, splitting a
   recording of more than one band into separate shows, cue sheet import/export, marker export for other editors (Audition, REAPER, Audacity, Pro Tools, Logic), resizable
   panes, track controls, overview strip and lanes that remember their
   size. Long SHN, APE and TTA recordings are read and written as they
   stream, without holding the whole show in memory.
6. **Archive.org upload** (done): uploads to the Live Music Archive and to
   its Taper's Section (taper-friendly bands without an LMA collection),
   picked from a look-up of the band on the LMA, with pre-upload checks (identifier free, no lossy files, the band's LMA
   collection for the LMA; FLAC/WAV/AIFF, an info file and an etree-style
   identifier for the Taper's Section; tagged tracks), your own extra
   subjects, long descriptions written once the files are in, a forgotten
   `taperssection` subject added afterwards, archive.org's own web
   uploader opened with the details filled in, plus copying to a NAS or
   cloud-synced folder and torrents. Uploaders read the LMA's rules
   before their first upload; the
   band's policy notes are shown and their flags enforced (no soundboards,
   limited dates, approval first), banned sources such as nugs or stream
   rips are refused (words that can mean either, such as iTunes, are asked
   about instead), and each upload confirms what can't be checked.
   archive.org checks every file's MD5 as it arrives, and an upload that
   stopped partway can be finished, sending only what is missing.
   The band's notes are read fresh before each upload, and recordings of
   the same show already on archive.org are listed to avoid duplicates.
   **Check on archive.org** later compares the item with the folder, MD5
   by MD5, and shows whether archive.org has made the MP3s; **Update
   details on archive.org** fixes an uploaded item's details from Show info.
   Tools › Download from archive.org (`taper download`) brings a show back
   down, every file checked against archive.org's MD5. Show photos
   (on Show info, written by Render; Upload › Show photos adds more later)
   puts a taper's phone pictures in the show folder: HEIC becomes JPEG,
   large photos shrink to the LMA's 1000 pixels, GPS positions come out,
   and the cover, for archive.org's player, is named to come first.
7. **CD extraction and desktop integration** (done): secure ripping of live
   recordings from CD-R and CD-RW (`taper rip`, Tools › Rip a CD): two
   reads and re-reads, C2 error pointers, read offset correction, slower
   reads for CD-RW and where reads disagree, peak level and track quality,
   a disc image with a cue sheet, repair of problem spots, CD-Text names, gaps and hidden track 1 audio kept in
   the cue sheet, pre-emphasis flagged or removed. Right-click menus in
   Finder (Quick Actions), Explorer and Linux file managers (GNOME Files,
   Caja, Nemo, Dolphin). Ripping is for archiving live music: TaperBench
   doesn't look discs up in databases of commercial CDs.
   Burning shows to audio CD disc-at-once (`taper burn`, Tools › Burn a
   CD), exactly as the cue sheet says (gaps, hidden audio, flags,
   CD-Text), with write offset correction and a secure read-back check.
   Importing shows from aging data discs (CD-R, DVD, BD-R) with retries
   over unreadable spots and checks against the shows' checksum files, and
   audio CD images (BIN/CUE) (`taper import`, Tools › Import from disc).
   Still to come: reading `.iso`, CloneCD and Nero images directly.

## Building from source

Install Rust 1.95 or later (https://rustup.rs), CMake and a C compiler (on Linux, also
the ALSA headers: `libasound2-dev` on Debian and Ubuntu), then:

```sh
cargo build --release      # target/release/taper and target/release/taperbench
cargo test
```

1.95 is the oldest Rust that builds TaperBench (CI builds it with 1.95
on every full run, as well as with the latest stable). CI checks the code with
Clippy from the latest stable Rust (`cargo clippy --all-targets -- -D
warnings`); an older Clippy may suggest changes that stable no longer
does (or not know a lint `Cargo.toml` names), which doesn't mean
anything is wrong.

`cargo test` includes end-to-end tests of whole taper workflows on
generated recordings, a check that every encoder and audio process makes
the same bytes on Linux, macOS and Windows, and checks against `flac`,
`shntool`, WavPack and `ffmpeg` when they are installed. CI runs them all
on each platform, along with an import from a real (mounted) disc image.
[TESTING.md](TESTING.md) describes them and how to add one.

CI (`.github/workflows/ci.yml`) runs once per pull request, and on pushes
only to `main` and `v*` tags. A pull request that changes only
documentation (`docs/`, Markdown files such as `README.md` and
`CHANGELOG.md`, and screenshots) runs just the Linux tests, which check
every tooltip's help link, and the guide build; the macOS and Windows
tests, the license check and the builds are skipped. Every other pull
request runs the fast lane: the tests on Linux, macOS and Windows, the
license check and the static Linux x86_64 `taper` build. The full build
matrix (every download listed above) runs on pushes to `main`, on tags
and releases, and on pull requests that change `Cargo.toml`,
`Cargo.lock`, a `build.rs`, `ci/`, `.github/` or the license files the
downloads carry; its builds are kept as
downloads under the run's **Artifacts**, so you can try them. To build
everything for another branch, run
`gh workflow run ci.yml --ref <branch>` (this never publishes a release).

When GitHub has no macOS runner free, it cancels the waiting job after
about 15 minutes. `.github/workflows/retry-no-runner.yml` then re-runs the
failed jobs by itself (only when every failed job got no runner, never
after a real failure, and at most 6 attempts in all), for pull requests,
`main` and releases alike; see [TESTING.md](TESTING.md).

To report a problem or send a change, see
[CONTRIBUTING.md](CONTRIBUTING.md); to report a security problem
privately, see [SECURITY.md](SECURITY.md). Contributors (and Claude) should
follow the project rules in [CLAUDE.md](CLAUDE.md). [SPEC.md](SPEC.md) says what TaperBench does, what's
out of scope and what 1.0 means; [STATUS.md](STATUS.md) says where things
stand and what's next.

Dependabot (`.github/dependabot.yml`) opens weekly PRs that update the
GitHub Actions the workflows use and the Rust crates in `Cargo.lock`, and
monthly ones for the hash-pinned Python packages CI installs (the demo
videos' and the disc image test's). CI runs on each one, license check
included. Every action is pinned to a full
commit SHA, with its version in a comment beside it.
`.github/workflows/advisories.yml` checks `Cargo.lock` against the RustSec
advisory database (`cargo deny check advisories`) on every change to the
dependencies and every Monday, so a crate with a published security
advisory is noticed even between Dependabot updates.

## Making a release

Releases are automatic. Open a PR that sets `version` under
`[workspace.package]` in `Cargo.toml` to the new version and turns the
CHANGELOG's **Unreleased** heading into that version. When it merges,
`.github/workflows/release.yml` sees that tag `v<version>` doesn't exist
yet, tags the merged commit, and runs the CI build and release jobs, which
publish every download on the Releases page, with the source archive
`ci/source-archive.sh` makes (and checks to build offline, from an empty
Cargo home, before anything is published). The release's notes are that
version's CHANGELOG section, followed by GitHub's list of merged pull
requests, so write the section for people downloading it, with full links
rather than links to files in the repository. Then `videos.yml` builds the
demo videos, attaches them to the same release and republishes the guide.
Versions `0.x` are published as pre-releases; from `1.0.0` on they are full
releases.

It never moves or replaces a tag: if `v<version>` already exists, a push
to main releases nothing. Pushing a `v*` tag by hand still works too.

## Acknowledgements

TaperBench thanks these people for being part of the project:

- Brian Price brian@liverecording.org (aka phanophish)

The desktop app shows the same list in **Help › About TaperBench**, and the
guide has it under
[Acknowledgements](https://taperbench.com/licenses.html#acknowledgements).
[ACKNOWLEDGEMENTS.md](ACKNOWLEDGEMENTS.md) is the one list they all come
from, and says how to add someone.

## License

TaperBench is free software under the GNU General Public License. Its source
code is under version 3 or later (GPL-3.0-or-later). The programs in each
release are built with two LGPL-3.0-only crates (the Rust bindings to the
LAME MP3 encoder), so the release downloads as a whole are under version 3
only (GPL-3.0-only). See [LICENSE](LICENSE) and
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md#audio-codec-libraries-written-in-c). Copyright ©
2026 Michael B Lindsey.

**TEAM KANSASOURI - ARCHIVING SINCE 1997**

In the desktop app, **Help › About TaperBench** shows the version and build,
links to this repository, and the license, third-party notices, acknowledgements, privacy
note and no-warranty note, which the guide also has
([About, license and privacy](https://taperbench.com/licenses.html)).
In short: TaperBench collects nothing about you and goes online only when
you ask it to (a setlist or band abbreviation lookup, an archive.org
upload, a link, or an update check if you turn that on in Settings). There's no
separate user agreement; the GPL is its only license.

It includes code from other open-source projects, all under licenses that
allow this: libFLAC, libogg, libvorbis (aoTuV), libopus and WavPack (BSD),
LAME (LGPL), Rust codecs for Monkey's Audio, Shorten, TTA and Apple Lossless
(MIT / Apache-2.0; the Monkey's Audio decoder is based on Matthew T. Ashland's
BSD-licensed SDK; the ALAC encoder is a lightly changed copy of the
`alac-encoder` crate, a port of Apple's Apache-licensed encoder, © 2011
Apple Inc., and the ALAC decoder a lightly changed copy of the `alac`
crate), VST 3
bindings made from Steinberg's MIT-licensed VST 3 SDK, CLAP bindings made
from the MIT-licensed CLAP headers (VST2 hosting is TaperBench's own, with
no SDK or other project's code), the repair method of Audacity's Repair
effect (ported from its GPL-2.0-or-later `InterpolateAudio.cpp`, used under
GPL-3.0-or-later), libebur128's K-weighting filter constants for loudness
(MIT), the egui toolkit and its fonts, and several hundred Rust
crates.
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists them with their
copyright notices, the [licenses](licenses/) folder holds the license texts
of the C libraries and fonts, and
[THIRD_PARTY_LICENSES.html](THIRD_PARTY_LICENSES.html) has the license of
every Rust crate. All three come with each release, and `taper licenses`
prints the notices. CI runs `cargo deny check licenses` so a dependency
under a license that doesn't fit GPL-3.0 can't slip in, checks that
THIRD_PARTY_LICENSES.html matches `Cargo.lock`, and checks that the
vendored WavPack and libburn sources are still the unaltered releases.

**Acknowledgments.** TaperBench thanks the developers of xACT, Trader's
Little Helper, CD Wave, Exact Audio Copy (EAC) and X Lossless Decoder (XLD),
whose features and workflows inspired many of its own, and Cockos, whose
REAPER inspired how the Editor works.
It is also deliberately compatible with shntool's `len`, `hash` and `fix`
and with the checksum, cue and info files traders share: it matches them by
implementing the same behavior, not by using these programs' code.

TaperBench is developed independently and is not affiliated with, sponsored
by or endorsed by any of these programs or their developers, including
Cockos Incorporated. It contains none of their code, icons, images or text. VST® is a registered trademark
of Steinberg Media Technologies GmbH. REAPER, setlist.fm, phish.net, the Internet
Archive and the cloud storage services named here are trademarks of their
owners and are named only to say what TaperBench works with or was
inspired by.
