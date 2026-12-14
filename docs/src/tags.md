# Edit tags {#tags-tab}

*Video: [T4. Edit tags](videos.md#t04-tags)*

Tags are details stored inside an audio file: artist, title, date and so on.
Music players, phones and the Live Music Archive show them.
[Render](render.md#tags) tags the tracks it writes from
[Show info](show-info.md). **Edit tags**, on the [Tools](tools.md) tab, is for
files you already have: it writes the same details to every file you're
working on, changing the files themselves.

Fill in the boxes you want to set and press **Write tags to N files**.
**Empty boxes leave the files' existing tags alone**, unless
[Replace all tags](#replace-all-tags) is ticked.

Tags can be written to FLAC, WavPack, APE, MP3, M4A (AAC or Apple
Lossless), Ogg, Opus, WAV and AIFF files.

## Loading tags from a file {#loading-tags}

**Load from first file** fills in the boxes from the first file being worked
on, so you can copy its tags to the others or correct a mistake.

## The basic fields {#the-fields}

- **Artist**: the band or performer.
- **Album**: for live shows, usually the date and venue, for example
  `1977-05-08 Barton Hall`.
- **Date**: the show date. `YYYY-MM-DD` (`1977-05-08`) sorts correctly in
  every program.
- **Genre**: optional.
- **Comment**: anything else.

Song titles are per track, so they aren't set here. Render writes them from
the [Editor](editor.md#track-names)'s split names, and
[Info file for a finished folder](info-file.md#writing-tags) can write
titles from the set list.

## Taper fields {#taper-fields}

These are the fields traders use to describe a recording:

- **Venue**: where the show was.
- **Location**: the city with its state or province (US and Canada) or
  its country, as archive.org writes it: `Ithaca, NY`, `London, England`.
- **Source**: the recording chain, from microphones to recorder, for example
  `Schoeps MK4 (ORTF, DFC) > Sonosax SX-M2 > Sound Devices 722`.
  Abbreviations you'll see: **AUD** (microphones in the audience),
  **SBD** (a feed from the soundboard), **MTX** (a matrix: audience and
  soundboard mixed together), **FOB** (front of board), **DFC** (dead
  front center).
- **Lineage**: every step from the recorder to these files, for example
  `722 > CF card > TaperBench (fades, FLAC 8)`. Traders use it to judge how
  close a copy is to the original.
- **Taper**: who recorded the show.

Render also writes **TRANSFERRED_BY** (who transferred the show) from Show
info, and reads it back when it makes an info file.

A file can hold a field more than once, such as two **ARTIST** lines for a
band and a guest, or two **SOURCE** lines for a matrix. Writing other
fields and **Convert** keep every value. Writing a field replaces all of
its values with the new one.

## Album art {#album-art}

Album art is a picture stored inside each audio file, such as a ticket
stub, a poster or a photo of the stage. Players, phones and the Live Music
Archive show it as the cover.

**Drop a picture onto the Album art square** (from Finder or Explorer), or
click the square to choose one. A preview appears, with **Change…** and
an **✕** beside it that takes the picture off (the file stays on your
disk). Pressing **Write tags to N files** copies the picture
into every file. With the Tools tab showing, a picture dropped anywhere on
the window lands here; on any other tab it joins
[Show info's photos](show-info.md#photos), whose cover is the show's
album art.

- **Pictures it takes:** JPEG, PNG or GIF. TaperBench checks the file's
  content, so a renamed WebP or HEIC photo is refused with a message;
  save it as JPEG first.
- **Size:** the picture is copied into *every* track, so a 5 MB photo on a
  20-track show adds 100 MB. A JPEG around 500 to 1000 pixels square and
  under 500 KB is plenty. The spot warns you over 1 MB.
- **Leaving it empty** keeps whatever art the files already have. Ticking
  [Replace all tags](#replace-all-tags) with no picture removes it.

### Which files can hold album art {#album-art-formats}

| Format | Where the picture is stored | Shows up in |
|---|---|---|
| FLAC | A `PICTURE` block (type "front cover") | Nearly every player |
| MP3 | An ID3v2 `APIC` frame | Nearly every player |
| M4A / MP4 (AAC or ALAC) | The `covr` atom | Apple Music, iTunes, most players |
| Ogg Vorbis, Opus | A `METADATA_BLOCK_PICTURE` comment | Most players |
| WavPack, APE | The APEv2 item `Cover Art (Front)` | foobar2000, some others |
| WAV, AIFF | An ID3v2 chunk at the end of the file | Some players; many ignore it |
| SHN, TTA, Wave64, CAF, AU | TaperBench writes no tags or pictures into these | - |

Writing art never changes the sound, so `.ffp` and `.st5` checksums stay
valid; a plain `.md5` of the whole file changes. **Convert** copies art
along with the other tags, but not into WAV or AIFF, which it keeps plain
for trading.

From the command line: `taper tags set --cover poster.jpg FILES` adds
art, `taper tags set --no-cover FILES` removes only the art, and
`taper tags show FILE` lists it.

## Track numbers {#track-numbers}

**Number tracks 1..N in list order** sets each file's track number (and the
total) from its position on the [Files](files.md#file-order) tab.

## Replace all tags {#replace-all-tags}

When ticked, every tag not filled in on this tab is removed from the files,
leaving only what's shown here. When off (the default), only the boxes you
filled in are changed.
