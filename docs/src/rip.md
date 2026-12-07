# Rip a CD {#rip-a-cd}

**Tools › Rip a CD** copies an audio CD to files, checking that the copy is
exact. A scratched disc, or a drive that misreads now and then, can give a
copy with clicks or dropouts that nothing else would warn you about; a
*secure* rip finds and fixes those, or tells you where they are.

![Tools › Rip a CD with a drive chosen, its read offset, the disc looked up and ready to rip](images/tools-rip-cd.png)

## The drive {#drive}

Pick the drive. On Linux you need to be allowed to read it: most systems
give that to members of the `cdrom` (Debian, Ubuntu) or `optical` (Arch,
Fedora) group. On a Mac, only drives with a disc in them are listed:
insert the CD, then click **Look again**. On Windows any user can rip; no
administrator rights are needed.

## Read offset {#read-offset}

Every drive model starts reading a fixed number of samples early or late:
its *read offset*. With the right correction, rips from any drive are
identical to the sample, which is what lets AccurateRip compare them.

- If you know your drive's offset, type it in. AccurateRip keeps a
  [list of drives and their offsets](http://www.accuraterip.com/driveoffsets.htm).
- Or put a popular commercial CD in the drive (one many people will have
  ripped) and click **Find offset**. TaperTools reads two of its tracks and
  tries every possible offset against AccurateRip's checksums. A match with
  a good confidence is the drive's offset.

The offset is remembered for each drive. "not set yet" means it is still 0,
which gives correct audio shifted by a few samples: fine for listening, but
AccurateRip won't recognise the tracks.

## Ripping {#ripping}

1. Click **Look up disc** to find the CD in MusicBrainz (and GnuDB, if your
   profile has your [email for GnuDB](profiles.md#gnudb-email)), and choose
   the matching release. This is optional; without it the tracks are
   named "01 Track 01" and so on.
2. Choose the format (FLAC is the usual choice) and the folder.
3. Click **Rip**.

A new folder named after the disc ("Artist - Album") gets:

- the tracks, tagged from the lookup;
- a cue sheet, to burn an identical copy;
- an `.ffp` for FLAC tracks;
- a **log** with the drive, its offset, the disc's IDs, and for each track
  its CRC, its AccurateRip checksums and result, and any problem spots.

The tracks are added to the Files tab. The log at the bottom of the window
shows the summary.

## Secure reading {#secure-reading}

The whole disc is read twice. Where the two reads differ, that stretch is
read again, up to 20 times, reading elsewhere on the disc in between so
the drive can't just repeat what it has in its memory. A sector is
accepted when three reads agree. One that never settles is kept as the
most common version and listed in the log as **suspicious** (with its time
in the track); one the drive can't read at all is left silent and listed as
**unreadable**. Either way the log says where to listen.

**Quick (one read)** skips the second pass: about twice as fast, and still
safe when AccurateRip confirms every track.

## AccurateRip {#accuraterip}

[AccurateRip](http://www.accuraterip.com) is a database of checksums from
other people's rips. TaperTools works out each track's checksums and asks
the database for the disc (only the disc's IDs are sent):

- **accurately ripped (confidence N)**: N other rips gave the same result.
  Your copy is almost certainly perfect.
- **NOT matching**: others' rips differ. The disc may be damaged, the read
  offset wrong, or yours may be a different pressing.
- **disc not in the database**: rare or self-made discs, such as most
  traded CDRs. Rely on the secure reading then.

## Not supported yet {#limits}

Hidden audio before track 1 (noted in the log), ISRCs and index marks from
the disc's subchannel, and the drive's C2 error reports aren't used. Discs
with pre-emphasis are flagged in the log; use
[De-emphasize](tools.md#de-emphasis) on those tracks.

## From the command line {#command-line}

```sh
taper rip --list                      # the drives
taper rip --find-offset               # find and save the drive's offset
taper rip --offset 6 -d ~/Music       # rip (FLAC), saving the offset
taper rip --tracks 2,5-7 --burst      # some tracks, one read
taper rip -f wav --no-lookup --pick 2 # options: format, lookup, match
```
