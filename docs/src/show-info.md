# Show info {#show-tab}

Show info holds what the show *was* and who recorded it: the artist, date,
venue and city, the recording's source and lineage, the setlist, and your
saved taper profiles. Nothing is written from this tab: [Render](render.md)
puts these details into the tracks' tags and the info file.

Fill in what you know and leave the rest empty; empty fields are left out.
When you open a recording, empty fields are filled from its tags, and the
date from a taper-style name such as `gd1977-05-08` or, failing that, from
the date the recorder wrote into the file, where they can be.

![Show info: the show's details, filled in for the tags and the info file](images/show-info.png)

## Taper profile {#profile}

A [taper profile](profiles.md) holds the details that stay the same from
show to show: your name, your gear (source), your transfer steps (lineage)
and your setlist.fm key. Choose one in **Use profile**: it fills **Source**,
**Lineage**, **Taper** and **Transfer by** when you leave them empty (the
boxes show its values in grey), and adds its notes to the info file. Choose
"(none)" to leave it out.

Keep as many profiles as you like, one per rig say. **Edit profiles** opens
them here: see [Taper profiles](profiles.md).

## The show {#show-details}

- **Artist** and **Date** (`YYYY-MM-DD`) are needed to look up the setlist.
- **Venue** and **City** go at the top of the info file and into the tags.
- **Album title** is the tags' album. Left empty, it's the date and venue
  (`2024-05-04 The Hall`).
- **Genre** goes into the tags.
- **Source**, **Lineage**, **Taper** and **Transfer by**: see
  [Source and lineage](glossary.md#source-and-lineage). Your profile fills
  them when empty.
- **Notes**: anything else, such as "small cut in track 7" or thanks to
  whoever helped. One note per line in the info file; the tags' comment.

## Album art {#album-art}

A picture (JPEG, PNG or GIF) for every track's tags, such as a ticket stub
or poster. Players show it as the cover. **Drop it onto the Album art
square** or click the square to choose a file; a preview shows what you
picked, and **Remove** takes it off. A picture dropped anywhere on the
window, except on the Tools tab, lands here.

Nothing is written yet: [Render](render.md#tags) embeds the picture in each
track when **Write tags from Show info** is ticked. FLAC, MP3, Ogg, Opus,
WavPack, APE, WAV and AIFF tracks all get it; see
[which files can hold album art](tags.md#album-art-formats) for where it's
stored in each and which players show it. Keep it under about 500 KB,
because every track carries its own copy.

![Album art on Show info: a poster picked for the show, shown with its file name and size](images/show-info-album-art.png)

## From the recorder {#recorder}

When the recording's first file is a Broadcast WAV (or a FLAC keeping one),
this section shows what the recorder wrote into it: the recorder, when the
take started, its timecode, the iXML project, scene, take and notes, the
input names, the coding history and the marks. See
[Recorder metadata and timecode](recorder-metadata.md) for what each one is.
It's for reference: nothing here is edited, and Render keeps it in FLAC
tracks with each track's own timecode.

**Add to notes** adds one line to **Notes**, for the info file, such as
"Recorded on ZOOM F6, started 2025-07-14 20:14:03, timecode 20:14:03;02
(29.97 fps drop-frame)".

![From the recorder on Show info: a Zoom F6 take's recorder, start time, drop-frame timecode, iXML scene and take, input names and two marks](images/show-info-recorder.png)

## Setlist {#setlist}

**Look up the setlist** fetches the songs and show notes for the artist and
date. It asks the band's own fan site first, when it knows one, because
those are often more accurate and have notes worth keeping, then
[setlist.fm](https://www.setlist.fm):

| Site | Covers | Needs |
|---|---|---|
| [phish.net](https://phish.net) | Phish and side projects | your free [phish.net key](profiles.md#phishnet-key) |
| [El Goose](https://elgoose.net) | Goose | nothing |
| [All Things Umphrey's](https://allthings.umphreys.com) | Umphrey's McGee | nothing |
| [KGLW.net](https://kglw.net) | King Gizzard & The Lizard Wizard | nothing |
| [Neighbortunes](https://neighbortunes.net) | Neighbor | nothing |
| [Stoopidheads](https://stoopidheads.com) | Slightly Stoopid | nothing |
| [JerryBase](https://jerrybase.com) | Grateful Dead, Jerry Garcia Band and Jerry's other bands | nothing |
| [setlists.net](https://www.setlists.net) | Grateful Dead (asked after JerryBase) | nothing |
| [Dead & Company DB](http://www.deadandcodb.com) | Dead & Company | nothing |
| [davematthewsband.com](https://davematthewsband.com/setlists/) | Dave Matthews Band | nothing |
| [LiveFootsteps](https://livefootsteps.org) | Pearl Jam and Eddie Vedder | nothing |
| [cure-concerts.de](https://www.cure-concerts.de) | The Cure | nothing |
| [BillyBase](https://billybase.net) | Billy Strings: paste the show's link, as the site can't be searched by date | nothing |
| [setlist.fm](https://www.setlist.fm) | everyone | your free [setlist.fm key](profiles.md#setlistfm-key) |

What it finds fills the **songs** box, one song per line, and any empty
Venue, City and Notes (with the show's notes and song notes: guests, teases,
covers). The info file ends with a line naming the site and the show's
page, as the sites ask. Every setlist found is **saved on this computer**
and used again next time without asking the site.

**Not every show is online**, and what is found isn't always right. The
songs box is yours to edit: fix a song, add one, or type the whole setlist
yourself, one song per line. End a line with ` >` when the song runs
straight into the next. **mark segues >** adds those marks to a setlist
that's looked up.

The info file shows a segue on a track whose name ends in ` >`, or whose
name matches a song marked ` >` in this box. So split names filled in
before you ticked **mark segues >** (or fixed a mark here) still get their
marks, without filling the names again. When a song is played twice, the
first track with that name takes the first mark, and so on in order. File
names never carry the mark.

The Editor's split list names your tracks from these songs (its
[Fill names](editor.md#setlist) button).

### Setlist link {#setlist-link}

Paste a link to the show's page in the box beside the button to use that
setlist instead of searching. A link to one of the sites above is read by
that site's own reader. A link to any other site (a band's own site, a fan
site TaperTools doesn't know yet...) is read by a general reader that
looks for "Set 1" / "Encore" headings or a numbered list, the date and a
"Notes" section. Every site lays its pages out differently, so check what it
found. It honors the site's robots.txt, and if the page no longer loads it
tries the copy in the Internet Archive's
[Wayback Machine](https://web.archive.org).

## Info file preview {#preview}

The box at the bottom shows the info file as Render would write it now:
these details, your profile, the track list from the Editor's splits (with
times) and the notes. The checksum files are added when Render makes them.
To change it, change the details above or the track names in the Editor.
You can select text in it and copy it to another app.
