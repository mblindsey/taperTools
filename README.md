# TaperTools

Lossless audio utilities for recording and trading live concerts, in one
self-contained program for Windows, macOS and Linux.

TaperTools brings together the features of
[xACT](http://xact.scottcbrown.org/),
[Trader's Little Helper](https://tlh.easytree.org/) and
[CD Wave](http://www.milosoftware.com/en/index.php?body=cdwave.php). It is a new
program: none of their code or binaries are included. Every codec is built
into the binary (libFLAC, WavPack, LAME, libvorbis, libopus and pure-Rust
Monkey's Audio, Shorten and TTA), so there is nothing else to install.

There are two programs: `taper`, the command-line tool, and `tapertools`, the
desktop app (file list with drag and drop, and tabs for converting, verifying,
fixing SBEs, tags, info files, tools and taper profiles). A desktop GUI and a waveform
editor come next (see [Roadmap](#roadmap)).

## Download

Every push to `main` builds binaries for:

| System | File |
| --- | --- |
| Windows 10/11 (x64) | `taper-windows-x86_64.exe` |
| macOS 11+ (Apple Silicon and Intel) | `taper-macos-universal` |
| Linux x64 / arm64 (static, any distribution) | `taper-linux-x86_64`, `taper-linux-arm64` |
| Desktop app | `tapertools-windows-x86_64.exe`, `tapertools-macos-universal`, `tapertools-linux-x86_64` (glibc, Ubuntu 22.04 or newer) |

Tagged versions (`v0.1.0`, ...) are published on the Releases page. Builds of
other commits are under the Actions tab, in each run's artifacts.

## What it does

| Task | Command | Notes |
| --- | --- | --- |
| Show lengths and problems | `taper len FILES` | Same columns as `shntool len`: SBEs, short tracks, non-canonical headers, extra chunks, truncation |
| Show details | `taper info FILES` | Includes the FLAC MD5 (ffp) |
| Encode to FLAC | `taper encode FILES [-l 0-8] [--ffp] [--md5]` | Verifies while encoding; `--ffp`/`--md5` write checksum files per folder |
| Decode to WAV | `taper decode FILES` | |
| Convert between formats | `taper convert -f FORMAT FILES` | Reads WAV, AIFF, FLAC, WavPack, APE, SHN, TTA; writes those plus MP3, Ogg Vorbis and Opus. Tags and album art are copied (not into WAV/AIFF) |
| Listening copies | `taper convert -f mp3 --mp3 V0 FILES` | MP3 V0-V9 or CBR (gapless LAME tag), `--vorbis-quality`, `--opus-kbps` |
| Test files | `taper test FILES` | Full decode with MD5 check (FLAC, WavPack, APE) |
| Checksum files | `taper checksum create -t md5\|ffp\|st5\|sfv FILES` | `.st5` matches `shntool hash -m` |
| Verify checksum files | `taper checksum verify FILES` | |
| Fix sector boundary errors | `taper fix FILES -d OUTDIR` | Output is byte-identical to `shntool fix` (`--forward` = `-f`, `--nearest` = `-u`, `--no-pad` = `-n`) |
| Check for SBEs | `taper fix --check FILES` | |
| Join | `taper join FILES -o show.flac` | Pads CD audio to a sector boundary like `shntool join` |
| Split | `taper split FILE --cue show.cue` | Also `--points FILE`, `--at 3:12.37 ...`, `--every 10` (minutes); names with `-n "%n %t"` |
| Cue sheet | `taper cue FILES [--per-file]` | |
| Compare audio | `taper cmp A B` | |
| Trim silence | `taper trim FILES [--sector-aligned]` | |
| Pad | `taper pad FILES [--begin]` | |
| Strip headers | `taper strip FILES` | Canonical 44-byte WAV header, extra chunks removed |
| Torrents | `taper torrent create FOLDER -t URL [--private]`, `taper torrent info`, `taper torrent verify` | |
| Tags | `taper tags show\|set\|copy\|remove FILES` | FLAC, WavPack, APE, MP3, M4A, Ogg, Opus, WAV, AIFF. Album art (`--cover`), taper fields (`--venue`, `--source`, `--lineage`, `--taper`, `--field KEY=VALUE`), `--number`, `--titles FILE`, `--from-cue` |
| ReplayGain | `taper replaygain FILES [-n]` | ReplayGain 2.0 (EBU R128 loudness); album gain per folder |
| Resample | `taper resample FILES -r 44100 -b 16` | High-quality sinc resampler, TPDF dither |
| De-emphasis | `taper deemph FILES` | For CDs and DATs recorded with 50/15 µs pre-emphasis |
| Batch rename | `taper rename FILES -p "gd77-05-08d1t%n"` | Tokens from tags or position; `-n` previews |
| MP3-source check | `taper lossy-check FILES` | Finds the brick-wall lowpass that lossy encoders leave behind |
| Taper profiles | `taper profile set NAME --taper ... --email ... --source ... --lineage ...` | Saved gear and credits fill in info files; also holds your setlist.fm and archive.org keys (`list`, `show`, `remove`, `path`) |
| Band abbreviation | `taper abbr "Grateful Dead" [--online] [--set gd]` | Your list, a built-in list, then the Live Music Archive's own item names |
| Setlist | `taper setlist "Phish" 1997-11-22` | From setlist.fm with your own free API key |
| Taper naming | `taper name FOLDER --artist ... --date ... [--rename-folder]` | `gd1977-05-08d1t01.flac` tracks and `gd1977-05-08.sbd.miller.flac16` folders; `--two-digit-year`, `-n` previews |
| Info file | `taper infofile FOLDER [--venue ... --city ...] [--checksums] [--write-tags]` | Etree-style .txt from tags, file names, lengths, your profile and the setlist.fm setlist |

**32-bit float audio** (common from field recorders such as the Zoom F-series
and Sound Devices MixPre in 32-bit float mode) is kept exactly in WAV, AIFF-C
and WavPack, and can be encoded to MP3, Ogg Vorbis or Opus. FLAC, APE, SHN and
TTA can't store float, so convert with `taper resample -b 24` first (it
dithers). `taper resample -b 32f` goes the other way. 64-bit float WAV is read
and written too.

Folders given as inputs are expanded to the audio files inside them, in the
same order Finder and Explorer show them. Run `taper COMMAND --help` for every option.

Common output options: `-d DIR` (output folder, default: next to the input),
`-f wav|aiff|flac|wv|ape|shn|tta|mp3|ogg|opus`, `-l LEVEL` (FLAC 0-8, default 8), `--force` (replace existing files),
`-j N` (files processed at once for `encode`/`decode`/`convert`/`test`).

### Example: prepare a show for trading

```sh
taper fix --check wav/                 # any sector boundary errors?
taper fix -d fixed wav/                # fix them
taper encode -d flac16 --ffp --md5 fixed/
taper test flac16/
taper torrent create flac16 -t https://tracker.example/announce --private
```

## Roadmap

1. **Command-line core** (done): WAV, AIFF and FLAC; checksums; all shntool functions; torrents.
2. **More formats and tags** (done): SHN, APE, WavPack, TTA; MP3, Opus, Vorbis; tag editing with album art; ReplayGain, de-emphasis, resampling, batch rename, MP3-source detection. Still to come: SHN seek tables (.skt), ALAC.
3. **Info files and naming** (command line done): etree-style info .txt generation, taper file naming, band abbreviation lookup, setlist lookup, saved taper profiles (name, email, gear).
4. **Desktop GUI** (first version done): tabbed window with drag and drop and a job queue.
5. **Waveform editor**: zoom, play, split markers, auto-split on silence, cue sheets, recording.
6. **CD extraction and desktop integration**: secure ripping, MusicBrainz/GnuDB lookup, right-click menus.
7. **Archive.org upload**: Live Music Archive and Taper's Section uploads with pre-upload checks.

## Building from source

Install Rust (https://rustup.rs), CMake and a C compiler, then:

```sh
cargo build --release      # binary at target/release/taper
cargo test
```

## License

GPL-3.0-or-later. See [LICENSE](LICENSE). Bundled libraries: libFLAC, libvorbis
(aoTuV), libopus and libogg (BSD); WavPack (BSD); LAME (LGPL).
