# Info file for a finished folder {#info-file-tab}

*Video: [T5. Info file for a finished folder](videos.md#t05-info-file)*

Every traded show comes with a text file describing it: the band, date,
venue, the recording's source and lineage, who taped and transferred it, the
set list with track times, and often the checksums.

For a show you render, [Render](render.md#info-file) writes it for you. This
section of the [Tools](tools.md) tab makes one for a folder of tracks you
already have (from before TaperBench, say), in the usual etree style.

## Making an info file {#making-an-info-file}

1. Fill in the show on the [Show info](show-info.md) tab: artist, date,
   venue, city, notes and, if you have one, the setlist link.
2. In **Info file for a finished folder**, choose the **Show folder**
   holding the tracks.
3. Press **Generate preview**. TaperBench reads the files' tags, names and
   lengths, adds the show's details, your profile and the set list, and
   shows the result below. Nothing is saved yet.
4. Edit the text if you like, then press **Save**.

## Profile {#profile}

A [taper profile](profiles.md) holds the details that are the same for every
show you record. Choose one here, or "(none)" to leave them out. It's the
same choice as on Show info, so a profile chosen here also brings its
[info file style](profiles.md#info-style) and names.

## Set list {#set-list}

With **Look up the setlist online** ticked, TaperBench fetches the set list
and show notes for that artist and date (or reads the setlist link) from the
same sites as [Show info](show-info.md#setlist), and matches the songs to
the tracks in order when their numbers agree. Check the result: if you split
banter or tuning into separate tracks, the songs may need shifting by hand
in the preview.

## Checksums {#checksums}

**Include checksum files** copies the contents of the folder's `.ffp`, `.md5`
and `.st5` files to the end of the info file, as many traders like. Make the
checksum files first in [Checksums and checks](verify.md#checksum-files).

## Writing tags {#writing-tags}

**Write titles and show details to tags** also writes the song titles, track
numbers, artist, date, venue and city into the audio files' tags when you
press **Generate preview**. Handy after a set list lookup, so the files and
the info file agree. This changes the files in the folder.

## Saving {#saving}

The big box at the bottom is the info file. You can type in it freely.
**Save** writes it into the show folder, named after the folder: a show in
`gd1977-05-08.sbd.miller.flac16` gets `gd1977-05-08.sbd.miller.flac16.txt`.
