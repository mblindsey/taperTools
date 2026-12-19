# Tools {#tools-tab}

*Videos: [T6. Repair and level](videos.md#t06-repair-level), [T7. Batch rename and torrents](videos.md#t07-rename-torrent), [T8. shntool, part 1](videos.md#t08-shntool-look), [T9. shntool, part 2](videos.md#t09-shntool-change), [T15. The taper command line](videos.md#t15-command-line)*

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
- **ReplayGain, de-emphasis, resample, rename** (below), with DC offset
  and click repair
- **Torrent** (below)
- **shntool functions** (below): len, info, join, split, cmp, cue, trim,
  pad and strip
- [Right-click menus](right-click.md): add TaperBench to Finder's,
  Explorer's or your Linux file manager's right-click menu
- [Rip a CD](rip.md): secure, bit-exact ripping of live music from CD-R
  and CD-RW, with CD-Text, gaps and hidden tracks kept
- [Burn a CD](burn.md): burn a show to an audio CD in one pass, exactly
  as its cue sheet lays it out (gaps, hidden audio, flags, CD-Text), then
  read it back and check every track
- [Import from disc](import.md): copy shows off old CD-R, DVD and BD-R data
  discs, retrying unreadable spots, and check them against their checksums;
  also writes out the tracks of an audio CD image (BIN/CUE)
- [Download from archive.org](import.md#download-archive): bring a show
  down from archive.org, every file checked against archive.org's MD5
  (or its size, where archive.org lists no MD5)
- [Print case inserts](inserts.md): CD jewel case inserts, a DVD case
  wrap and cassette and DAT J-cards with the band, date, venue, setlist
  and pictures, as a PDF to print on plain paper and cut out

Some of these overlap with what [Render](render.md) does for a show; here
they work on files that already exist.

## ReplayGain {#replaygain}

Live shows and studio albums are mastered at very different levels.
ReplayGain measures how loud each track sounds, and each folder as an album,
and stores the result in the tags. Players that support ReplayGain then
adjust the volume so everything plays at a similar loudness. **The audio
itself isn't changed**, only the tags.

Use album gain in your player for live shows, so the quiet songs stay quieter
than the loud ones, as they were on the night. TaperBench uses ReplayGain 2.0
(based on the EBU R128 [loudness](glossary.md#lufs) standard).

`taper replaygain --no-album` writes track gain only, and removes any album
gain an earlier run left in the files, since it would no longer match.

## De-emphasis {#de-emphasis}

Some early CDs and DAT recorders added *pre-emphasis*, a treble boost meant
to be undone on playback. If such a recording is copied without undoing it,
it sounds harsh and too bright. **De-emphasize** undoes it (50/15 µs
emphasis) and writes copies with `-deemph` added to the names.

Only use it on recordings known to be emphasized (a CD's emphasis flag, or a
DAT deck that recorded with emphasis on). On anything else it just makes the
sound dull.

## DC offset {#dc-offset}

A *DC offset* is a constant added to a channel, so its waveform is no
longer centred on zero. Some recorders, sound cards and old cassette and
DAT transfers have one. You can't hear it, but it wastes headroom, and a
fade or a cut where the waveform isn't at zero can click.

**Measure DC offset** shows each channel's offset in the log, in percent
of full scale, as EAC does (`+0.000 %` is none; anything under about
0.01 % doesn't matter). **Remove DC offset** writes copies with `-dc`
added to the names, without it. It subtracts each channel's average,
rounded to a whole step of the file's bit depth, so the rest of the audio
is exactly as it was, just moved. That holds at every depth, 32-bit and
64-bit float files included.

```sh
taper dc --measure show.flac   # each channel's DC offset
taper dc show.flac             # a copy without it: show-dc.flac
```

## Repair clicks {#repair-clicks}

**Repair clicks at** fills in a click, a dropout or another short bit of
damage from the audio around it. Type the times (`1:23.450`, or
`m:ss:ff` in CD frames), separated by commas. Each repair covers 2 ms
from that time unless you add a length in milliseconds after a `+`:
`4:56.100+13` repairs 13 ms. Find the times by listening in the
[Editor](editor.md), where the waveform shows a click as a spike. Click
**Repair** to write copies of the ticked files with `-repaired` added to
the names. Only the repaired spots change; everything else is copied bit
for bit.

The audio is filled in the way Audacity's Repair effect does it, with
code ported from Audacity: a model of the music is fitted to the audio on
both sides, and the gap is filled with what the model predicts. It
sounds right over a few milliseconds, and less so the longer the gap, so
a repair is limited to 53 ms (4 CD sectors). Listen to every repair. For
the problem spots a rip found, use [Repair problem spots](rip.md#repair)
in Rip a CD instead: it reads them from the rip's log.

```sh
taper repair show.flac --at 1:23.450,4:56.100+13   # show-repaired.flac
```

## Resample {#resample}

Change the [sample rate](glossary.md#sample-rate) and
[bit depth](glossary.md#bit-depth) of files, for example from a 48 kHz
24-bit recording to CD's 44.1 kHz 16-bit. Pick the rate and bits and press
**Resample**. Copies are written in each file's own format, with
`-resampled` added to the names. Going down in bit depth adds
[dither](glossary.md#dither) automatically (it matters going to 16-bit;
at 24-bit it's harmless and [optional](render.md#dither-24-bit)).

**32-bit float** is floating point, the format of recorders that "can't
clip"; **32-bit integer** is 32-bit whole numbers. FLAC can't store 32-bit
float, so resample to 24-bit before making FLACs. (On the command line
these are `32` and `32f`.)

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
change: changing any file afterwards breaks it (a file that changes size
while the torrent is made stops it, so try again).

A TaperBench project (`.ttproj`) in the folder is left out of the torrent:
it holds this computer's folder paths, which are no use to anyone else. So
is a link to a file outside the folder.

## shntool functions {#shntool-functions}

The jobs shntool (and xACT's shntool tab) did one at a time are all here,
for when you want just one of them. Pick a function, set its options and
press **Run**. Each works on the ticked files on the Files tab (or all of
them), and prints its results in the log. Nothing changes the original
files: new files are written next to them, or in the **Output folder** you
choose, in the same format as the original unless noted. The `taper`
command of the same name does the same job.

### len {#shntool-len}

Each file's length, size and problems, as `shntool len` shows them,
character for character: `c` for audio that isn't CD quality (then `b`
and `s` don't apply and show as `x`), `b` for a sector boundary error,
`s` for a CD track shorter than 4 seconds, `h` for a non-canonical WAV
header, `e` for extra chunks, `t` for a truncated file and `j` for junk
after the audio (`x` for a compressed file, where shntool can't tell).
CD audio's lengths are `m:ss.ff` (CD frames); others are `m:ss.nnn`, and
so is the total of a set that isn't all CD audio. Three reports:

- **normal len output**: a line per file, then the total.
- **len for the whole set**: only the total (`taper len --totals`).
- **len by disc**: a subtotal for each disc, to check each fits on a CD
  (`taper len --by-disc`). The disc comes from the file names, which must
  say it like `foobar2003-10-31d1t01`.

![Tools › shntool functions: len by disc, with a subtotal for each disc and the total in the log](images/tools-shntool-len-by-disc.png)

### info {#shntool-info}

Everything TaperBench knows about each file: format, length, header
details, extra chunks and problems.

### join {#shntool-join}

Joins the files, in list order, into one file (they must share a format).
CD-quality audio is padded with silence to fill the last sector, at the
end by default; choose **beginning** or **don't pad** instead. The joined
file can never be one of the files joined, even with Replace existing
files.

### split {#shntool-split}

Splits one file. Give the split times (`4:32`, `9:10.50` with CD frames,
`15:02.250` with milliseconds, or byte offsets), or choose a cue sheet
for that one file (a cue sheet naming several files is refused: its times
start again at each file).
**Names** can use `%n` (track number), `%t` (title) and `%p` (performer).
On CD-quality files, a split time that is not on a CD sector boundary is
reported as a warning (on stderr in `taper split`, in the results in the
app); the file is still split there.

To find the split times for you, `taper gaps FILE -o points.txt` suggests
one in each gap between songs (the same as the editor's
[Find gaps](editor.md#finding-gaps), with `--sensitivity`, `--min-gap`,
`--min-track` and `--songs` for the setlist's song count). Check and edit
the file, then `taper split FILE --points points.txt`.

### cmp {#shntool-cmp}

Compares the audio in two files, whatever their formats, so a FLAC can be
checked against the WAV it was made from. It says where they first differ.

### cue {#shntool-cue}

Writes a cue sheet for burning CD-quality tracks as one disc: either for
one joined WAV (join the tracks with **join**, with the same name), or with
one FILE entry per track.

### trim {#shntool-trim}

Cuts digital silence (samples that are exactly zero) from the start and/or
end, and writes `-trimmed` copies. **Whole CD sectors only** keeps CD audio
free of sector boundary errors.

### pad {#shntool-pad}

Adds silence to CD-quality files so they end on a sector boundary, and
writes `-padded` copies. To fix SBEs in a set of tracks that play into each
other, use [Fix sector boundary errors](fix-sbes.md) instead, which moves
the breaks rather than adding silence.

### strip {#shntool-strip}

Rewrites WAVs with a plain 44-byte header and without extra chunks (such as
[broadcast WAV or recorder metadata](recorder-metadata.md)), as `-stripped`
WAV copies. Some old burning and trading tools only accept plain WAVs.
