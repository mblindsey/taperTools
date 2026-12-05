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

With **Look up the setlist on setlist.fm** ticked, TaperTools fetches the set
list for that artist and date from [setlist.fm](https://www.setlist.fm) and
matches the songs to your tracks in order. It needs your own free setlist.fm
API key, saved in your [profile](profiles.md#setlistfm-key).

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
