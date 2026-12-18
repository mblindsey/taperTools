# Show info {#show-tab}

*Videos: [W3. Show info: the details](videos.md#w03-show-info), [W4. Look up the setlist](videos.md#w04-setlist), [W5. The info file](videos.md#w05-info-file)*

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
show to show: your name, your gear (source), your transfer steps (lineage),
your setlist.fm key and how you like your info file laid out. Choose one in
**Use profile**: it fills **Source**, **Lineage**, **Recorded by** and
**Transferred by** when you leave them empty (the boxes show its values in
grey), adds its extra lines and notes to the info file, and brings its
[info file style](#style). Choose "(none)" to leave it out.

Keep as many profiles as you like, one per rig say. **Edit profiles** opens
them here: see [Taper profiles](profiles.md).

## The show {#show-details}

- **Artist** and **Date** (`YYYY-MM-DD`) are needed to look up the setlist.
- **Abbreviation** and **Name extra** start the show's file and folder
  names: see [below](#abbreviation).
- **Venue** and **City** go at the top of the info file and into the tags,
  and City is archive.org's *coverage* field. Write City the way the Live
  Music Archive does: `City, ST` in the US and Canada, with the state's or
  province's two-letter code (`Ithaca, NY`, `Toronto, ON`), and
  `City, Country` everywhere else (`London, England`,
  `Amsterdam, Netherlands`), or `City, Region, Country` where the region
  helps (`Byron Bay, NSW, Australia`). When you've typed it another way
  (`Ithaca, New York`, `Ithaca NY`, `Toronto, Ontario, Canada`), a
  **Use "Ithaca, NY"** button under the box offers that form; it changes
  nothing until you click it. A city with no state or country gets a
  reminder to add one.

  ![City typed as "Millbrook, Vermont", with a button under it offering archive.org's form, "Millbrook, VT"](images/show-info-city.png)
- **Album title** is the tags' album. Left empty, it's the date and venue
  (`2024-05-04 The Hall`).
- **Genre** goes into the tags.
- **Source** and **Lineage**: see
  [Source and lineage](glossary.md#source-and-lineage). Your profile fills
  them when empty.
- **Location**: where your microphones were, such as
  `SBD cage` or `FOB, 20 ft, center`. It's an info file line only:
  archive.org has no field for it, and it isn't a tag.
- **Recorded by** and **Transferred by**: who taped the show and who
  transferred it (archive.org's *taper* and *transferer*). Your profile
  fills them when empty. The labels are yours to change under
  [Info file style](#style).
- **Recorded @**: the format the show was recorded in. Left
  empty, it's read from the recording, for example
  `WAV (BWF), 24-bit / 48 kHz, stereo`. For a multitrack recorder's poly
  WAV it says which ISO tracks you used and how they reach the left and
  right: `WAV (BWF), 32-bit float / 48 kHz, 4-track poly WAV, ISO tracks 3
  (Ch1) and 4 (Ch2) as L/R`. That works both when you picked the channels
  under [Polywav channels](polywav.md#processing-channels) and when you exported ISO
  files first and opened those, as long as the poly WAV is still beside
  them (TaperBench matches the name, channel count, rate and length).
- **Seeded @**: the format of the files Render writes, with the encoder
  settings, kept up to date from the Render tab: for example
  `FLAC (level 8), 16-bit / 44.1 kHz, stereo` or
  `MP3 (LAME V0 VBR, ~245 kbps), 48 kHz, stereo`.
  Type in either box to say it your way.
- **Extra lines**: lines of your own under the header, such
  as a team name (`TEAM KANSASOURI`) or `Key: value` lines
  (`Recorder: MixPre-6 II`). Your profile's extra lines come first.
- **Notes**: anything else, such as "small cut in track 7" or thanks to
  whoever helped. One note per line in the info file; the tags' comment.
  **Note at the Editor's cursor** adds the start of a
  note for the spot the Editor's cursor is on, such as
  `d1t02 (Jack Straw) at 5:30`, ready for you to finish
  ("diginoise, cut and crossfaded").
- **Band site**: a link to the band's site, or its page for
  this show. When the setlist comes from the band's own site (phish.net,
  JerryBase and the other band sites below), its page is filled in for
  you. **Remember for this band** saves the link on this computer, and
  **Use saved** fills it in for the band's next show.

Empty fields leave their line out: there's no "N/A" or "?" in the info
file. The Live Music Archive requires a venue, source and setlist; the
[Upload](upload.md) tab asks for "unknown" when you don't know one.

### Abbreviation {#abbreviation}

File and folder names start with the band's abbreviation, the etree way:
`goose2026-11-04t01.flac` (see [File names](render.md#file-names)).
TaperBench fills it in from the artist, looking in this order:

1. your own list (one you type here is saved to it for that band; empty
   the box to type another, and leave it empty to have it filled in
   again);
2. TaperBench's built-in list of well-known trading bands;
3. the etree wiki's
   [Band Abbreviations](https://wiki.etree.org/index.php?page=BandAbbreviations)
   page;
4. the band's [Live Music Archive](https://archive.org/details/etree)
   collection: the start most of its shows' names share;
5. the band's initials (`tlg` for Tea Leaf Green), or a one-word name whole.

When the setlist comes from a Live Music Archive recording, its link names
the band's abbreviation (`gd1977-05-08...`), and that replaces initials
filled in by step 5.

The first two and the last need no internet. **Look up online** asks the
etree wiki and the Live Music Archive, and the note beside the box says
where the abbreviation came from. The etree page is fetched only when
needed and kept for 30 days, since the wiki reserves its rights; it's an
older list, so for newer bands the Live Music Archive usually knows
better. `taper abbr "Band Name" --online` does the same lookup.

### Name extra {#name-extra}

The **Name extra** goes after the date in file and folder names: it is
what the `{extra}` wildcard in Render's [Folder name](render.md#folder-name)
and [File names](render.md#file-names) writes. Leave it empty for most shows. Use it for two shows on one day (`early`, `late`),
or to tell your source from another taper's (`gefell`, `mk4`). Its two
boxes pick what goes before and after it: none, `-`, `.` or `_`. Nothing
is added when the Name extra is empty. For example:

| Name extra, before, after | Track name |
| --- | --- |
| `early`, none, none | `goose2026-11-04earlyt01.flac` |
| `gefell`, none, `_` (with set numbers) | `goose2026-11-04gefell_s1t02.flac` |
| `dpa`, `.`, `.` | `goose2026-11-04.dpa.t01.flac` |

The line beside the boxes shows the folder and first track name they
make.

## Photos {#photos}

Photos from the show (the stage, the band, the ticket, the rig, a poster),
straight from your phone: JPEG and the HEIC photos iPhones (and many
Android phones) take, PNG and GIF too. **Drop them onto the Photos square**
or click it to choose them. You can also drop them anywhere on the window
with the recording's files, on the Files tab say: on every tab except
Upload and Tools, dropped photos join this list. Each shows as a
thumbnail; the **✕** under one takes it off (the file stays on your disk).

Nothing is written yet, and your original photos are never changed.
[Render](render.md#photos) writes them into the show folder, named like the
info file: `wgb2026-12-09_cover.jpg` for the cover, then
`wgb2026-12-09_photo01.jpg`, `wgb2026-12-09_photo02.jpg` and on, in the
order shown, made ready to share (HEIC becomes JPEG, large photos are
shrunk, and where they were taken is removed).

![Photos on Show info: the cover, marked, and two more photos from the show](images/show-info-album-art.png)

### The cover (album art) {#album-art}

The first photo you add is the **Cover**; **Make cover** under another
photo picks that one instead. The cover is used three ways:

- **Album art:** [Render](render.md#tags) embeds it in each track when
  **Write tags from Show info** is ticked. FLAC, MP3, Ogg, Opus, WavPack,
  APE, WAV and AIFF tracks all get it; see
  [which files can hold album art](tags.md#album-art-formats) for where it's
  stored in each and which players show it. Every track carries its own
  copy, so a cover larger than 1000 pixels is shrunk to that for the tags
  (a phone photo comes out about 300 KB), and where it was taken is left
  out.
- **The picture next to archive.org's player:** written as
  `…_cover.jpg`, which comes before the `…_photo01.jpg` ones, and archive.org
  shows the first picture by file name (see
  [The picture next to the player](upload.md#player-picture)).
- **The case inserts' front picture** ([Print case inserts](inserts.md#pictures)).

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
date. One search asks every site that covers the band: the band's own fan
site first, when it knows one, because those are often more accurate and
have notes worth keeping, then [setlist.fm](https://www.setlist.fm), then
the [Live Music Archive](https://archive.org/details/etree). Sites you add
yourself come first ([My setlist sources](#my-sources)). The first setlist
found fills the songs box; **Also found at** lists the other sites that
have the show, with their song counts, so you can compare them and click
one to use its setlist instead.

TaperBench only reads a site that lets programs read it. It checks the
site's robots.txt first (for its API too), and stops when a site answers
with a bot check (a Cloudflare "Just a moment..." page). Those sites go to
[Search in your browser](#browser) instead, with the reason in the
tooltip. That's checked every time, so a site that opens up again is read
again.

| Site | Covers | Needs |
|---|---|---|
| [phish.net](https://phish.net) | Phish and side projects | your free [phish.net key](profiles.md#phishnet-key) |
| [El Goose](https://elgoose.net) | Goose | your browser: its robots.txt asks programs not to use its API (December 2026) |
| [All Things Umphrey's](https://allthings.umphreys.com) | Umphrey's McGee | nothing |
| [KGLW.net](https://kglw.net) | King Gizzard & The Lizard Wizard | your browser, as for El Goose |
| [Neighbortunes](https://neighbortunes.net) | Neighbor | your browser, as for El Goose |
| [Stoopidheads](https://stoopidheads.com) | Slightly Stoopid | your browser, as for El Goose |
| [Melt Base](https://meltbase.com) | Melt | your browser, as for El Goose |
| [JerryBase](https://jerrybase.com) | Grateful Dead, Jerry Garcia Band and Jerry's other bands | nothing |
| [setlists.net](https://www.setlists.net) | Grateful Dead (asked after JerryBase) | nothing |
| [Dead & Company DB](http://www.deadandcodb.com) | Dead & Company | nothing |
| [davematthewsband.com](https://davematthewsband.com/setlists/) | Dave Matthews Band | nothing |
| [LiveFootsteps](https://livefootsteps.org) | Pearl Jam and Eddie Vedder | nothing |
| [cure-concerts.de](https://www.cure-concerts.de) | The Cure | nothing |
| [BillyBase](https://billybase.net) | Billy Strings: paste the show's link, as the site can't be searched by date | nothing |
| [setlist.fm](https://www.setlist.fm) | everyone | your free [setlist.fm key](profiles.md#setlistfm-key) |
| [Live Music Archive](https://archive.org/details/etree) | every band with a collection there | nothing |

The Live Music Archive's setlist is the track titles of the show's
most-downloaded recording in the band's collection, as its taper named
them, with the venue and city. It's handy when you taped a band you don't
know, and it's there for shows no setlist site has, but it has no set
headings and may list tuning or crowd tracks: tidy it up in the songs box.

What it finds fills the **songs** box, one song per line under its set's
heading (`Set 1:`, `Set 2:`, `Encore:`), and any empty
Venue, City and Notes (with the show's notes and song notes: guests, teases,
covers). Below the lookup, **Setlist from** names the site with a link to
the show's page. The sites, setlist.fm among them, ask for this credit
wherever their setlists are used, so it's saved in your
[project](projects.md) and the info file ends with the same line
(`Setlist from setlist.fm: https://www.setlist.fm/setlist/...`). Every setlist found is **saved on this computer**
and used again next time without asking the site, except that setlist.fm's
terms allow keeping its data only for a short time: its answers are used
for 7 days, then deleted and asked for again.

**Not every show is online**, and what is found isn't always right. The
songs box is yours to edit: fix a song, add one, or type the whole setlist
yourself, one song per line. End a line with ` >` when the song runs
straight into the next. **mark segues >** adds those marks to a setlist
that's looked up.

A line such as `Set 2:`, `Encore:` or `Soundcheck:` starts a set; the
info file lists each track under its set. The Editor's Fill names skips
these lines.

The info file shows a segue on a track whose name ends in ` >`, or whose
name matches a song marked ` >` in this box. So split names filled in
before you ticked **mark segues >** (or fixed a mark here) still get their
marks, without filling the names again. When a song is played twice, the
first track with that name takes the first mark, and so on in order. File
names never carry the mark.

The Editor's split list names your tracks from these songs (its
[Fill names](editor.md#setlist) button).

### Nearby shows {#nearby}

When nothing is found for the date, **Try nearby shows** looks up the same
band's shows up to 3 days before and after it, nearest first, and puts the
first one found in the songs box. It's another show's list, and the note
says which: nothing else is filled in. The songs are still the site's, so
the credit names that show (`Setlist from setlist.fm (songs of
2024-08-16, a nearby show): ...`). Outside the jam band world most bands play the same set, or nearly,
night after night, so a show from the same tour tells you what to listen
for: play your recording, match what you hear, and fix the list. For bands
that never repeat a set (Phish, the Dead, Goose...) it's little help.

To look further, the starter list's **setlist.fm: the artist's shows**,
under **Search in your browser**, opens every show setlist.fm has for the band, so you can read the
tour around your date. On the command line, `taper setlist "Band" DATE
--nearby 3` does the same when the show itself isn't found.

### Search in your browser {#browser}

Some sites ask programs to stay away, and TaperBench respects that: it
never reads them, not even one page. **Search in your browser**, beside the
lookup, is one menu of those sites, each opened in your own browser at the
show's page or the site's search for it:

- **bt.etree.org**, the etree BitTorrent tracker, whose torrents carry
  each show's info file. Its robots.txt asks every program to stay off the
  whole site and it's behind a Cloudflare bot check, so TaperBench only
  builds the search you would type: the show's date as torrent names write
  it (`94-05-04`, which finds `1994-05-04` and `ph1994-05-04` too, since the
  tracker matches words anywhere in a name), the band (the tracker's own
  band list; a band it doesn't list searches every band), and torrents with
  no seeders included. The tracker shows 50 results a page.
- Your own [link sources](#my-sources) for the band.
- Any site the lookup couldn't read this time, such as El Goose: its year
  of shows, or the site.

![Search in your browser, open beside the lookup: the etree tracker's search and two of your own sources](images/show-info-browser.png)

Open the show there, copy its setlist (on the tracker, the torrent's
description), paste it into the songs box and press
[Read pasted setlist](#paste).

The etree database (etreedb.org) is behind the same kind of bot check:
it's in the starter list as a link, and TaperBench never reads it, even
from a link you paste.

### Read a pasted setlist {#paste}

Paste a torrent's description, an info file or a forum post into the songs
box, then press **Read pasted setlist**. It keeps:

- the songs, numbered or not (`01. Song`, `d1t01 - Song`, `101 Song`,
  times like `12:31` dropped), under their set headings (`Set 1:`,
  `Set II`, `Encore:`, or `E: Song` on one line); disc headings
  (`Disc 1`, `CD2`) are dropped;
- segues written `>`, `->` or `→`, as ` >`;
- footnote marks after a song (`Song *`, `Song #^`), as written, and the
  lines that explain them (`* with Sam Bush`) and any `Notes:` section,
  added to **Notes** for the info file;
- the show's date, when Date is empty.

Source, lineage, taper and checksum lines are left out. Pasted songs are
your own, so they replace any site's **Setlist from** credit. Check what it
read, and add where it came from to Notes if you like.

### Setlist link {#setlist-link}

Paste a link to the show's page in the box beside the button to use that
setlist instead of searching. A link to one of the sites above is read by
that site's own reader, and a Live Music Archive recording's page
(`archive.org/details/...`) gives its track titles, in the order of its
files. A link to one of [your own sources](#my-sources) is credited to it:
a Songfish site of yours is read through its API (before a built-in one
for the same site), while a link source of yours never takes over a site
listed above, so a setlist.fm link still goes through setlist.fm's own
reader. A link to any other site (a band's own site, a fan
site TaperBench doesn't know yet...) is read by a general reader that
looks for "Set 1" / "Encore" headings or a numbered list, the date and a
"Notes" section. Every site lays its pages out differently, so check what it
found. It honors the site's robots.txt, and if the page no longer loads it
tries the copy in the Internet Archive's
[Wayback Machine](https://web.archive.org). A site that's up but keeps
programs out (a bot check, or the etree tracker and database) isn't read,
and neither is its Wayback copy: open the page and paste instead. Setlists
are on public websites, so a link (or a redirect) to your own computer or
local network, such as `localhost`, `192.168.…` or `10.…`, is never read:
a link in a downloaded info file can't make TaperBench ask your router or
another device on your network anything.

### My setlist sources {#my-sources}

Your favorite band's fan site isn't on the list above? Add it yourself
under **My setlist sources**, below the lookup. For each site give a
**Name**, the **Artists** it covers (separated by commas; leave it empty
for a site that covers everyone; a band with a comma in its name, such as
Earth, Wind & Fire, is matched whole) and the **Site**'s address, then
pick its **Kind**:

- **Link** (the usual): TaperBench doesn't read the site. It's listed
  under **Search in your browser** beside **Look up the setlist**, which
  opens the show's page in your browser. Copy the songs into the songs box, or paste the page's
  link beside the button and press **Look up the setlist** to have the
  general reader try it (see [Setlist link](#setlist-link)). Because
  there's no reader to keep up with each site, nothing breaks when a site
  changes its pages.
- **Songfish site**: a site built on Songfish (like El Goose or KGLW.net,
  which answer at `<site>/api/v2`). It's looked up for you, before the
  built-in sites, for the artists it covers, when the site's robots.txt
  allows its API (most Songfish sites' no longer do).

**Search in your browser** opens the **Show page** when the date is
filled in, otherwise the **Search page**, otherwise the site.

![My setlist sources: Search in your browser beside the lookup, and a fan site's name, artists, kind, site and show page link with blanks for the date](images/show-info-my-sources.png)

#### Blanks in links {#show-page-blanks}

The **Show page** and **Search page** take blanks that TaperBench fills in
from Artist and Date:

| Blank | For 1997-03-11, Widespread Panic |
|---|---|
| `{yyyy}` `{yy}` | `1997` `97` |
| `{mm}` `{dd}` | `03` `11` |
| `{m}` `{d}` | `3` `11` |
| `{date}` | `1997-03-11` |
| `{artist}` | `Widespread%20Panic` (for a search box) |
| `{artist-slug}` | `widespread-panic` (as many sites' links spell it) |

To find the pattern, open one show on the site and look at its link. A
few from the starter list (see [below](#sources-file)):

| Site | Covers | Show page or Search page |
|---|---|---|
| Everyday Companion | Widespread Panic | Show page `https://www.everydaycompanion.com/setlists/{yyyy}{mm}{dd}a.asp` |
| LivePhish | Phish | Search page `https://www.livephish.com/on/demandware.store/Sites-LivePhish-Site/default/Search-Show?q={m}/{d}/{yyyy}` |
| nugs.net | many bands | Search page `https://www.nugs.net/search/?q={artist}+{m}/{d}/{yyyy}` |
| Brucebase | Bruce Springsteen | Search page `https://brucebase.wikidot.com/{yyyy}` |
| Relisten | bands on the Live Music Archive | Show page `https://relisten.net/{artist-slug}/{yyyy}/{mm}/{dd}` |

**Robots.txt**: a site's robots.txt can ask programs not to read its
pages or use its API, and TaperBench respects that when it reads a link
you paste or asks a Songfish site. Untick **Respect the site's
robots.txt** to read it anyway; following that site's terms of use is
then up to you. Sites behind a bot check, and the etree tracker and
database, are never read either way. Opening a page in your browser is
just you visiting the site.

**Built-in sources** lists the sites above: untick one not to ask it.

#### The sources file {#sources-file}

Your sources are kept in `setlist-sources.txt`, a plain text file.
**Kept in** shows where. It starts in TaperBench's settings folder;
**Choose folder…** keeps it somewhere else, such as a synced or backed-up
folder, or one you share with a taping friend. A folder that already has
a `setlist-sources.txt` is used as it is; otherwise yours is saved there.
**Use the settings folder** goes back.

Until you save your own, TaperBench uses the **starter list** it comes
with: 31 sites, all of them links listed under **Search in your browser**
for the bands they cover. Several sites often have the same show, or another
taper's source of it; that's fine, so they're all kept.

- Fan archives: Everyday Companion, Deadlists, GDSets, Brucebase, DMB
  Almanac, Brownbase, U2gigs, Five Horizons, Setlist Oracle, Still On The
  Road, BMFSDB, Daniel Base, the Biscuits Internet Project, Phantasy Tour,
  Go Set and Concert Archives.
- Recordings: Relisten and Phish.in, and the official live stores
  LivePhish and nugs.net.
- Trading sites: The Traders' Den, Dimeadozen and SHNFLAC, whose shows
  carry their info files, the etree database of shows and sources, and the
  tapers' forum Taper's Section, whose board of shows has posts found
  nowhere else. They need a free account: sign up and sign in in your
  browser once. The etree BitTorrent tracker is built in
  ([above](#browser)).
- Google Drive: many shows are shared there "to anyone with the link",
  but Drive has no public list of them. A folder can be found only where
  someone posted its link and Google picked it up, so this Google search
  finds some, not most.
- Usenet, where tapers traded setlists before the web: searches of
  rec.music.gdead and rec.music.phish on Google Groups (no account needed),
  and of every newsgroup (Google asks you to sign in). A free Usenet server
  for a newsreader is listed too, turned off, as it has no page per show.

A few lines are commented out: the ones that would have TaperBench read a
site whose robots.txt asks programs not to (U2gigs, Five Horizons, and Go
Set's API). The note above each says what turning it on means.

Edit it here as a **List** or as **Text**, then **Save** (or **Undo
changes**). Or press **Open in text editor** and edit it there: when you
save it, TaperBench reads it again (it looks for changes once a second).
Any text editor will do: UTF-8 is best, but a file saved as Windows
"ANSI" or "Unicode", or with a byte-order mark, is read too, accents and
all, and saved back as UTF-8. TaperBench saves the file to a temporary
file first and then moves it into place, so a crash can't leave it half
written. Each site is its name in brackets
followed by `key = value` lines, and a line starting with `#` is a
comment:

```ini
# Widespread Panic's setlist archive.
[Everyday Companion]
artists = Widespread Panic
site = https://www.everydaycompanion.com
kind = link
show page = https://www.everydaycompanion.com/setlists/{yyyy}{mm}{dd}a.asp
notes = "a" is the day's first show
# robots.txt = ignore

[Built-in sources turned off]
setlistsnet
```

The other keys are `search page`, `robots.txt` (`respect` or `ignore`) and
`enabled` (`yes` or `no`). Remove the `#` from a line to use it. Your
comments stay where they are when TaperBench saves the file, and lines it
doesn't know are kept too. A line it can't read is named under the list
(with its line number) until you fix it. On the command line,
`taper setlist --sources` lists your sources with the built-in ones, and
`--source "Everyday Companion"` asks just that one.

## Tracks {#tracks}

One line per split in the Editor, as the info file lists them: number,
title, set and length. Each split is exactly one track, so the info file
always lists as many tracks as Render writes.

![Tracks on Show info: eleven tracks in two sets and an encore, laid out on two 80-minute discs with the second starting at the set break](images/show-info-tracks.png)

- **Two songs on one track**: name the split
  `Loose Ends > Butter Rum` in the Editor. The info file and the title tag
  keep it as you typed it, and the setlist counts both songs, so the
  tracks after it still find their sets and segues.
- **Set**: taken from the setlist's headings, shown in grey. Pick a set
  from the list, or type another name under it, to choose it yourself; the
  rest of the track's old set moves with it. A set you picked that differs
  from the setlist's is white, with a **↺** that gives it back to the
  setlist (its tooltip names the set it gives back). A pick that matches
  the setlist stays grey, with no ↺, as there's nothing to give back. It's
  the same set as the Editor's [Set column](editor.md#sets).

### Discs {#discs}

Tick **Lay the show out on discs** to list the tracks by disc, as for a
show traded on CD-R. Each disc gets a heading with its own time, numbers
start again at 01 on each disc (or run on, if you choose under
[Info file style](#style)), and a set that runs over two discs is headed
"(cont.)" on the second.

You choose where each disc starts: tick **New disc** on its first track.
**Suggest discs** fills them in for you: as few discs as the show fits on,
breaking at a set's end where it can, else after a track that doesn't
segue, so a great segue isn't split unless nothing else fits. A set can be
longer than a disc; then the break falls inside it. Move any break you
like.

The discs' times are shown under the list and turn red when a disc won't
fit on the chosen **80-minute** (79:57) or **74-minute** CD-R. Times count
whole CD frames per track, as a burner writes them. Render won't start with
an over-full disc unless you tick **Allow discs that are too long** (for a
larger medium). A disc over 74 minutes that fits on an 80-minute CD-R
adds "Disc 2 needs an 80-minute CD-R" to the notes.

## Info file style {#style}

How the info file is laid out. **Save as the profile's style** keeps these
choices in your [profile](profiles.md), so every show made with it starts
the same way; **Reset to the standard style** goes back to the defaults.

- **Labels**: the words before the taper, transferer, mic
  location and format lines. The defaults are `Recorded by`,
  `Transferred by`, `Location`, `Recorded @` and `Seeded @`. A label ending
  in `@` or `:` is followed by a space, any other by `: `. Clear a label to
  leave its line out. Labels are only words in the text: each value is kept
  as its own field, so nothing depends on them.
- **Track numbers**: `01. Title` (the default), `01 Title`, `t01 Title` or
  `d1t01 Title`.
- **Times**: `Title [12:59]` (the default), `Title (12:59)`, in a column,
  or none; to the second (`12:59`, or `1:02:05` past an hour) or to the CD
  frame (`12:59.38`, as shntool and CD Wave write them).
- **On discs**: numbers restart on each disc, or run on.
- **Header**: venue and city on their own lines (the default, the Live
  Music Archive's fields in order), or `Venue - City, ST` on one line.
- **Seed notes** (on unless you turn it off): short notes on what
  TaperBench did to the audio, written from the Editor's and Render's
  settings: fades, track levels and polarity in the mixer, EQ,
  recentering, stereo width, external plugins (named only by their kind,
  as `External VST3 plugin processing`), normalizing and gain, bit depth
  and dither, resampling, the format change (`Converted from WAV to FLAC
  (level 8)`), and for CD-quality files whether every track ends on a CD
  sector boundary. A profile saved with seed notes off keeps them off.
- **Include checksums**: adds the `.ffp` and `.md5` files' contents at the
  end. They're written as their own files either way, which is what most
  traders expect now, so this is off.
- **Include shntool len table**: adds an `shntool len` table of the
  rendered files at the end, with its `cdr` column showing any sector
  boundary problems.
- **Plain ASCII tags**: writes the tags in plain ASCII for
  old car stereos and hardware players: accents folded (é to e), curly
  quotes straightened, anything else left out. The info file keeps what
  you typed.

## Info file preview {#preview}

The box at the bottom shows the info file as Render would write it now:
these details, your profile, the track list from the Editor's splits (with
times) and the notes, in the order etree and the Live Music Archive are
used to:

```text
The Fieldstone Ramblers
2024-08-17
Riverside Grange Hall
Millbrook, VT

Source: Schoeps MK4 > Sound Devices MixPre-6 II
Lineage: SD card > TaperBench (edits, tracking, FLAC 8)
Location: FOB, DFC, 7 ft high
Recorded by: Sam Okafor
Transferred by: Sam Okafor
Recorded @ WAV (BWF), 24-bit / 48 kHz, stereo
Seeded @ FLAC (level 8), 16-bit / 44.1 kHz, stereo

TEAM NAME

Set 1
01. Lantern Road [9:00]
02. Copper Kettle > [12:00]
03. Night Ferry * [14:00]
04. Hollow Pines > Lantern Road (reprise) [18:00]

Encore
05. Last Bus Home [7:00]

Total time: 1:00:00

Notes:
* with a fiddler from the opening band

Seed notes:
- EQ
- 24-bit to 16-bit, TPDF dither
- Resampled from 48 kHz to 44.1 kHz
- Converted from WAV to FLAC (level 8)
- Sector boundaries checked: every track ends on a CD sector boundary

Band Site: https://fieldstone.example/shows/2024-08-17
```

![The info file preview on Show info: the made-up show above laid out on two discs, with set headings, times, the total and the seed notes](images/show-info-preview.png)

An untitled track is listed as `?`, so someone can fill it in later. You
can select text in the preview and copy it to another app.

When the show is laid out on discs, each set heading also shows the set's
time. Tracks with no set (tuning between sets, say) are listed under the
set before them and count toward its time.

### Edit by hand {#edit-by-hand}

Tick **Edit by hand** to make the text yours: type in it freely, and
Render writes it exactly as it is. This is where footnotes go: add `*`,
`^` or `#` (and `**`, `^^`, `##` for more) after a track's title and the
matching note under Notes, as many or as few as you like. Your edits are
saved with the project.

The **Recorded @** and **Seeded @** lines and the **Seed notes** keep
following the recording and the Editor's and Render's settings for as
long as you leave them as they were: pick MP3 instead of FLAC on the
Render tab and they change in your text too. Once you change one of
them, it's yours and stays as you typed it, as does everything else.

If the splits or details change while you're editing, a bar above the text
says so (for example "15 splits, 14 tracks in your text") and offers:

- **Keep my text**: leave it as it is.
- **Update track lines only**: replace the track list with the new one,
  keeping the footnote marks you typed after each title. Everything else
  stays as you typed it.
- **Start over from the fields**: throw the edits away and start again.

**Use these titles** copies the titles in your text to the Editor's
splits, and so to the tags, when there are as many as there are splits.

Unticking **Edit by hand** asks before your edits are thrown away.

### What goes into the tags {#tag-titles}

The info file keeps every character you type. The title tags get a light
clean-up: footnote marks at the end are left out (they point to notes
the tag doesn't carry, so `In Your Eyes *` is tagged `In Your Eyes`), and
control characters and repeated spaces go. Segue marks stay:
`Loose Ends > Butter Rum` is a fine title in FLAC, MP3, Ogg and M4A tags,
and the Live Music Archive keeps it. File names are stricter: they never
carry `>`, footnote marks or spaces.
