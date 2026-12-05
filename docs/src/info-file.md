# Info file {#info-file-tab}

Every traded show comes with a text file describing it: the band, date,
venue, the recording's source and lineage, who taped and transferred it, the
set list with track times, and often the checksums. The Info file tab builds
it for you in the usual etree style.

## Making an info file {#making-an-info-file}

1. **Show folder**: choose the folder holding the show's audio files.
2. Pick your **Profile** and fill in the show details.
3. Press **Generate preview**. TaperTools reads the files' tags, names and
   lengths, adds your profile's details and the set list, and shows the
   result below. Nothing is saved yet.
4. Edit the text if you like, then press **Save**.

## Profile {#profile}

A [taper profile](profiles.md) holds the details that are the same for every
show you record: your name, your gear (source), your transfer steps
(lineage) and your setlist.fm key. Choose one here and they're filled in for
you. Choose "(none)" to leave them out.

## Show details {#show-details}

- **Artist** and **Date** are needed to look up the set list. Write the date
  as `YYYY-MM-DD`.
- **Venue** and **City** go at the top of the file.
- **Notes**: anything else, such as "small cut in track 7" or thanks to
  whoever helped.

Boxes left empty are filled from the files' tags where possible.

## Set list {#set-list}

With **Look up the setlist online** ticked, TaperTools fetches the set list
and show notes for that artist and date and matches the songs to your tracks
in order. It asks the band's own fan site first, when it knows one, because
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
| [setlist.fm](https://www.setlist.fm) | everyone | your free [setlist.fm key](profiles.md#setlistfm-key) |

The show notes and song notes (guests, teases, covers, "acoustic") go into
the info file's notes, and the file ends with a line naming the site and the
show's page, as the sites ask.

Every setlist found is **saved on this computer** (in the `setlists` folder
next to your profiles) and used again next time without asking the site, so
it stays available even if the site goes away.

### Setlist link {#setlist-link}

Paste a link to the show's page in **Setlist link** to use that setlist
instead of searching. A link to one of the sites above is read through its
API. A link to any other site (jerrybase.com, cure-concerts.de,
livefootsteps.org, a band's own site...) is read by a general reader that
looks for "Set 1" / "Encore" headings or a numbered list, the date and a
"Notes" section. Every site lays its pages out differently, so check what it
found in the preview. It honors the site's robots.txt, and if the page no
longer loads it tries the copy in the Internet Archive's
[Wayback Machine](https://web.archive.org).

Check the result: if you split banter or tuning into separate tracks, the
songs may need shifting by hand in the preview.

## Checksums {#checksums}

**Include checksum files** copies the contents of the folder's `.ffp`, `.md5`
and `.st5` files to the end of the info file, as many traders like. Make the
checksum files first on the [Verify](verify.md#checksum-files) or
[Convert](convert.md#checksums) tab.

## Writing tags {#writing-tags}

**Write titles and show details to tags** also writes the song titles, track
numbers, artist, date, venue and city into the audio files' tags when you
press **Generate preview**. Handy after a set list lookup, so the files and
the info file agree.

## Saving {#saving}

The big box at the bottom is the info file. You can type in it freely.
**Save** writes it into the show folder, named after the folder: a show in
`gd1977-05-08.sbd.miller.flac16` gets `gd1977-05-08.sbd.miller.flac16.txt`.
