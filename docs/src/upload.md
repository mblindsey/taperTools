# Upload {#upload-tab}

Upload comes after Render: once [Render](render.md) has written the finished show
folder, this tab shares it. You can:

- **upload it to archive.org**, to the Live Music Archive or, for
  taper-friendly bands without an LMA collection, its Taper's Section,
  with the show's details from [Show info](show-info.md);
- **copy it to another folder**: a NAS, a USB drive, or the folder that
  Dropbox, Google Drive, Box or OneDrive keeps in sync, so that service's
  app uploads it for you;
- **make a .torrent** of it for a tracker such as etree's.

Nothing on this tab changes the show folder: it's only read.

## The show folder {#show-folder}

The tab starts with the folder Render wrote the tracks to. To share another
one (a show you rendered last week, say), click **Choose…**; **Use the folder
Render made** goes back.

Under the folder's name you'll see how many files it holds, their size and
the show's running time. If you add or remove files afterwards, click
**Check folder again**.

## archive.org: Live Music Archive or Taper's Section {#live-music-archive}

The [Live Music Archive](https://archive.org/details/etree) (LMA) keeps
live recordings of bands that allow taping and trading, free for anyone to
stream and download. Uploading makes a new archive.org *item*: a page for
the show, holding your files and its details (band, date, venue, city,
source, lineage, taper, setlist and notes). archive.org then makes MP3 and
Ogg copies for streaming by itself.

The LMA's rules, in short:

- **The band must allow it.** Only bands that have given the archive
  permission have an LMA collection, and some limit what may go up (no
  soundboards, say). Check the band's notes on its LMA page first.
- **Lossless only.** FLAC, WAV, AIFF or SHN, made from lossless masters.
  Don't put MP3s in the folder: TaperTools refuses to upload a folder that
  has them, or Apple Lossless (`.m4a`) files, which the LMA doesn't take.
  No stream rips or commercial releases.
- **FLAC keeps your track titles.** archive.org's MP3 and Ogg copies take
  their track titles and other tags from your FLAC files, but not from WAV
  files, so a WAV upload's copies come out untagged. A folder with
  WAV files gets a reminder to convert them to FLAC in
  [Convert](convert.md) first; it doesn't stop the upload.
- **Venue, source and the setlist are required.** Write "unknown" for a
  venue or source you don't know.

**Upload to** picks where the show goes: **Live Music Archive** (the
band's own collection) or **Taper's Section** (below). Everything else on
this section works the same for both.

![The Upload tab's archive.org section set to the Live Music Archive: keys, the band's collection, the identifier and the details sent with the files](images/upload-lma.png)

### The Taper's Section {#tapers-section}

The [Taper's Section](https://archive.org/details/taperssection) is the
LMA's general collection for **taper-friendly bands that have no LMA
collection of their own**. It has no per-band collections. Following the
archive's own instructions ("Uploading to Taper's Section", at
[archive.org/details/lmaupload](https://archive.org/details/lmaupload)),
TaperTools uploads the show to **Community Audio** with the subject
`taperssection`, the band as creator, the show date as date, the title
"*Band* Live at *Venue* on *date*", and the show's info file as the
description. The LMA's admins look for `taperssection` uploads once or
twice a week and move them into the Taper's Section, so the item shows up
in Community Audio first.

Its rules, and what TaperTools checks before uploading:

- **The band must not have an LMA collection.** Click **Find the band**:
  if the band has one, upload to the Live Music Archive instead. A band the
  archive hasn't heard of is fine, as long as it allows taping and sharing.
- **FLAC (preferred), WAV or AIFF only.** Lossy files are refused, and so
  are SHN, APE, WavPack, TTA and Apple Lossless: convert them to FLAC first in
  [Convert](convert.md).
- **An info file.** The folder must hold the info `.txt` that
  [Render](render.md) writes; it becomes the item's description.
- **FLAC fingerprints if possible.** A folder of FLACs with no `.ffp`
  gets a reminder, which doesn't stop the upload.
- **WAV gets the same reminder as on the LMA:** its MP3 copies have no
  track titles, so FLAC is the better choice.

The identifier (the end of the item's address) is checked and suggested as
for the LMA. As there, it can't be changed after uploading, but the title
can be, from your item's page on archive.org.

![The Upload tab set to the Taper's Section: the identifier and the details sent with the files, going to Community Audio with the subject taperssection](images/upload-tapers-section.png)

### Your archive.org keys {#archive-keys}

TaperTools uploads as you with your archive.org **S3 keys**, a pair of
codes that work like a password for uploads only:

1. Sign in to [archive.org](https://archive.org) (make a free account if
   you have none).
2. Open [archive.org/account/s3.php](https://archive.org/account/s3.php).
3. Copy the **access key** and the **secret key** into the two boxes.

Tick **Remember them in the system keychain** and TaperTools keeps them in
your computer's own password store: the Keychain on a Mac, the Credential
Manager on Windows, or GNOME Keyring / KWallet on Linux. They are never
saved in a project or settings file, never written to the log, and only
ever sent to archive.org, over an encrypted connection. **Forget saved
keys** removes them. If someone else might have seen your secret key, make
new keys on the same archive.org page; the old ones stop working.

### The band's collection {#band-collection}

Click **Find the band** to look the artist from Show info up on the LMA.
It fills in the band's **Collection** (its identifier on archive.org, such
as `GratefulDead`) and the **Abbreviation** its shows use (`gd`). If the
band has no collection, its shows can't be uploaded to the LMA itself; if
it is taper-friendly, upload to the [Taper's Section](#tapers-section).
For a Taper's Section upload, the same button checks that the band has
**no** collection (the Collection box is hidden then), and only a
collection named exactly like the band counts.

### The identifier {#identifier}

Every archive.org item has an **identifier**: its name, and the end of its
web address. TaperTools suggests one in the usual LMA style:

```
gd1977-05-08.sbd.miller.flac16
│ │          │   │      └ format and bit depth
│ │          │   └ taper's last name
│ │          └ sbd, aud or matrix, from the source
│ └ date
└ band abbreviation
```

You can change it; **Suggest** puts the suggestion back. Use letters,
digits, `.`, `-` and `_` only. **It can't be changed after uploading**, and
it must not be taken already: TaperTools checks that before it starts.

**Details sent with the files** shows exactly what the item's page will say.
To change something, change it on Show info.

### Before uploading {#before-uploading}

Red lines under the details say what's missing, and yellow ones give
advice that doesn't stop the upload. When there are no red lines, tick the
box to confirm the band allows it (for the Taper's Section: allows taping
and sharing) and the files are lossless and yours to share. Uploading
publishes the show for everyone.

### Uploading {#uploading}

Click **Upload to archive.org**. The log shows each file as it goes; a
show of a few gigabytes can take an hour or more on a home connection. If
archive.org is busy it asks TaperTools to wait, and the upload carries on
by itself after a pause.

When it's done, the log gives the item's address. The page appears once
archive.org has processed the files, which takes from minutes to a few
hours. A Taper's Section upload appears in Community Audio first, and in
the Taper's Section once the LMA's admins have moved it. **Stop** halts the upload; files already sent stay on archive.org.
To finish later, upload again with the same identifier from your own
archive.org account page, or ask the LMA (`LMA@archive.org`) for help.

## Copy to a folder, drive or cloud folder {#copy}

Pick a folder with **Choose…** and click **Copy the show folder**. The
show folder is copied inside it under its own name, and every copied file
is read back and checked against the original. If files with the same
names are already there, the copy stops, unless you tick **Replace files
already there**.

### Dropbox, Google Drive, Box and OneDrive {#cloud-folders}

The desktop apps of Dropbox, Google Drive, Box, OneDrive and iCloud Drive
keep a folder on your computer in sync with your account: anything copied
in is uploaded by the app. TaperTools looks for those folders where the
apps put them and shows a button for each one it finds. Click one, then
**Copy the show folder**. Share the folder from the service's website once
its app has finished uploading.

No button for your service? Install its desktop app and sign in, or pick
its folder with **Choose…**. TaperTools never asks for your password for
these services: their own apps do the uploading.

## Torrent {#torrent}

**Make .torrent** saves a `.torrent` of the show folder next to it, named
after it. The trackers and the **private** setting are the same as in
[Tools › Torrents](tools.md#torrents): list your tracker's announce
address (one per line), and tick **private** for private trackers.
The torrent leaves out the folder's `.ttproj` project (it holds this
computer's folder paths) and any link to a file outside the folder.

## Other services {#other-services}

**WeTransfer** closed its public interface for apps, so TaperTools can't
send to it directly. Open [wetransfer.com](https://wetransfer.com/) and drop
the show folder (or a .zip of it) on the page.
