# Tools {#tools-tab}

The Tools tab is for quick one-off jobs that aren't part of a show's path
from recorder to rendered tracks: for example making MP3s from FLACs you
made earlier, checking a download's checksums or fixing SBEs on a set of
tracks. Each job works on the [Files](files.md) tab's list (the ticked
files, or all of them). Open a section by clicking its name:

- [Convert](convert.md)
- [Checksums and checks](verify.md): test files, check for a lossy source,
  make and check checksum files
- [Fix sector boundary errors](fix-sbes.md)
- [Edit tags](tags.md) of files you already have
- [Info file for a finished folder](info-file.md)
- **ReplayGain, de-emphasis, resample, rename** (below)
- **Torrent** (below)

Some of these overlap with what [Render](render.md) does for a show; here
they work on files that already exist.

## ReplayGain {#replaygain}

Live shows and studio albums are mastered at very different levels.
ReplayGain measures how loud each track sounds, and each folder as an album,
and stores the result in the tags. Players that support ReplayGain then
adjust the volume so everything plays at a similar loudness. **The audio
itself isn't changed**, only the tags.

Use album gain in your player for live shows, so the quiet songs stay quieter
than the loud ones, as they were on the night. TaperTools uses ReplayGain 2.0
(based on the EBU R128 [loudness](glossary.md#lufs) standard).

## De-emphasis {#de-emphasis}

Some early CDs and DAT recorders added *pre-emphasis*, a treble boost meant
to be undone on playback. If such a recording is copied without undoing it,
it sounds harsh and too bright. **De-emphasize** undoes it (50/15 µs
emphasis) and writes copies with `-deemph` added to the names.

Only use it on recordings known to be emphasized (a CD's emphasis flag, or a
DAT deck that recorded with emphasis on). On anything else it just makes the
sound dull.

## Resample {#resample}

Change the [sample rate](glossary.md#sample-rate) and
[bit depth](glossary.md#bit-depth) of files, for example from a 48 kHz
24-bit recording to CD's 44.1 kHz 16-bit. Pick the rate and bits and press
**Resample**. Copies are written in each file's own format, with
`-resampled` added to the names. Going down in bit depth adds
[dither](glossary.md#dither) automatically.

`32f` is 32-bit floating point, the format of recorders that "can't clip".
FLAC can't store it, so resample to 24 bits before making FLACs.

For more control (and fades, EQ and loudness at the same time), use the
[Render](render.md#sample-rate) tab, as part of rendering a show.

## Batch rename {#batch-rename}

Rename every file in the list from a pattern. The tokens are:

| Token | Becomes |
| --- | --- |
| `%a` | artist (from the tags) |
| `%b` | album |
| `%t` | title |
| `%n` | track number |
| `%d` | disc number |
| `%y` | date |
| `%i` | position in the file list |
| `%f` | the current file name |

For example `gd77-05-08d1t%n` names the files `gd77-05-08d1t01.flac`,
`gd77-05-08d1t02.flac` and so on, the classic etree style.

**Rename happens straight away**, so check the pattern first. Each rename is
listed in the log (old name -> new name) in case you need to undo it by hand.
The command-line tool can preview first (`taper rename -n`).

## Torrents {#torrents}

Make a `.torrent` file for a show folder to share it on a tracker.

- **Torrent trackers**: the tracker's announce address, one per line. Your
  tracker shows it on its upload page (often with your personal key in it).
- **private**: tick this for private trading trackers (most of them). The
  torrent then only finds peers through the tracker, not through DHT or peer
  exchange.

**Create torrent of a folder…** asks for the show folder and saves
`foldername.torrent` next to it. Make the torrent last, after every other
change: changing any file afterwards breaks it.
