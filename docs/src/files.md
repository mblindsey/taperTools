# Files {#files-tab}

*Video: [W1. Files: add the recording](videos.md#w01-files)*

The Files tab is where every show starts: the list of files that came off
your recorder. From here you open the recording in the
[Editor](editor.md). The [Tools](tools.md) tab works on this list too.

![The Files tab: a recorder's two parts, to be joined into one recording](images/files-tab.png)

## Adding files {#adding-files}

- Drag files or folders from Finder or Explorer **anywhere onto the window**.
- **Add files…** picks individual files.
- **Add folder…** adds every audio file inside a folder, including
  sub-folders.

A file that's already in the list isn't added again, so adding a folder
twice, or picking files that are still ticked in the file dialog, doesn't
double them. A different file with the same name as one in the list, such
as a copy in another folder, is added, and the status bar and the log warn
you: remove it if it's a copy you didn't mean to add.

TaperBench reads WAV, AIFF, Wave64 (.w64), CAF (PCM or Apple Lossless),
AU (.au, .snd), FLAC, WavPack (.wv), Monkey's Audio (.ape), Shorten (.shn),
TTA and Apple Lossless (ALAC, in .m4a). It also reads DSD (.dsf, .dff,
.wsd), which can only be [converted to PCM](convert.md#dsd), not edited. You can also open files by dropping them on the
TaperBench app icon.

## Choosing which files to work on {#choosing-files}

Tick the box next to a file to work on only the ticked files. **With nothing
ticked, the whole list is used**, both for opening the recording and for
the Tools jobs.

**Remove selected** takes the ticked files off the list, and **Clear**
empties it. Neither deletes anything from your disk.

## File order {#file-order}

The order of the list matters: files joined end to end into one recording
play in list order, and so do fixing SBEs and track numbering in Tools. Folders are added in the order your file browser shows them.
**Sort by name** sorts the way people count, so `track2` comes before
`track10`.

## The columns {#the-columns}

**Length / format** shows the running time (minutes:seconds), the kind of
file (wav, flac, ...) and the audio format: sample rate, bit depth and number
of channels. See [sample rate](glossary.md#sample-rate) and
[bit depth](glossary.md#bit-depth) if those are new to you. MP3 and other
lossy files show as "lossy MP3: convert only" (or AAC, Ogg, Opus): you can
tag them and [convert](convert.md#what-converts-to-what) them to another
lossy format or a listening WAV, but the Editor and the other audio tools
need lossless files. A listening WAV made from one shows as "listening copy
from MP3: convert only". Other lossy files (WMA, AC3 and the like)
show as "lossy (tags only)".

The details are read in the background, so a long list or a slow network
share never holds up the window: a row shows "reading…" until its file has
been looked at. After a job, only files whose size or time changed are read
again.

## Problems {#problems}

The **Problems** column warns about things traders care about:

- **SBE**: a [sector boundary error](glossary.md#sbe). The track won't burn
  cleanly to an audio CD. Fix it with Tools ›
  [Fix sector boundary errors](fix-sbes.md).
- **short**: a CD-quality track shorter than four seconds, which the CD
  standard doesn't allow.
- **header** or **extra chunks**: the WAV file's header is laid out
  unusually, or holds extra data, which some older programs don't expect.
  Usually harmless. `taper strip` (on the command line) tidies it up.
- **truncated**: the file is cut off. Copy it again from the source.

## The recording {#the-recording}

The bottom of the tab turns the files into one **recording** for the Editor.
Press **Open in the Editor** (or **Open these N files in the Editor**) when
the list is ready. Most shows come off the recorder in one of three ways:

- **One WAV for the whole show.** Nothing to choose: open it.
- **Several WAVs, because the recorder split a long take.** Many recorders
  start a new file when the one they are writing reaches a size limit,
  commonly near 2 GB or 4 GB. The size depends on the recorder, its
  firmware and settings, the file format and the card's filesystem (a file
  on a FAT32 card, and a plain WAV file, can't reach 4 GB; exFAT cards can
  hold bigger files, but many recorders still split). Many recorders carry
  straight on in the new file without losing audio, but not all: some warn
  that a little may be lost at the split, and some stop recording at the
  limit instead. (Some recorders write one long
  [RF64](glossary.md#rf64) file instead, which TaperBench reads too.) The
  files are one recording, cut at an arbitrary point, often mid-song.
- **A polywav**: one file holding every input of a multitrack recorder. See
  [Polywav files](polywav.md).

### Files split at the recorder's size limit {#two-gb-parts}

TaperBench spots these: a file that stopped just under a size recorders
split at is followed by the next file in the list with the same format, in
the same folder. The sizes are 4 GB and 2 GB, and the smaller ones recorders
use or let you pick: 1.5 GB (the Tascam HD-P2's default), 1 GB (Korg MR),
640 MB and 512 MB, and the 256 MB, 128 MB and 64 MB that Tascam's handhelds
offer.
Manuals don't say whether "2 GB" means 2,000,000,000 bytes or 2 GiB, so
either counts, and a file up to 3% short of the size still counts.

Songs already cut into tracks often end near the small sizes (a 24-bit /
48 kHz song of about 3:36 to 3:53 is close to 64 MB), so below 1 GB the
names must agree too: the next file must be named as the recorder's next
part, with a part number added (`T01.WAV`, then `T01_1.WAV`) or its
number one higher (`DR0000_0001.WAV`, then `DR0000_0002.WAV`). Track names
such as `gd77-05-08d1t01` and `d1t02`, or `Track 01` and `Track 02`, don't
count. At 1 GB and above the size is enough.

The tab says which files look like one recording. It's a guess, so check
what it found: a file that happens to end just under 1 GB or more looks
the same as a recorder's part. Parts a recorder split at some other size aren't
recognised: put them on one track with the second choice below. [Recorders and split files](recorders.md) lists what common
recorders do at a split.

When there are several files, choose how they go together:

- **Join only the files the recorder split at the size limit** (the
  usual choice): those parts are joined end to end; any other file gets its
  own track.
- **Put all the files on one track, end to end, in list order**: for parts
  TaperBench didn't recognise, or sets recorded as separate files that you
  want as one show.
- **Give each file its own track**: the files play side by side, at the
  same time, like separate mics. Use it when a recorder wrote each input to
  its own file (`L.wav` and `R.wav`) or to mix an audience recording with a
  soundboard recording. They should start at the same moment.

Joined files play as one continuous recording: every sample of every part,
in order, with nothing added or lost at the join, so when the recorder
split cleanly there's no click or gap. TaperBench can't put back audio the
recorder itself lost at a split (Sony's PCM-A10 and PCM-D10 manuals warn
about this, for one); if your recorder's manual says it can happen, listen
across the [join](editor.md#opening-a-recording) in the Editor. A split can fall anywhere, including mid-song across a join. Files
joined end to end must have the same sample rate, bit depth and number of
channels; files side by side must share a sample rate.

You can change your mind in the Editor: drag a file onto another track to
join it on the end, or onto **new track** to play it alongside (see
[The recording](editor.md#opening-a-recording)).
