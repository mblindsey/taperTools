# Files {#files-tab}

The Files tab is the list of recordings TaperTools works on. Every other tab
uses the files from this list.

## Adding files {#adding-files}

- Drag files or folders from Finder or Explorer **anywhere onto the window**.
- **Add files…** picks individual files.
- **Add folder…** adds every audio file inside a folder, including
  sub-folders.

TaperTools reads WAV, AIFF, FLAC, WavPack (.wv), Monkey's Audio (.ape),
Shorten (.shn) and TTA. You can also open files by dropping them on the
TaperTools app icon.

## Choosing which files to work on {#choosing-files}

Tick the box next to a file to work on only the ticked files. **With nothing
ticked, every tab works on the whole list.**

**Remove selected** takes the ticked files off the list, and **Clear**
empties it. Neither deletes anything from your disk.

## File order {#file-order}

The order of the list matters for jobs that treat the files as one show:
fades (the first and last file), fixing SBEs, combining files and track
numbering. Folders are added in the order your file browser shows them.
**Sort by name** sorts the way people count, so `track2` comes before
`track10`.

## The columns {#the-columns}

**Length / format** shows the running time (minutes:seconds), the kind of
file (wav, flac, ...) and the audio format: sample rate, bit depth and number
of channels. See [sample rate](glossary.md#sample-rate) and
[bit depth](glossary.md#bit-depth) if those are new to you. MP3 and other
lossy files show as "lossy (tags only)": you can tag them, but the audio
tools need lossless files.

## Problems {#problems}

The **Problems** column warns about things traders care about:

- **SBE**: a [sector boundary error](glossary.md#sbe). The track won't burn
  cleanly to an audio CD. Fix it on the [Fix SBEs](fix-sbes.md) tab.
- **short**: a CD-quality track shorter than four seconds, which the CD
  standard doesn't allow.
- **header** or **extra chunks**: the WAV file's header is laid out
  unusually, or holds extra data, which some older programs don't expect.
  Usually harmless. `taper strip` (on the command line) tidies it up.
- **truncated**: the file is cut off. Copy it again from the source.
