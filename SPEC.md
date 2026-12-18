# TaperBench specification

What TaperBench must do, for whom, and what 1.0 means. CLAUDE.md has
the working rules; STATUS.md has where things stand.

## What it is and who it's for
TaperBench takes concert tapes that were already recorded in the field,
with microphones and a recorder, and gets them ready to share. It is one
self-contained program (a desktop app and the `taper` command line) with
every codec built in.

It is for tapers: people who record shows and share them with other fans,
usually through the Live Music Archive and trading sites. They expect the
exactness of the classic tools (shntool, xACT, CDWave, `flac`, `shorten`).
Users range from new tapers, who need the guided workflow and tooltips, to
experienced tapers and archivists who use the command line and the Tools tab
on large batches and old collections.

## The main path
This must work well before anything else:
1. **Files**: add the recording, usually WAV or Broadcast WAV (bit depth
   and sample rate vary by show), possibly split by the recorder into consecutive
   files (commonly near 2 GB or 4 GB, or a smaller size set on the recorder), or a polywav. Recorder metadata and timecode are kept. Naming convention
   follows etree standards.
2. **Show info**: artist, date, venue, source, lineage, taper, setlist
   (looked up online or pasted).
3. **Editor**: listen, set splits between songs, trims and fades, levels,
   EQ and plugins. Nothing is written here.
4. **Render**: write FLAC tracks (usually), with tags, `.ffp`, `.md5`,
   info file and cue sheet, in one pass, sample for sample.
5. **Upload**: to the Live Music Archive, a shared folder, or a torrent,
   with the taper's photos from the show added to the folder (HEIC made
   JPEG, shrunk, GPS position removed).

## Also in scope
- Legacy formats, read and written: SHN (with seek tables), APE, TTA,
  WavPack, ALAC, AIFF, Wave64, CAF and AU; DSD (DSF, DSDIFF, WSD) read and
  converted to PCM; lossy copies (MP3, Ogg Vorbis, Opus, and AAC on Mac
  and Windows) for listening, never made into FLAC.
- CD sector boundary (SBE) checks and fixes; shntool functions (len, info,
  join, split, cmp, cue, trim, pad, strip).
- Checksums (`.ffp`, `.md5`, `.st5`, `.sfv`), tests, tags, ReplayGain,
  resampling, renaming, torrents.
- Secure, bit-exact ripping of live recordings on CD-R and CD-RW, with
  error checking, to archive them; burning a show to CD-R disc-at-once,
  read back and checked.
- Copying shows off data discs (CD-R/RW, DVD±R/RW, BD-R) and checking the
  copies against their checksum files; downloading a show from
  archive.org, checked against its MD5s.
- Splits exported as markers for other audio editors; printable case
  inserts.
- Right-click menus in Finder, Explorer and Linux file managers.

## Out of scope
- Live recording or input capture: no Record tab, no audio-interface input,
  no microphone access.
- Commercial discs: no MusicBrainz, GnuDB/freedb or AccurateRip lookups, no
  ISRC or catalog numbers, nothing aimed at copying commercial CDs or
  burned copies of them.
- Ripping audio from DVD-Audio, SACD or Blu-ray.

## Platforms
- Command line: Windows 10/11 x64, macOS 11+ (universal), Linux x64 and
  arm64 (static, any distribution).
- Desktop app: Windows x64, macOS universal, Linux x64 (glibc, Ubuntu 22.04
  or newer).
- Plugins: VST3, CLAP and VST2 on all three; Audio Units on macOS. The
  static Linux command-line build loads none.
- Windows on Arm and Linux arm64 desktop builds are not planned for 1.0.

## What must stay exact
- **shntool parity**: `len`, `fix`, `join`, `pad`, `trim`, `split` and SBE
  fixes give byte-identical output and the same report text as shntool.
- **Reference parity**: decoded audio and `.ffp` values match `flac` and
  `metaflac`; WavPack matches `wavpack`/`wvunpack`; `ffmpeg` decodes the
  APE, TTA, ALAC and Shorten files TaperBench writes to the same audio.
- **Shorten parity**: Shorten output, seek tables included, matches the
  original `shorten` byte for byte (`tests/shorten.rs` re-encodes the
  `shorten` 3.6.1 reference files in `tests/data/shorten` and compares).
- **Lossless means lossless**: converting, splitting, joining and rendering
  with no processing copy the samples bit for bit, at any bit depth.
- **Same bytes everywhere**: every encoder and process gives the same
  output on Linux, macOS and Windows (golden MD5s in CI).
- **Ripping** is bit-exact or says where it isn't (re-reads, C2, offsets).

## Bad input, cancel, full disk, missing files
- **Damaged or hostile files** (any format, cue sheets, torrents, checksum
  lists, projects) are reported as damaged, naming the file and, where
  possible, the place. They never crash or hang the program, and size
  limits keep them from using unbounded memory.
- **Originals are never changed.** Outputs are written to a temporary file,
  synced, then moved into place. Without "Replace files already there"
  (`--force`) nothing is overwritten, and a batch is checked before any
  file is written (no two outputs on one file, no output over an input).
- **Cancel (Stop)** leaves no half file or temporary file. Finished outputs
  stay (rendered tracks, imported files, files already uploaded).
- **Full disk or write errors**: the job stops with an error naming the
  path, and the partial output is removed. Disc import checks free space
  before it starts.
- **Missing files**: checksum verification lists each file as MISSING or
  FAILED and goes on; a project whose files moved looks for them relative
  to the project file, then beside it, and names any it can't find. Disc
  import looks for a missing file by checksum, including names a disc cut
  to 8.3.
- A full disk mid-render keeps tracks finished before it,
  as Stop does, rather than removing the whole render.

## What 1.0 means
- The main path works on all three platforms, tested by hand on real
  recordings and devices as well as in CI.
- UAT by humans has been completed and feedback incorporated.
- Everything under "What must stay exact" is checked in CI.
- No known data-loss, crash or security bugs; the deferred review items in
  STATUS.md are fixed or accepted in writing.
- The app works with a screen reader (accessible labels).
- README, the user guide and screenshots match the app.
- Releases are signed (Mac notarized, Windows code-signed), or the guide
  explains clearly why they aren't.
- Settings and `.ttproj` projects from 1.0 keep opening in later 1.x
  versions.
- Releases from `1.0.0` on are full releases, not pre-releases.
