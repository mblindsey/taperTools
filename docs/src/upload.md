# Upload {#upload-tab}

*Videos: [W14. Upload to archive.org](videos.md#w14-upload), [W15. Share by copy or torrent](videos.md#w15-copy-torrent)*

Upload comes after Render: once [Render](render.md) has written the finished show
folder, this tab shares it. You can:

- **upload it to archive.org**, to the Live Music Archive or, for
  taper-friendly bands without an LMA collection, its Taper's Section,
  with the show's details from [Show info](show-info.md);
- **copy it to another folder**: a NAS, a USB drive, or the folder that
  Dropbox, Google Drive, Box, OneDrive, iCloud Drive or Proton Drive keeps
  in sync, so that service's app uploads it for you;
- **make a .torrent** of it for a tracker such as etree's.

Pick one under **[Send to](#send-to)** and press **Upload** at the bottom
right of the window.

The show's photos usually arrive with the tracks: add them on
[Show info › Photos](show-info.md#photos) and Render writes them into the
folder. Before sharing, you can still add more **photos from the show** to
the folder here ([Show photos](#show-photos)), so they go along with the
recording.
Apart from that, nothing on this tab changes the show folder: it's only
read.

## The show folder {#show-folder}

The tab starts with the folder Render wrote the tracks to. To share another
one (a show you rendered last week, say), click **Choose…**; **Use the folder
Render made** goes back.

Under the folder's name you'll see how many files it holds, their size and
the show's running time. If you add or remove files afterwards, click
**Check folder again**. Uploading to archive.org looks at the folder again
first, too: if a file was added, removed or replaced, or the info file
changed, since you looked, nothing is sent; the status line says so, and
you tick the confirmations again before uploading.

Opening another project starts the tab afresh for that show: its folder,
the band's look-up, the identifier and the ticked confirmations aren't
carried over from the show before. Your keys and where you copy shows to
are kept.

## Send to {#send-to}

**Send to** picks where the **Upload** button sends the show folder:

- **archive.org**: the [Live Music Archive or the Taper's
  Section](#live-music-archive);
- **A folder, drive or cloud folder**: [a copy](#copy), checked file by
  file;
- **A .torrent**: [a .torrent](#torrent) of the folder, next to it.

Only the chosen one's settings are shown, below **Send to**. **Upload**,
filled with the highlight colour at the bottom right, is grey until that
destination has everything it needs (for archive.org: no red lines and
every box ticked); the bar beside it says what it will do.

![Send to, with archive.org picked](images/upload-send-to.png)

## Show photos {#show-photos}

Tapers often take a few pictures at the show: the stage, the band, the
ticket, the rig. Shared with the recording, they make it much nicer to
come across; on archive.org one of them shows next to the player.

The usual place for them is [Show info › Photos](show-info.md#photos):
Render writes them into the show folder with the tracks, and the cover is
the tracks' album art too. **Show photos** here is for adding photos
afterwards, to a show rendered before or one TaperBench didn't render. It
puts them in the show folder, made ready to share, so the archive.org
upload, a copy and a torrent all carry them.

1. Click **Add photos…** and pick them, or drop them on the window while
   the Upload tab is open. Photos straight from a phone are fine: JPEG,
   and the HEIC photos iPhones (and many Android phones) take. PNG and GIF
   work too.
2. Pick the one to show **Next to the player** (see
   [below](#player-picture)). **Remove** takes a photo off the list.
3. Leave **Remove where each photo was taken** and **Shrink large
   photos** ticked unless you have a reason not to (see below).
4. Click **Put the photos in the show folder**. The log lists each photo
   written, with its size.

What TaperBench does to each photo, without changing your originals:

- **HEIC becomes JPEG.** archive.org shows only JPEG, PNG and GIF
  pictures, so HEIC photos are converted (TaperBench decodes them itself;
  nothing else needs to be installed).
- **It's turned upright**, the way your phone shows it.
- **Large photos are shrunk** to 1000 pixels on their long side. The Live
  Music Archive asks for pictures under about 500 kB and around 1000
  pixels at most; a phone photo comes out about 300 kB. A JPEG that is
  already small enough is kept as it is. GIFs are never shrunk (they may
  be animated). Untick **Shrink large photos** to keep them full size.
- **It's named after the show**, with only letters, digits, `.`, `-` and
  `_`, as archive.org asks, the same way Render names them: like a cover
  already in the folder (`hp2024-09-20_cover.jpg`), or like the info file
  when it's the folder Render writes to, or else after the folder
  (`hp2024-09-20.aud.rivers.flac16_cover.jpg`); then `…_photo01.jpg`,
  `…_photo02.jpg` and on. Photos you add later are numbered after those
  already there.

### The picture next to the player {#player-picture}

archive.org shows one picture next to the player of an audio item, and
makes the item's thumbnail (the tile in search results) from it by
itself: don't make a thumbnail of your own. With several pictures, it
uses **the first by file name**. The photo you pick as **Next to the
player** is named `…_cover.jpg`, which comes before the `…_photo01.jpg`
ones; picking a new one later moves the old cover along as the next
numbered photo. Under the list, TaperBench names the picture archive.org
will show, from what's in the folder now: if another picture comes first
(an `artwork` folder, say), rename or remove it. archive.org asks for
this picture to be at least 750 pixels wide; a landscape phone photo
shrunk to 1000 × 750 is.

Once the item is up, you can still pick another picture on archive.org:
on the item's **Edit** page, set that file's **Format** to **Item Image**.

### Where a photo was taken {#photo-location}

Phones record where each photo was taken (its GPS position, down to a
few metres), and anyone who downloads the photo can read it. That can
be your home, if you took the ticket's picture there. With **Remove
where each photo was taken** ticked (the default), TaperBench takes the
position out of the photo and changes nothing else: the camera, the
date and the picture stay as they were. Untick it to keep the position.

The archive.org section also warns about pictures already in the folder
that hold a position, that are over 500 kB, that archive.org won't show
(HEIC, WebP, TIFF), or whose name doesn't match what they are: a `.jpg`
that is really HEIC stops archive.org making the MP3s, so that one stops
the upload until you fix it.

![The Upload tab's Show photos section: two phone photos listed, one picked to show next to the player, with location removal and shrinking ticked](images/upload-photos.png)

## archive.org: Live Music Archive or Taper's Section {#live-music-archive}

The [Live Music Archive](https://archive.org/details/etree) (LMA) keeps
live recordings of bands that allow taping and trading, free for anyone to
stream and download. Uploading makes a new archive.org *item*: a page for
the show, holding your files and its details (band, date, venue, city,
source, lineage, taper, setlist and notes). archive.org then makes MP3 and
Ogg copies for streaming by itself.

### The rules {#rules}

archive.org doesn't check uploads before they go up. It trusts uploaders
to follow the rules, and its volunteer curators take down what breaks
them once someone reports it. A band whose wishes are ignored can withdraw
its permission for everyone, or send takedown notices, so TaperBench makes
you read the rules before your first upload: the archive.org section opens
with them, and nothing can be uploaded until you tick **I've read these
rules and will follow them**. After that they fold away under
**archive.org's rules (read)**, and they open again by themselves if a
new version of TaperBench changes them. In short:

- **The band must allow it.** Only bands that have given the archive
  permission have an LMA collection. Permission to tape is not permission
  to share on archive.org. Bands without a collection can go only to the
  [Taper's Section](#tapers-section), and only if their written taping
  policy allows taping and sharing.
- **Follow the band's policy notes.** Many bands limit what may go up: no
  soundboards or matrixes, audience tapes only, no FM, some dates off
  limits, uploads by the band only, approval first. See
  [the band's policy notes](#policy-notes).
- **Nothing commercial.** No commercial releases or copies of them (CDs,
  nugs.net, livedownloads, CD Instant Live, Bandcamp). A show the band
  releases later may have to come down.
- **No stream or broadcast rips.** No webstream rips (YouTube, Facebook
  Live, nugs streams) and nothing from XM / Sirius satellite radio.
- **Lossless only.** FLAC, WAV, AIFF or SHN, made from lossless masters.
  Don't put MP3s in the folder: TaperBench refuses to upload a folder that
  has them (or AAC, Ogg or Opus, or a
  [listening WAV](convert.md#what-converts-to-what) made from one), or
  Apple Lossless (`.m4a`), Wave64, CAF, AU or DSD files, which the LMA
  doesn't take: convert those to FLAC first.
- **Live shows only.** No studio sessions or unreleased demos (never in
  the Taper's Section; on the LMA only where the band allows them).

The archive's own pages have the full rules:
[the Live Music Archive's help page](https://help.archive.org/help/live-music-archive-etree-org/),
[the Taper's Section](https://archive.org/details/taperssection) and
[the upload guides](https://archive.org/details/lmaupload).

TaperBench also checks, for both:
- **FLAC keeps your track titles.** archive.org's MP3 and Ogg copies take
  their track titles and other tags from your FLAC files, but not from WAV
  files, so a WAV upload's copies come out untagged. A folder with
  WAV files gets a reminder to convert them to FLAC in
  [Convert](convert.md) first; it doesn't stop the upload.
- **Venue, source and the setlist are required.** Write "unknown" for a
  venue or source you don't know.
- **No banned sources.** If the source or lineage on Show info mentions
  nugs, livedownloads, Bandcamp, YouTube, Facebook Live, a webcast or
  livestream, SiriusXM or Spotify, the upload stops: those are commercial
  or stream rips. So does MP3, AAC, Ogg or Opus as a step of the chain
  (`mp3 > Audacity > flac`): a source made from lossy files isn't
  lossless.
- **Words that may or may not mean a banned source** are asked about
  instead of stopping the upload: iTunes or Apple Music (which also rip
  CDs without loss, to AIFF, WAV or Apple Lossless, as many tapers did with
  their CD-R masters), and a lossy format in a step that says it isn't
  there (`FLAC, no MP3 anywhere`). You confirm which it is under
  [Before uploading](#before-uploading).

**Upload to** shows where the show goes, and it isn't a choice:
TaperBench looks the band up on the LMA by itself as soon as Show info has
it (**Find the band** looks again). A band with an LMA collection goes to
the **Live Music Archive**, under the band's policy notes there; a band
without one goes to the **Taper's Section** (below), so a show never ends
up in Community Audio when the band already has an LMA home its uploader
didn't know about. A show the band's LMA notes keep off the LMA (a
soundboard from a NoSBD band, a date they withheld) doesn't fall back to
the Taper's Section either: the Taper's Section doesn't take what a band
restricts on its LMA page. Everything else on this section works the same
for both.

![The Upload tab's archive.org section before the first upload: archive.org's rules to read and tick, where the show goes (the band's LMA collection), then the keys and the band found on the Live Music Archive with its policy notes](images/upload-lma.png)

### The Taper's Section {#tapers-section}

The [Taper's Section](https://archive.org/details/taperssection) is the
LMA's general collection for **taper-friendly bands that have no LMA
collection of their own**. It has no per-band collections. Following the
archive's own guide ("Uploading to Taper's Section",
[tsupload.pdf](https://archive.org/download/lmaupload/tsupload.pdf) at
[archive.org/details/lmaupload](https://archive.org/details/lmaupload)),
TaperBench uploads the show to **Community Audio** with the subject
`taperssection`, the band (not the taper) as creator, the show date (not
the upload date) as date, the title "*Band* Live at *Venue* on *date*",
an etree-style identifier, and the show's info file as the description.
The LMA's admins look for `taperssection` uploads once or twice a week and
move them into the Taper's Section, so the item shows up in Community
Audio first.

The info file used is the one named after the show folder, as
[Render](render.md) writes it (otherwise the first `.txt` that isn't a
checksum or fingerprint list). A whole info file is too long to send
along with the files, so TaperBench uploads the files first and then
writes the description to the item; the log says so. If archive.org
hasn't finished making the new item after about ten minutes, the upload
still stands and the log asks you to click
[Update details on archive.org](#update-details) once the item shows up.

Its rules, and what TaperBench checks before uploading:

- **The band must not have an LMA collection.** TaperBench checks this
  by itself (see **Upload to** above): a band with one goes to the LMA.
  Only whether there is a collection counts here, not the permission and
  policy notes in it, which are the LMA's own rules.
- **The band must be taper-friendly.** You confirm that the band's written
  policy allows taping and sharing. **Band's taping policy** can hold a
  link to it (its website, or a post from the band); it's optional, and
  goes in the item's notes for the LMA's admins.
- **An etree-style identifier.** Community Audio's own uploader names the
  page after a file; the guide asks for the LMA's style instead (band
  abbreviation, then the show date: `wgb2026-12-09`, or with more such as
  `wgb2026-12-09.aud.smith.flac24`), and it can never change. TaperBench
  suggests one and won't upload with an identifier that doesn't start with
  an abbreviation and the show's date.
- **No studio material, commercial downloads or stream rips.** Studio
  sessions and unreleased demos aren't allowed, nor are commercial
  downloads (unless the band's written policy allows them) or webstream
  rips, even free ones. Anything a band restricts on its LMA page isn't
  allowed either.
- **FLAC (preferred), WAV or AIFF only.** Lossy files are refused, and so
  are SHN, APE, WavPack, TTA, Apple Lossless, Wave64, CAF, AU and DSD:
  convert them to FLAC first in
  [Convert](convert.md).
- **An info file.** The folder must hold the info `.txt` that
  [Render](render.md) writes; it becomes the item's description.
- **FLAC fingerprints if possible.** A folder of FLACs with no `.ffp`
  gets a reminder, which doesn't stop the upload.
- **Tagged tracks.** The guide calls tagging essential: every track should
  carry the artist, venue, date and song title. Tracks missing any of
  these get a reminder (it doesn't stop the upload). [Render](render.md#tags)
  tags the tracks it writes from Show info, and [Edit tags](tags.md) fixes
  files you already have. The same reminder shows for the LMA.
- **WAV gets the same reminder as on the LMA:** its MP3 copies have no
  track titles, so FLAC is the better choice.

The identifier (the end of the item's address) is checked and suggested as
for the LMA. As there, it can't be changed after uploading, but the title
can be, from your item's page on archive.org.

#### Uploading in your browser instead {#web-uploader}

The archive's guide uploads with archive.org's own web uploader (the green
**Upload Files** button). **Open archive.org's uploader**, shown for the
Taper's Section next to **Update details on archive.org**, does the same without S3
keys: once the checks pass and the boxes are ticked, it opens
archive.org's uploader in your browser with the identifier (the page URL),
title, creator, date, subjects (`taperssection` and your **More subjects**) and the
show's details already filled in, as archive.org lets uploaders preset
them ([archive.org's blog](https://blog.archive.org/2013/02/08/presetting-metadata-with-the-new-beta-uploader/)).
The collection is left at the uploader's own choice, Community Audio.
Drop the folder's files on the page, check the details, and click
**Upload and Create Your Item**. An info file too long to fit in the
page's address is copied to the clipboard instead: paste it into
**Description**, as the guide says.

If an item went up without the `taperssection` subject, the admins can't
find it: click [Update details on archive.org](#update-details), which
adds it. To have shows you uploaded to Community Audio earlier moved into
the Taper's Section, or for any other question, write to
`LMA@archive.org` with your archive.org username and account email (and
the item's address, for a question about one item).

![The Upload tab set to the Taper's Section: the band's abbreviation and the link to its taping policy, the identifier and More subjects, reminders about untagged tracks and fingerprints, the four statements to confirm, and the buttons to upload with your keys or open archive.org's own uploader](images/upload-tapers-section.png)

### Your archive.org keys {#archive-keys}

TaperBench uploads as you with your archive.org **S3 keys**, a pair of
codes that work like a password for uploads only:

1. Sign in to [archive.org](https://archive.org) (make a free account if
   you have none).
2. Open [archive.org/account/s3.php](https://archive.org/account/s3.php).
3. Copy the **access key** and the **secret key** into the two boxes.

Tick **Remember them in the system keychain** and TaperBench keeps them in
your computer's own password store: the Keychain on a Mac, the Credential
Manager on Windows, or GNOME Keyring / KWallet on Linux. They are never
saved in a project or settings file, never written to the log, and only
ever sent to archive.org, over an encrypted connection. **Forget saved
keys** removes them. If someone else might have seen your secret key, make
new keys on the same archive.org page; the old ones stop working.

TaperBench 0.1.10 and earlier could leave the keys in plain text in
`profiles.toml` (in the [settings folder](settings.md#settings)). If
TaperBench finds them there, under any spelling, it removes them from the
file and says so in the log and the status line: make new keys on
archive.org then, since a plain file may have been copied or backed up.

### The band's collection {#band-collection}

Click **Find the band** to look the artist from Show info up on the LMA.
It fills in the band's **Collection** (its identifier on archive.org, such
as `GratefulDead`), the **Abbreviation** its shows use (`gd`) and the
band's [policy notes](#policy-notes). If the band has no collection, its
shows can't be uploaded to the LMA itself; if it is taper-friendly, upload
to the [Taper's Section](#tapers-section).

Only a collection named like the band (case, spaces and punctuation
aside) is filled in. When the closest collection has another name, the
note says which, and a **Use *name*: it's the same band** button takes it
if that really is the band under another name. The collection can't be
typed in: it always comes with the band's notes. Clicking it also sends
the show to the Live Music Archive; with no match, it goes to the Taper's
Section (where the Collection box is hidden).

### The band's policy notes {#policy-notes}

Each band's LMA collection quotes the band's permission and its wishes in
the **Rights** section of its page. Once **Find the band** has found the
collection, TaperBench shows these notes under it, with a link to the
page. Read them before every upload: bands add limits over time.
TaperBench reads the notes from the collection's live record on
archive.org (its search, which finds the collection, can be hours or days
behind), and reads them again just before uploading: if they changed in
the meantime, the upload stops and asks you to click **Find the band**
and read them again.

Many notes start with a **Limited Flag** line in the LMA's shorthand.
TaperBench spells each flag out above the notes, and acts on them:

| Flag | Meaning | What TaperBench does |
|---|---|---|
| `NoSBD`, `NoMatrix`, `NoAUD`, `NoFM`, `NoFOB` | no soundboards, matrixes, audience tapes, FM broadcasts or front-of-board tapes | stops the upload when the source on Show info is that kind (a matrix counts as a soundboard); when the source doesn't say, asks you to confirm it isn't. Microphones placed by the board ("front of board", "FOB", "behind the board") make an audience tape, not a soundboard, and Radio Shack microphones aren't a radio broadcast. A pre-FM tape counts as FM, and for a `NoSBD` band you confirm it isn't a soundboard, as pre-FM feeds come off the broadcast's board |
| `LimSBD`, `LimMatrix`, `LimFM` | that kind of source only in some cases | asks you to confirm the notes allow this one |
| `LimShows`, `LimDates`, `LimRange`, `LimSongs`, `LimSpecial`, `PhishPol` | some shows, dates or songs are off limits | asks you to confirm this show is allowed and not commercially released |
| `LimUp` | only some people may upload | asks you to confirm you are one of them |
| `ApproReq`, `BandCurate`, `LimProject` | the band or a project team approves uploads | asks you to confirm you have their approval |
| `NotifyReq`, `CopyReq` | tell the band about each upload, or send it a copy | asks you to confirm you will |
| `NoStudio`, `NoSides` | no studio recordings, no side projects | asks you to confirm this is neither |

When the notes mention the show's date (in any of the usual forms, such
as `1998-11-19`, `11/19/98` or `11/19/1998`), the passage is quoted and
you must confirm the show may go up: bands list their off-limits and
commercially released dates there.

![The band's policy notes on the Upload tab: the NoSBD and LimShows flags spelled out above the notes, and the confirmations they add](images/upload-policy-notes.png)

### Recordings already on archive.org {#same-show}

Once the band is looked up and the show has a date, TaperBench looks for
recordings of the same show already on archive.org: in the band's LMA
collection, or for the Taper's Section, in the Taper's Section and
anywhere in Community Audio (on its way there, or uploaded without the
`taperssection` subject) under the band's name. Each is listed with a link, its source and
its taper. The LMA keeps every source of a show, but its curators remove
copies of a recording that's already there, so when there are any you
confirm that yours isn't one of them before uploading.

### The identifier {#identifier}

Every archive.org item has an **identifier**: its name, and the end of its
web address. TaperBench suggests one in the usual LMA style:

```
gd1977-05-08.sbd.miller.flac16
│ │          │   │      └ format and bit depth
│ │          │   └ taper's last name
│ │          └ sbd, aud or matrix, from the source
│ └ date
└ band abbreviation
```

You can change it; **Suggest** puts the suggestion back. Use 5 to 100
letters, digits, `.`, `-` and `_`, starting with a letter or digit
(archive.org suggests keeping it under 80). **It can't be changed after
uploading**, and it must not be taken already: TaperBench checks that
before it starts, unless you are [finishing an earlier
upload](#finish-upload).

**More subjects** adds your own subjects (archive.org's topics) to the
item, separated by semicolons as on archive.org's form: `Team Kansasouri;
bluegrass`. They go after the subject TaperBench always sends:
`taperssection` for the Taper's Section, `Live concert` for the LMA.
TaperBench keeps them for the next show.

**Details sent with the files** shows exactly what the item's page will say.
To change something, change it on Show info.

### Before uploading {#before-uploading}

Red lines under the details say what's missing or not allowed, and yellow
ones give advice that doesn't stop the upload. **Before uploading,
confirm** lists what TaperBench can't check for you, to tick one by one:

- it's a live recording, not a commercial release or a copy of one;
- it isn't a webstream or satellite radio rip, or made from lossy files;
- when the source or lineage mentions iTunes, Apple Music or a lossy
  format that isn't a step of the chain: what it means (see
  [the checks above](#rules));
- for the LMA: you've read the band's policy notes and the show follows
  them, plus whatever the notes' flags add (above);
- for the Taper's Section: it isn't studio material, and the band's
  written taping policy allows taping and non-commercial sharing.

**Upload** works only when there are no red lines and every
box is ticked. The boxes clear after each upload and whenever you look the
band up again, so every show is confirmed on its own. Uploading publishes
the show for everyone.

### Uploading {#uploading}

With **Send to** on **archive.org**, click **Upload**. The log shows each file as it goes, and
the [progress window](getting-started.md#progress) shows the file it's
on, how much of the show is sent and left, the speed and the time left; a
show of a few gigabytes can take an hour or more on a home connection.
TaperBench reads each file for its MD5 just before sending it, and
archive.org compares the file it receives with that MD5: if a single byte
differs (a file that changed during the upload, say), it refuses the file
instead of keeping a damaged copy. If archive.org is busy it asks
TaperBench to wait, and the upload carries on by itself after a pause.
Uploads use archive.org's express queue, since you are waiting on them.

When it's done, the log gives the item's address. The page appears once
archive.org has processed the files, which takes from minutes to a few
hours. A Taper's Section upload appears in Community Audio first, and in
the Taper's Section once the LMA's admins have moved it. **Stop** halts
the upload; files already sent stay on archive.org, and you can
[finish it later](#finish-upload).

If archive.org's spam filter refuses an upload, TaperBench stops rather
than trying again: write to `info@archive.org` (or `LMA@archive.org`) and
ask them to look at your account.

### Finishing an earlier upload {#finish-upload}

When an upload stopped or failed partway, open the same show folder, keep
the same identifier, tick **Finish my earlier upload with this
identifier** and click **Upload** again. TaperBench reads
the item's files and their MD5s from archive.org and compares them with
the folder, as archive.org's own `ia upload --checksum` does:

- files already there with the same MD5 are skipped;
- missing files are sent, so this also adds a file you forgot, such as
  the FLAC fingerprints (`.ffp`);
- a file that differs on archive.org is sent again, and archive.org keeps
  the old copy in the item's history;
- files on archive.org that aren't in the folder are listed and left alone.

If archive.org is still taking in files from the first try, TaperBench
says so and links to the item's progress page: try again once that's
done. The rules and the confirmations apply to every upload, finished or
not, and archive.org only lets you add to items you uploaded yourself.
The box clears when you change the identifier.

### Fixing the details after uploading {#update-details}

Found a typo in the setlist, or a missing link in the lineage, after the
show went up? Fix it on Show info, open the Upload tab with the same
identifier and click **Update details on archive.org**. TaperBench reads
the item's details from archive.org, lists each one that differs (old →
new) in the log, and changes only those: the title, creator, date, venue,
city, source, lineage, taper, transferer, description (the setlist, or the
info file for the Taper's Section) and notes. A Taper's Section item that
lacks the subject `taperssection` also gets it added (its other subjects
are kept), so the LMA's admins move it. A detail left empty on Show info
stays as it is on archive.org.

The identifier, the collection and the media type never change from
here: moving an item between collections is for the LMA's curators. The
same checks and confirmations as an upload apply, since the details are
what the band's rules are about. If someone changed a detail on
archive.org in the meantime, archive.org refuses the update rather than
lose their change: click it again to see the new state. archive.org only
lets you change items you uploaded.

### Checking an item on archive.org {#check-item}

**Check on archive.org** compares the item named by the identifier with
the show folder, file by file and MD5 by MD5, and lists what archive.org
is doing with it: taking files in, making the MP3s and other copies, or a
task that failed. Use it a while after an upload (or any time later, for
any show you uploaded) to make sure archive.org has every file exactly as
it is on your disk. With your S3 keys entered it also shows archive.org's
tasks on the item, and the log links to the item's progress page. It also
says how often the show has been viewed or downloaded: all time, in the
last 30 days and in the last 7 (archive.org counts these once a day, so a
new item shows none at first).

- **Every file is there, matching the folder**: nothing more to do.
- **Missing or different files**: tick [Finish my earlier
  upload](#finish-upload) and upload again.
- **A task failed**: archive.org's staff usually fix these by themselves;
  if it stays failed for days, write to `info@archive.org` with the
  item's address.

## Copy to a folder, drive or cloud folder {#copy}

With **Send to** on **A folder, drive or cloud folder**, pick a folder
with **Choose…** and click **Upload**. The
show folder is copied inside it under its own name, and every copied file
is read back and checked against the original. The show's project file
(`.ttproj`) stays behind, as it does when uploading to archive.org or
making a torrent: it isn't part of the show, and it names folders on your
computer. If files with the same
names are already there, the copy stops, unless you tick **Replace files
already there**. With it unticked, a file another computer puts on a
shared drive while the copy runs is never replaced either (see
[Replace existing files](convert.md#replace-existing-files) for how, and
why it can take longer on a Mac's SMB shares).

### Dropbox, Google Drive, Box, OneDrive, iCloud Drive and Proton Drive {#cloud-folders}

The desktop apps of Dropbox, Google Drive, Box, OneDrive, iCloud Drive and
Proton Drive keep a folder on your computer in sync with your account:
anything copied in is uploaded by the app. TaperBench looks for those
folders where the apps put them and shows a button for each one it finds
(hover over a button to see its folder). Click one, then **Copy the show
folder**. Share the folder from the service's website once its app has
finished uploading.

On a Mac, every sync app of today keeps its folder in
`~/Library/CloudStorage`, so TaperBench shows a button for every folder
there, whatever the service (pCloud, MEGA, Sync.com and others too), plus
iCloud Drive. On Windows it shows every sync folder that apps have
registered with Windows (the folders File Explorer lists on its left),
again whatever the service. On both, and on Linux, it also looks in the
usual places in your home folder, such as `Dropbox` and `OneDrive`.

Each folder shows once, even when it can be reached two ways (on a Mac,
`~/OneDrive` and `~/Dropbox` are usually links to the app's folder in
`~/Library/CloudStorage`). Empty folders are left out: an app that was
installed but never signed in, such as the OneDrive that comes with
Microsoft 365, can leave one behind. When you have two accounts with the
same service, each button names its account, for example **OneDrive
(Personal)** and **OneDrive (Contoso)**.

A folder is only uploaded while its app is running and signed in. If a
button shows for a service you no longer use, its folder still holds
files from when you did; copying there uploads nothing until you open
that app again.

No button for your service? Install its desktop app and sign in, or pick
its folder with **Choose…**. TaperBench never asks for your password for
these services: their own apps do the uploading.

## Torrent {#torrent}

With **Send to** on **A .torrent**, **Upload** saves a `.torrent` of the show folder next to it, named
after it. The trackers and the **private** setting are the same as in
[Tools › Torrents](tools.md#torrents): list your tracker's announce
address (one per line), and tick **private** for private trackers.
The torrent leaves out the folder's `.ttproj` project (it holds this
computer's folder paths) and any link to a file outside the folder.

## Other services {#other-services}

**WeTransfer** closed its public interface for apps, so TaperBench can't
send to it directly. Open [wetransfer.com](https://wetransfer.com/) and drop
the show folder (or a .zip of it) on the page.
