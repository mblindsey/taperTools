# Import from disc {#import-from-disc}

*Video: [T12. Import from disc](videos.md#t12-import)*

**Tools › Import from disc** copies shows off the data discs traders
burned for years (CD-R and CD-RW, DVD±R and ±RW, BD-R) before the discs
fail, and checks every copy against the checksum files that came with the
show. It's for discs of *files*: folders of `.shn`, `.flac`, `.ape` and
other audio files. An audio CD (one that plays in a CD player) is ripped
instead: see [Rip a CD](rip.md).

![Tools › Import from disc with a disc of two shows read and a destination folder chosen](images/tools-import-disc.png)

## Choosing the disc {#choosing-the-disc}

1. Put the disc in. Choose it in **Disc** (CD, DVD and Blu-ray data
   discs in the computer are listed; click **Look again** after inserting
   one), or click **Choose folder…** to pick it (or any folder) yourself.
2. TaperBench reads the disc and lists the shows on it, with their size.
   Untick any you don't want. "no checksum files" means the show came
   without any, so the copies can only be checked by decoding them.
3. Choose **Into folder**: each show gets its own folder there. The choice
   is remembered.
4. Click **Import**. The log shows what happened to every file, with
   problems in red.

From the command line, `taper import /Volumes/NAME --to ~/Music/Shows`
does the same (`taper import --list` shows the discs and shows first).
Right-clicking a disc or folder and choosing **Import from disc** opens
this section with it chosen ([right-click menus](right-click.md)).

## What counts as a show {#what-counts-as-a-show}

- A disc with audio files at the top is one show, named after the disc.
- Otherwise, each folder at the top with audio anywhere inside it is a
  show (a disc can hold several). Subfolders (`d1`, `d2`, `artwork`) go
  with their show.
- Anything else at the top (an info file, a folder of pictures) goes with
  the show when there's only one, or into a folder named after the disc.
- Files systems leave behind (`.DS_Store`, `._` files, `Thumbs.db`,
  `desktop.ini`, `System Volume Information`) aren't copied.

## Unreadable spots {#unreadable-spots}

Old discs fade, and scratches make spots a drive can't read. TaperBench
reads each file in large blocks; when a block fails, it reads it again
(**Retries** times), then sector by sector (2048 bytes), so everything
that can be read is saved. The log says:

| In the log | Meaning |
| --- | --- |
| **RECOVERED** | Some sectors read only on a retry. The copy is complete; the checksum check below confirms it. |
| **DAMAGED** | Some sectors never read. What could be read is saved as `NAME.damaged`, with zeros in place of the unreadable parts, and the log gives their byte positions. It never gets the file's real name, so nothing mistakes it for a good copy. |
| **FAILED** | The file couldn't be copied at all (or a folder couldn't be read). |

After 256 unreadable sectors in one file the rest of it is given up on,
since each one can keep the drive busy for several seconds. Try a damaged
disc again in another drive: drives differ a lot in what they can read.
Cleaning the disc (wipe from the centre outwards) helps too.

Files are written under a temporary name and renamed only when complete,
so stopping an import leaves no half-copied file behind. Stopping while
the copies are being checked ends the check there, and the report says
the import was stopped rather than listing a partial check.

## Checking the copies {#checking-the-copies}

With **Check against checksum files** ticked, every `.md5`, `.ffp`, `.st5`
and `.sfv` file in each show (in any subfolder) is checked, as in
[Verify checksum files](verify.md#verify-checksum-files):

| In the log | Meaning |
| --- | --- |
| **OK** | The copy matches the checksum the show came with. A FLAC checked by an `.ffp` is also decoded in full: the `.ffp` matches the fingerprint in the file's header, which a FLAC cut short on the disc keeps, so only decoding shows the audio is all there. |
| **MISMATCH** | The copy doesn't match: the file was already damaged on the disc, or is a different version. |
| **MISSING** | The checksum file lists it, but it isn't on the disc. |
| **DAMAGED** | Only a `.damaged` copy could be saved. |
| **FAILED** | The copy couldn't be checked, or a FLAC matched its `.ffp` but its audio is damaged. The copy is kept, for what can be saved from it. |
| **NOT LISTED** | An audio file no checksum file lists. It's decoded in full instead, which checks the MD5 that FLAC, WavPack and APE files store; a SHN has none, so it's only checked to play through. |

Text and picture files no checksum file lists aren't reported: most
shows don't list them.

## Names {#names}

Discs burned on old systems often have names that don't quite match the
checksum files:

- **Upper and lower case**: a list made on Windows may say
  `GD77-05-08D1T01.FLAC` for `gd77-05-08d1t01.flac`. Names are matched
  regardless of case.
- **Shortened names**: ISO 9660 discs shortened names to 8.3
  (`GD77D1~1.SHN`), and Joliet discs to 64 characters. A listed file that
  still isn't found is looked for by its checksum among the files no list
  names. When one matches, it's reported OK, and with **Restore shortened
  names** ticked it's renamed back to the name its checksum file lists.
  A FLAC shortened to `TRACK~1.FLA` has lost its `.flac`, so FLAC files
  are also recognized by their contents for an `.ffp`. When a show has
  several checksum files, a file one of them renamed back is checked by
  the others under its restored name.
- **Version numbers and odd characters**: `TRACK01.FLA;1` is copied as
  `TRACK01.FLA`, and characters your system can't have in a name (such as
  `:` on Windows) become `_`. The log lists every name changed.

