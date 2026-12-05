# Edit tags {#tags-tab}

Tags are details stored inside an audio file: artist, title, date and so on.
Music players, phones and the Live Music Archive show them.
[Render](render.md#tags) tags the tracks it writes from
[Show info](show-info.md). **Edit tags**, on the [Tools](tools.md) tab, is for
files you already have: it writes the same details to every file you're
working on, changing the files themselves.

Fill in the boxes you want to set and press **Write tags to N files**.
**Empty boxes leave the files' existing tags alone**, unless
[Replace all tags](#replace-all-tags) is ticked.

Tags can be written to FLAC, WavPack, APE, MP3, M4A, Ogg, Opus, WAV and
AIFF files.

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
- **Location**: city and state or country.
- **Source**: the recording chain, from microphones to recorder, for example
  `Schoeps MK4 (ORTF, DFC) > Sonosax SX-M2 > Sound Devices 722`.
  Abbreviations you'll see: **AUD** (microphones in the audience),
  **SBD** (a feed from the soundboard), **MTX** (a matrix: audience and
  soundboard mixed together), **FOB** (front of board), **DFC** (dead
  front center).
- **Lineage**: every step from the recorder to these files, for example
  `722 > CF card > TaperTools (fades, FLAC 8)`. Traders use it to judge how
  close a copy is to the original.
- **Taper**: who recorded the show.

## Album art {#album-art}

**Choose…** picks a JPEG, PNG or GIF picture to embed in every file, such as
a ticket stub or poster. It's stored in the file's tags (not in WAV or
AIFF).

## Track numbers {#track-numbers}

**Number tracks 1..N in list order** sets each file's track number (and the
total) from its position on the [Files](files.md#file-order) tab.

## Replace all tags {#replace-all-tags}

When ticked, every tag not filled in on this tab is removed from the files,
leaving only what's shown here. When off (the default), only the boxes you
filled in are changed.
