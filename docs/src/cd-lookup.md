# CD lookup {#cd-lookup}

Every audio CD can be recognised by its table of contents: how many tracks
it has and exactly where each one starts. **Tools › CD lookup** works that
out from tracks ripped earlier and asks the online databases for the
artist, album and track names, so you don't have to type them.

![Tools › CD lookup with two matching releases and the chosen one's track list](images/tools-cd-lookup.png)

## Looking up a disc {#looking-up-a-disc}

1. Add the disc's tracks to the [Files](files.md) tab, one file per track,
   in disc order. They must be CD audio (44.1 kHz, 16-bit stereo), in any
   lossless format.
2. Open **Tools › CD lookup (MusicBrainz, GnuDB)** and click **Look up**.

The log shows the disc's three IDs, then the number of matches:

- the **MusicBrainz disc ID**, used by [MusicBrainz](https://musicbrainz.org);
- the **freedb ID**, used by GnuDB (and the old freedb and CDDB);
- the two **AccurateRip IDs**, which name the disc in the AccurateRip
  database of rip checksums.

Only the table of contents goes to the databases, not your files. A
lookup can only match if the tracks are exactly as long as on the CD:
tracks that were joined, split differently or trimmed, a disc with hidden
audio before track 1, or an Enhanced CD (one with a data track) won't be
found. Tracks that don't end on a CD sector boundary are flagged in the log.

### MusicBrainz and GnuDB {#databases}

MusicBrainz is always asked. It needs no account, and has most commercial
releases, with separate entries for each pressing.

GnuDB (the successor to freedb) also has many CDs MusicBrainz doesn't,
including traded and self-released discs, but it only answers programs that
send their user's own email address. Add yours under
[Email for GnuDB CD lookups](profiles.md#gnudb-email) in your profile to
ask GnuDB too.

## Choosing a match {#choosing-a-match}

Each match shows its artist and title, with the date, country and format
(MusicBrainz) or genre (GnuDB) to help pick the right release, and a link to
its page. Choose one to see its track list, then click **Write these tags
to the files** to write the artist, album, date, track titles, track
numbers and disc number into the files. Other tags, such as comments, album
art and taper fields, are kept.

## From the command line {#command-line}

```sh
taper disc id d1/                      # the IDs and the table of contents
taper disc lookup d1/                  # the matches, numbered
taper disc lookup d1/ --tag 2          # write match 2's tags to the tracks
taper disc lookup d1/ --tag 2 --titles songs.txt   # and its titles to a file
taper disc lookup show.flac --cue show.cue          # a single-file rip
```

`--gnudb-email ADDRESS` asks GnuDB too (or set it once with
`taper profile set NAME --gnudb-email ADDRESS`).

If you run your own MusicBrainz mirror, set the `TAPERTOOLS_MUSICBRAINZ_URL`
environment variable to its address (for example `http://localhost:5000`)
to ask it instead of musicbrainz.org.
