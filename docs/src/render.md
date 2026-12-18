# Render {#render-tab}

*Video: [W13. Render](videos.md#w13-render)*

Render makes the finished files: when the recording sounds right in the
[Editor](editor.md) and the details are filled in on
[Show info](show-info.md), Render writes the finished tracks. In one pass
it:

1. reads the recording, joining files the recorder split at its size limit
   end to end, sample for sample;
2. applies the Editor's [processing](process.md): the track mixer, EQ,
   plugins, recentering, stereo width, fades and level;
3. leaves out the head and tail you [trimmed](editor.md#trims) and any
   [set break you cut out](editor.md#set-breaks), cuts the rest into
   tracks at your splits, and fades each track that has its own
   [fades](editor.md#track-fades);
4. writes each track in the format, bit depth and sample rate you choose,
   with dither when it reduces the bit depth;
5. tags each track, and writes the checksum files, the info file, a cue
   sheet and the project, as you tick them.

**Only new files are written.** Your recording's own files are read and
never changed, and Render refuses to write over one of them.

![The Render tab: FLAC at the recording's own bit depth, with tags, .ffp, info file and the project](images/render-tab.png)

## What gets rendered {#render-summary}

The top of the tab says which files make up the recording, how many tracks
your splits make, and what processing is on. If something's wrong, fix it
in the Editor (or on the Files tab) and come back.

### All tracks, or only the ones you pick {#pick-tracks}

**Render** picks **All tracks** (the usual) or **Only the tracks I pick**.
With the second, the show's tracks are listed with their number, title,
length, set and file name: tick the ones to render, or use **All** and
**None**. Say you fixed a split or a fade on two songs: pick those two and
render them again into the show's folder, with **Replace files already
there** ticked, instead of rendering the whole show.

![Only the tracks I pick: Night Ferry and Barn Owl ticked out of 11](images/render-pick.png)

A picked track comes out exactly as it does from a whole render: it keeps
its name, number and tags (track 7 of 11 stays `t07`, "7 of 11"), and gets
the same level, plugin and EQ processing and dither, because Render still
goes through the tracks before it (the progress window says *Passing track
… (not picked)*) without writing them. The `.ffp`, `.md5`, cue sheet and
info file list every track of the show in the folder, the picked ones and
those already there, so they stay up to date. The pick isn't saved in the
project: a project opened later renders the whole show.

`taper render show.ttproj --tracks 3,7 --force` does the same from the
command line.

## File format {#format}

Usually **FLAC**: lossless, about half the size of WAV, and what trading
sites expect. WAV, AIFF, Wave64, CAF, AU, WavPack, APE, SHN, TTA and ALAC
(Apple Lossless) are the other lossless formats; MP3, AAC (Mac and Windows), Ogg Vorbis and Opus are lossy, for listening copies only. See
[Output format](convert.md#output-format) for when to use which, and
[FLAC level](convert.md#flac-level), [MP3 mode](convert.md#mp3-mode),
[Vorbis quality](convert.md#vorbis-quality) and
[Opus bit rate](convert.md#opus-bit-rate) and
[AAC bit rate](convert.md#aac-bit-rate) for their settings.

To make MP3s later from FLACs you've already rendered, use
[Convert](convert.md) on the Tools tab.

### Only what applies to the format {#format-settings}

The tab shows only the settings and boxes that apply to the format you
pick, and the rest take no effect:

| Setting | Shown for |
| --- | --- |
| FLAC level, **.ffp** | FLAC |
| MP3 mode, Vorbis quality, Opus kbps, AAC kbps | MP3, OGG, OPUS, AAC (each its own) |
| [Bit depth](#bit-depth), [Dither](#dither) | the lossless formats |
| [Sample rate](#sample-rate) | every format but Opus and AAC |
| **Write tags from Show info** | every format but SHN, TTA, Wave64, CAF and AU |
| **Keep recorder metadata (BWF)** | WAV |

A hidden setting keeps its value: render a show to FLAC with an `.ffp`,
switch to MP3 and there's no `.ffp` box (and none is written), switch back
and it's ticked again, as is the bit depth and dither you chose.

![The Render tab set to MP3: no bit depth, dither or .ffp](images/render-tab-mp3.png)

## Bit depth {#bit-depth}

How many bits each sample uses, which sets how quiet the quietest detail can
be. **16-bit** is CD quality, **24-bit** is what most recorders use,
**32-bit integer** is 32-bit whole numbers and **32-bit float** is 32-bit
floating point. **as recorded** keeps the recording's own. Each format
lists only the depths it can hold:

| Format | Bit depths |
| --- | --- |
| WAV, AIFF, Wave64, CAF, AU, WavPack | 16, 24, 32-bit integer, 32-bit float |
| FLAC, ALAC | 16, 24, 32-bit integer |
| APE, TTA | 16, 24 |
| SHN | 16 |

When the recording's own depth doesn't fit the format (a 24-bit recording
as SHN, say), a red line above the button asks you to pick one that does.
MP3, AAC, Ogg Vorbis and Opus have no bit depth: their encoders take the
processed audio at full precision (32-bit float), so nothing is rounded
off, or dithered, before encoding. See
[bit depth](glossary.md#bit-depth).

## Sample rate {#sample-rate}

Samples per second. **44100 Hz** is CD, **48000 Hz** is video and most
recorders, and 88.2, 96 kHz and up are "high resolution". **same** keeps the
recording's own. Choose 44100 Hz for CD. Opus and AAC have no choice:
Opus always encodes at 48 kHz, and AAC at 44.1 kHz (from 88.2 and 176.4 kHz
recordings) or 48 kHz (from everything else), from the recording's own rate. See
[sample rate](glossary.md#sample-rate).

## Dither {#dither}

When you reduce bit depth, the finest detail is rounded off. Going to
**16-bit**, that rounding is loud enough to matter: without dither, fade-outs
and quiet passages can sound grainy. Dither adds a tiny amount of noise
first, which turns that graininess into a smooth, far quieter hiss you'll
almost never notice.

- **tpdf**: the safe, standard choice, and the default.
- **shaped**: moves the noise up above 15 kHz, where ears are least
  sensitive (for 44.1 and 48 kHz).
- **rpdf**: a lighter, older kind. Rarely the best choice.
- **none**: plain rounding.

Dither is only used when going to fewer bits (16 or 24), and only for the
lossless formats: MP3, AAC, Ogg Vorbis and Opus round nothing off. Samples that
already fit the new bit depth (a 24-bit recording kept at 24-bit with no
processing, say) are copied exactly, with no dither added.

### Going to 24-bit: dither is optional {#dither-24-bit}

Rendering to **24-bit** (a 32-bit float recording to 24-bit FLAC, or a
24-bit recording after fades, EQ or level changes) doesn't need dither.
The rounding at 24 bits is about 140 dB below full scale. Every real
recording already has far louder noise in it: the hiss of the microphones,
preamps and recorder, and the room itself, typically 90 to 120 dB below
full scale (no converter gets much quieter than about 125 dB below). That
noise does dither's job on its own, so the rounding error comes out as
random hiss buried tens of dB under the recording's own, with
no graininess to remove. Both choices are inaudible:

- **tpdf** (the default) is harmless at 24-bit, and is what textbooks and
  mastering tools recommend whenever bits are cut. It adds about 4 dB to
  noise that is already far below anything you can hear.
- **none** is just as good for listening, and keeps the result plain
  rounding, the same as any other program that rounds without dither.

The only place 24-bit rounding without dither could leave any distortion
at all is in audio with no noise in it, such as the very end of a fade to
digital silence, and even there it is more than 140 dB down.

Dither matters at **16-bit**, for CDs and CD-quality copies: keep tpdf or
shaped on there.

Dither doesn't stop [clipping](glossary.md#clipping). A 32-bit float
recording can go above 0 dBFS, and 16- or 24-bit files can't, so those
peaks are cut off flat. If the recording peaks above 0 dBFS, lower the
level first, for example with [Normalize](process.md#normalize) to a peak
of -1 dBFS.

## CD audio {#cd-audio}

16-bit, 44.1 kHz stereo is CD audio. Then every split lands on a CD sector
boundary (1/75 of a second), so the tracks burn back to back without
[SBEs](glossary.md#sbe), even if the recording was 48 kHz and your splits
weren't on CD frames. A CD holds at most 99 tracks.

## Output folder {#output-folder}

Render makes a folder for the show and puts everything in it. **Save in**
is where that folder goes: next to the recording unless you **Choose…**
another place (**Next to the recording** goes back). The folder's name
comes from [Folder name](#folder-name). A project rendered with
`taper render --dir` writes into that exact folder instead; **Use a named
folder instead** goes back to a named one.

## Folder name {#folder-name}

The show folder is named the etree way, from wildcards (see
[File names](#file-names) for the list). The default is
`{abbr}{date}{extra}`: the band's abbreviation, the show date and the
[Name extra](show-info.md#name-extra). Most shows have no Name extra, so
`{extra}` writes nothing and the folder is `goose2026-11-04`, which is
also the show's archive.org identifier. The **etree** preset,
`{abbr}{date}{extra}.{format}`, adds a dot and the format and bit depth
you render to (Render › **Format** and **Bit depth**), as etree's naming
standards suggest. For example:

| Name extra, before, after | Default | etree preset (24-bit FLAC) |
| --- | --- | --- |
| empty (most shows) | `goose2026-11-04` | `goose2026-11-04.flac24` |
| `early`, none, none | `goose2026-11-04early` | `goose2026-11-04early.flac24` |
| `gefell`, `.`, none | `goose2026-11-04.gefell` | `goose2026-11-04.gefell.flac24` |

`{format}` is `flac16` for 16-bit FLAC, `wav24` for 24-bit WAV, and just
the extension (`mp3`, `ogg`) for lossy formats. The **Presets** list shows what each one names
this show's folder (with Show info's band and date, `wgb2026-12-09` and
`wgb2026-12-09.flac24 (etree)`); until both are filled in, it shows the
pattern itself, such as `{abbr}{date}{extra}`. Hover over a preset to see
its pattern.

The info file, `.ffp` and `.md5` are named after the folder, without the
format: `goose2026-11-04.txt` in `goose2026-11-04.flac24`.

archive.org identifiers are 5 to 100 characters of letters, digits, `.`,
`_` and `-`, unique across all of archive.org and fixed once the item
exists. When someone already used yours, put something in the
[Name extra](show-info.md#name-extra), such as your mics with a `.`
before them (`goose2026-11-04.gefell`).

## File names {#file-names}

Track files are named the etree way too: the band's
[abbreviation](show-info.md#abbreviation), the date, an optional
[Name extra](show-info.md#name-extra), then the disc, set and track. The
default pattern `{abbr}{date}{extra}{disc}{set}t{track}` gives:

| Settings | Track name |
| --- | --- |
| Out of the box | `goose2026-11-04t01.flac` |
| Discs on ([Show info](show-info.md#discs)) | `goose2026-11-04d1t01.flac` |
| Name extra `early` | `goose2026-11-04earlyt01.flac` |
| Name extra `gefell`, `_` after it, set numbers on | `goose2026-11-04gefell_s1t02.flac` |
| Discs and set numbers on | `goose2026-11-04d1s1t01.flac` |

Track numbers have two digits (three past 99) and start again at 01 on
each disc, and on each set when **Set numbers in file names** is ticked.
An encore counts as part of the set before it, so Goose's encore is
`s2t06`. **Two-digit years** gives the older `goose26-11-04t01`; folders
always get four.

The wildcards, which work in both boxes, and where each one's value is
set (hover a wildcard under the boxes to see the same):

| Wildcard | Writes | Set in |
| --- | --- | --- |
| `{abbr}` | the band's abbreviation, lower case: `goose`. One with a digit gets a hyphen before the date (`sts9-2026-11-04`) | Show info › [Abbreviation](show-info.md#abbreviation) (worked out from the Artist when empty) |
| `{date}` | the show date: `2026-11-04` | Show info › Date |
| `{extra}` | the Name extra with its separators: `gefell_`. Empty for most shows | Show info › [Name extra](show-info.md#name-extra) and the boxes beside it |
| `{disc}` | `d1`, `d2`... when discs are on | Show info › [Lay the show out on discs](show-info.md#discs) |
| `{set}` | `s1`, `s2`... when set numbers are on | Render › **Set numbers in file names** |
| `{track}` | the track number: `01` | the order of the splits |
| `{title}` | the split's title, made safe for a file name | the Editor's split names, or Show info's tracks |
| `{artist}` | the artist, made safe for a file name | Show info › Artist |
| `{format}` | the format and bit depth: `flac16`, `flac24`, `wav24`; only the extension for lossy formats: `mp3` | Render › Format and Bit depth |

A wildcard whose part is off or empty writes nothing. Anything else in a
pattern is kept, with spaces written `_`; characters other than letters,
digits, `.`, `_` and `-` are dropped. The line under the boxes shows the
folder and the first and last track names before anything is written.
Render stops when two tracks would get the same name, when **File names**
has no `{track}`, or when a pattern has a wildcard it doesn't know, and
warns when a name passes 100 characters.

**Save as the profile's names** keeps these settings in the
[profile](profiles.md) picked on Show info, for its next shows.

### Titles in file names {#titles-in-file-names}

A split's **Title** names the track in the tags and the info file, and
helps you split, but it stays out of file names unless you add `{title}`.
For example `{abbr}{date}t{track}_{title}` gives
`goose2026-11-04t05_loose_ends-butter_rum.flac`. In a file name, footnote
marks and a trailing segue mark are dropped, ` > ` is written `-`, `&` is
written `and`, spaces are written `_`, and accents are folded.
**Title case in file names** picks lowercase (the default) or as typed
(`Loose_Ends-Butter_Rum`).

## Tags {#tags}

**Write tags from Show info** gives each track its title and number (and
the number of tracks), and the show's artist, album title, date, genre,
venue, city, source, lineage, taper, transferer, notes (as the comment) and
album art (the [cover](show-info.md#album-art)), from the [Show info](show-info.md) tab. Titles leave out the
footnote marks typed in the info file
([what goes into the tags](show-info.md#tag-titles)). Gaps in source, lineage and taper
are filled from your [profile](profiles.md). Tags, album art included, are
written for FLAC, WAV, AIFF, APE, WavPack, ALAC, AAC, MP3, Ogg and Opus files
([where the art goes in each](tags.md#album-art-formats)); SHN, TTA,
Wave64, CAF and AU get none, so the box isn't shown for them.

## Show photos {#photos}

When Show info has [photos](show-info.md#photos), **Show photos** writes
them into the show folder with the tracks, named like the info file
([without the format](#folder-name)): the cover as
`wgb2026-12-09_cover.jpg`, the picture archive.org shows next to its player,
and the others as `wgb2026-12-09_photo01.jpg` and on. Your original photos
aren't changed: a photo already in the show folder under the name Render
would give it (or another photo's) stops the render before anything is
written, even with **Replace files already there**, so rename it or move it
out of the folder. Each photo is:

- **converted** if it's HEIC (archive.org shows only JPEG, PNG and GIF),
  and **turned upright** the way your phone shows it;
- **shrunk** to 1000 pixels on its long side if larger, as the Live Music
  Archive asks (around 1000 pixels and under about 500 KB). Untick
  **Shrink to 1000 pixels** to keep them full size. A JPEG that is
  already small enough is kept as it is, and GIFs are never shrunk;
- **without where it was taken** (its GPS position, which phones record
  and anyone can read once a photo is online). Untick **Remove where each
  was taken (GPS)** to keep it.

Photos aren't in the `.ffp` or `.md5`, which cover the tracks. Unticking
**Show photos** writes none; the cover is still the tracks' album art. A
render of [only the tracks you pick](#pick-tracks) leaves the folder's
photos as they are. With **Replace files already there** off, Render
stops before writing anything if a photo of the same name is already in
the folder, as for the tracks.

To add photos to a folder rendered before, use
[Upload › Show photos](upload.md#show-photos).

## Checksums {#checksums}

- **.ffp**: a FLAC fingerprint of each track's *audio*, as etree and the
  Live Music Archive expect. FLAC only: the box is shown only for FLAC.
- **.md5**: a checksum of each *whole file*, so people can check their
  download.

They're written into the show folder, named after it
([without the format](#folder-name)). More on the
[Checksums and checks](verify.md#checksum-files) page. To make or check
checksum files on their own, use the Tools tab.

## Info file {#info-file}

**Info file** writes the show's text file into the show folder, named
after the folder ([without the format](#folder-name)): the details from [Show info](show-info.md), your profile,
the track list with each track's set, title and time, the notes and links,
laid out in your [info file style](show-info.md#style). If you
[edited it by hand](show-info.md#edit-by-hand), your text is written as it
is. The Show info tab previews it.

With the show [laid out on discs](show-info.md#discs), Render checks each
disc fits on the chosen CD-R before it writes anything.

## Cue sheet {#cue-sheet}

**Cue sheet** writes a `.cue` listing the rendered tracks, one file each,
with their titles. CD burning programs can use it to burn the show with no
gaps between tracks.

## Saving the project {#save-project}

**Save the project with the tracks** puts a [project file](projects.md)
(`.ttproj`) in the output folder: the recording's files, your splits and
names, the processing and plugin settings, the show details and these
render settings. Open it later to fix a split, an EQ setting or a typo in a
tag, and render again. A project file of the same show already there (from
an earlier render) is brought up to date; another show's project of the
same name stops the render before anything is written, unless **Replace
files already there** is ticked.

## Recorder metadata {#recorder-metadata}

What the recorder wrote into the recording (Broadcast WAV, iXML, marks and
the timecode) goes into each FLAC track, with that track's own timecode and
marks: see [Recorder metadata and timecode](recorder-metadata.md). WAV
tracks are plain WAVs unless you tick **Keep recorder metadata (BWF)**,
shown when the format is WAV; then they are Broadcast WAVs, and RF64 past
4 GB.

## Replace files already there {#replace-files}

When ticked, files already in the output folder with the same names are
replaced (useful when rendering again after a fix). When off, Render stops
rather than write over anything. Right after a render, its own tracks are
what's in the way: the note above the button then says the tracks were
rendered, in plain text rather than red, and Render waits until you tick
this box or choose another folder. A file TaperBench didn't write in this
session is still shown in red as already in the output folder. A project opened from another folder than
the one it was saved in comes with this off and no output folder chosen
(see [Moved folders](projects.md#moved-folders)).

## The pre-render check {#pre-render-check}

When you press **Render**, TaperBench first looks the show over for things
tapers usually want to fix before sharing it, and writes what it finds to
the log, one line each, in plain text:

- **ERROR:** (red): the tracks will come out damaged, such as a recording
  that clips at full scale.
- **WARNING:** (amber): worth fixing first: no artist, date or venue on
  Show info; going down in bit depth (24 to 16, say) with no dither;
  splits off the CD sector boundaries when rendering CD audio (tracks
  burned back to back could click); a folder name that doesn't follow
  etree's naming; track files that **Replace files already there** will
  replace; or a true peak over 0 dBTP when making MP3, AAC, Ogg or Opus
  files.
- **TIP:** (blue): a suggestion, such as photos (album art) for the show.

When it finds anything, a window lists the findings and asks: **Render
anyway** or **Go back**. Some findings have a one-click fix in it:
**Turn on dither** (tpdf), or **Snap splits to CD frames** (moves every
split to the nearest sector boundary; Undo in the Editor takes it back).
Tick **Don't show this again** to render straight away from then on; the
findings still go to the log, and
[Settings › App](settings.md#app) turns the window back on.

The check only advises: it never stops a render. What would make a render
fail (a folder name with characters a file can't have, or files already
there) greys the **Render** button instead, with the reason beside it.

![The pre-render check's window: a warning about a split off the CD sector boundaries with its fix, missing details, the folder name, and album art](images/pre-render-check.png)

## Rendering {#rendering}

**Render**, at the bottom right of the window, checks the show (above), then starts. If normalization or a true-peak ceiling
is on, Render first goes through the whole show measuring it, then writes;
the progress window says *Measuring levels (pass 1 of 2)* and then
*Writing track 1 of …*, with the time left worked out again for the
second pass (see [Progress](getting-started.md#progress)). The log lists each track with the gain applied
and its loudness and true peak, then the other files. A red line above the
button says what's missing if it can't start yet. **Stop** stops it; tracks
already written stay.