## Multi-disc sets {#multi-disc-sets}

A show that spans several discs usually has the same folder name on each.
Import each disc into the same **Into folder**: the discs' files come
together in one show folder, and the checks run again each time. After the
first disc, the files on the others show as MISSING; after the last, all
should be OK.

Nothing already in a show folder is replaced. A file that's identical to
the one being copied is skipped (**SAME**), so importing a disc twice is
harmless; a different file of the same name (each disc's own info file,
say) is kept beside it as `NAME (2).txt` (**KEPT BOTH**), or `NAME (3).txt`
and so on. In the unlikely case that `NAME (2)` to `NAME (9999)` are all
taken, that one file is reported as **FAILED** and the import goes on.

## CD images {#cd-images}

Now and then people trade a CD-R as an image instead of as files:

- **An audio CD image** (`.bin` with its `.cue` sheet; an `.img` with a
  `.cue` is the same thing): click **CD image (.cue)…**, choose the cue
  sheet, and **Write the tracks**. Each track is cut exactly at the cue
  sheet's track mark, with any pregap left at the end of the track before
  (as a CD player plays it), so the tracks play gaplessly. That includes
  images with one `.bin` per track, where each file starts with its own
  pregap. Data tracks are
  skipped, and audio hidden before track 1 is kept as track 00. Some
  burning programs saved the audio with its bytes the wrong way round,
  which plays as loud static: TaperBench notices and corrects it, and says
  so in the log. A cue sheet that doesn't match its image (a track that
  starts past the end of the `.bin`, or before the track ahead of it) is
  refused, with the track named in the log, rather than written out as
  empty tracks: the image may be cut short, or the cue sheet may belong to
  another copy. A cue sheet for a WAV or FLAC file (one big file with
  track marks, as an image rip writes) isn't a CD image: it's refused
  here, and **Split** in the shntool functions (or `taper split --cue`)
  cuts it into tracks. From the command line:
  `taper import show.cue --to ~/Music/Shows -f flac`.
- **A data disc image** (`.iso`): open it with your system first
  (double-click it on macOS or Windows; on Linux, open it with Disk Image
  Mounter), then choose the disc that appears and import it as usual.

CloneCD (`.ccd`) and Nero (`.nrg`) images aren't read.

## Download a show from archive.org {#download-archive}

Plenty of older shows live on only as archive.org items, many still in
SHN or other older formats. **Tools › Download from archive.org** brings
one down as a show folder, file for file, so you can check it, convert it
or share it again:

1. Type the item's identifier (such as `gd1977-05-08.sbd.miller.flac16`)
   or paste its archive.org link.
2. **Into folder** is the folder the show folder is made in (named after
   the identifier). It's the same folder Import from disc uses.
3. Click **Download**.

Only the uploader's files are fetched: the audio, info file, checksum
files and pictures. Tick **Also the MP3s and other copies archive.org
made** for those too. Each file is written under a hidden temporary name of its own,
checked against the MD5 (and size) archive.org keeps for it, and only then
given its name. A file that arrives damaged, or whose connection goes two
minutes without a byte, is fetched again, up to three tries in all; a
large file on a slow connection takes as long as it needs. A file
archive.org no longer has, or won't give out, isn't asked for again, and
**Stop** works at once, even while archive.org has asked TaperBench to wait.
Files already in the folder with the right MD5 are kept (or, for a file
archive.org lists no MD5 for, the right size: a file only gets its name
once it has fully arrived), so a download that stopped or failed can
simply be run again. The summary line says how many files matched
archive.org's MD5, how many could be checked only by size, and how many
had nothing listed to check against. The progress bar counts only files that arrived or
were already there: a file that fails is taken out of the total. archive.org's own
bookkeeping files (`_meta.xml`, `_files.xml`, its torrent) are left
behind, and a file whose name would land outside the show folder is
refused. So is a file whose name Windows can't hold (a device name such
as `CON` or `aux.txt`, a name ending in a dot or a space, or one with
`* ? " < > |`), and a second file whose name differs from another's only
in letter case, on every computer: the show folder can then always be
copied to Windows, a Mac or an exFAT card whole. Each is listed as failed,
with the reason.

From the command line:
`taper download gd1977-05-08.sbd.miller.flac16 --to ~/Music/Shows`
(`--list` lists the files first; `--all` takes the copies too).
