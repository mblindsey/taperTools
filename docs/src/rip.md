# Rip a CD {#rip-a-cd}

*Video: [T10. Rip a CD-R](videos.md#t10-rip)*

**Tools › Rip a CD** copies a CD of live music to files, bit for bit, and
checks that the copy is exact. It is made for archiving recordings that
were stored or traded on CD-R and CD-RW: soundboard and audience tapes,
FM broadcasts, a band's own discs. It is not for copying commercial CDs,
so it doesn't look discs up in online databases; the disc's own CD-Text
names the tracks.

A worn or fading disc, or a drive that misreads now and then, can give a
copy with clicks or dropouts that nothing else would warn you about. The
same is true of a rip that wasn't gapless: a few samples of silence at
each track boundary are heard as a click, much like a sector boundary
error. A *secure*, gapless rip avoids both, or tells you exactly where the
trouble is.

![Tools › Rip a CD with a disc read and ripped: Test drive and Find from a reference rip beside the drive and offset, the whole-disc image, error recovery, overread and slow-down settings, Repair problem spots, a CD-R with CD-Text names and its tracks, and the last track's CRCs, peak level and track quality in the log](images/tools-rip-cd.png)

## The drive {#drive}

Pick the drive. On Linux you need to be allowed to read it: most systems
give that to members of the `cdrom` (Debian, Ubuntu) or `optical` (Arch,
Fedora) group. On a Mac, only drives with a disc in them are listed:
insert the CD, then click **Look again**. On Windows any user can rip; no
administrator rights are needed.

## Read offset {#read-offset}

Every drive model starts reading a fixed number of samples early or late:
its *read offset*. With the right correction, rips of the same disc from
any drive are identical to the sample, so their checksums (`.ffp`) match.

If you know your drive's offset, type it in; it is remembered for each
drive. Published lists of drive read offsets give it for most models
(search for your drive's model and "read offset"). Left at 0 ("not set"),
the audio is correct but shifted by a few samples, which you can't hear;
only checksums against other people's rips of the same disc differ.

### Find the offset from a reference rip {#find-offset}

If you can't find your drive in a list, TaperBench can work the offset
out from a *reference rip*: one track of a CD-R you have, already ripped
bit for bit with the right offset (by TaperBench on a drive whose offset
you know, or by EAC or XLD with theirs set). Put that disc in the drive,
click **Find from a reference rip…** and choose the track's file (FLAC,
WAV or any format TaperBench reads). TaperBench finds which track it is
by its length, lines the file's audio up with the disc's to the sample,
and saves the difference as the drive's offset.

The track must be whole, as ripped (gaps at the end of the track before
them, the usual way), and not a pressed commercial CD: TaperBench doesn't
look discs up in any database, so any disc you have both in the drive and
as a correct rip will do. If the track is silence or repeats itself, pick
another.

## Test the drive {#drive-test}

**Test drive** checks the drive with any audio CD in it, in about a
minute, and lists in the log below:

- **C2 error pointers**: whether the drive returns them (see
  [C2 error pointers](#c2-error-pointers)).
- **Accurate stream**: whether every read of a spot starts at the same
  sample. Almost all drives made since about 2000 do. One that doesn't
  makes the two reads of a secure rip disagree often, so rips are slow
  and need many re-reads: use another drive if you can.
- **Caches audio**: whether the drive keeps audio it has read in its
  memory and answers a re-read from there. Secure reading always reads
  elsewhere on the disc before a re-read, so a caching drive is still
  checked properly; this tells you why re-reads take longer.
- **Overread**: whether the drive can read into the lead-out (see
  [Overread](#overread)).

The rip log says whether the drive read with accurate stream for that
rip, too.

## Ripping {#ripping}

1. Click **Read disc**. TaperBench shows what is in the drive: CD-R or
   CD-RW, its CD-Text names, the tracks and their lengths, any hidden
   audio before track 1, and tracks with pre-emphasis.
2. Choose the format (FLAC is the usual choice) and the folder.
3. Click **Rip**.

A new folder named after the disc ("Performer - Album" from its CD-Text,
or "Audio CD" and the disc's ID) gets:

- the tracks, tagged from the CD-Text (title, performer, album, track
  numbers), so the [info file](info-file.md) starts with them;
- a **cue sheet** that describes the disc exactly, gaps and flags
  included, to burn an identical copy;
- an `.ffp` for FLAC tracks;
- a **log** with the drive, its offset and speed, the disc's table of
  contents and gaps, and for each track its test and copy CRCs, its peak
  level and [track quality](#track-quality), how well it is verified, and
  any problem spots. It ends with a [checksum](#log-checksum) of its own
  text.

With **Whole disc as one file** ticked, the disc is ripped to a single
file instead (see [One file for the whole disc](#disc-image)).

The tracks are added to the Files tab. The log at the bottom of the window
shows the summary.

## Secure reading {#secure-reading}

The whole disc is read twice. Where the two reads differ, that stretch is
read again (up to 20 times; **Re-reads up to** changes it), reading
elsewhere on the disc in between so the drive can't just repeat what it
has in its memory. A sector is accepted when three reads agree (more at a
higher [error recovery](#error-recovery) level). One that
never settles is kept as the most common version and listed in the log as
**suspicious** (with its time in the track); one the drive can't read at
all is left silent and listed as **unreadable**. Either way the log says
where to listen. If some of the reads elsewhere on the disc fail (on a
badly worn disc, say), the log counts them under **Reading**: the drive
may then have answered a re-read from its memory, so the sectors it lists
as corrected are less certain.

Each track has two CRCs in the log, as in EAC's logs: the **Test CRC** of
the first pass, and the **Copy CRC** of the audio kept. They differ only
where re-reading corrected sectors of the first pass, and the log says so.
A quick (one read) rip has only a copy CRC.

Each track's **Check** in the log says how sure the copy is:

- **verified by re-read**: every sector read the same at least twice. The
  copy is exact.
- **unverified (read once)**: **Quick (one read)** was on. It is about
  twice as fast, but nothing compared the reads. Leave it off for
  archiving.
- **NOT verified**: some sectors never read the same twice, or couldn't be
  read. Their times are listed: listen there, try another drive, a lower
  speed, or a cleaned disc.

### Peak level and track quality {#track-quality}

Each track's **Peak level** is its loudest sample, in percent of full
scale, as EAC gives it. It isn't a measure of quality, but a transfer
that peaks far lower than the others on a disc, or one channel that is
silent, shows here.

**Track quality** says how hard the track was to read: the reads a
perfect disc needs (two of every sector) as a percentage of the reads
made, as EAC counts it. 100.0 % means no sector had to be read again. A
lower figure on a track that is still verified means re-reading settled
it: the copy is exact, but the disc is wearing there, so it is a good
time to archive it. A quick (one read) rip has no track quality.

## Error recovery {#error-recovery}

**Error recovery** sets how hard TaperBench works on a sector whose reads
disagree, like EAC's error recovery quality:

| Level | Identical reads needed | Re-reads up to |
| --- | --- | --- |
| Normal | 3 | 20 |
| High | 5 | 40 |
| Highest | 8 | 82 |

The version accepted must also lead every other version by two reads.
Sectors whose first two reads agree are accepted at any level, so on a
good disc every level takes the same time. Use **High** or **Highest** for
a worn or fading CD-R whose log shows corrected or suspicious sectors.
Choosing a level sets **Re-reads up to**, which you can still change.

## Slowing down on errors {#slowing-down}

A worn or fading spot often reads well at a lower speed. With **Slow down
on errors** on (the default), when a stretch keeps reading differently
TaperBench lowers the drive's speed, a step at a time (16x, 8x, 4x, 2x,
1x) every few re-reads, until it settles, like EAC's speed reduction. It
goes back to the rip's own speed 30 seconds of audio later, so one bad
spot doesn't slow the whole disc. The log says where it slowed down. Turn
it off (`--no-slow-down`) for a drive that misbehaves when its speed
changes.

## C2 error pointers {#c2-error-pointers}

Most drives can say which bytes they couldn't correct after the disc's
own error correction: *C2 error pointers*. They are an early sign of a
CD-R whose dye is fading. With **Use C2 error pointers** on (the default),
a sector the drive flags is read again even when two reads agree, and
flagged copies don't count as votes. The log says whether the drive had
them, and lists flagged spots per track. A few drives flag sectors that
are fine; for those, turn it off (`--no-c2`).

## Gaps and hidden tracks {#gaps-and-hidden-tracks}

Most traded CD-Rs were burned *disc-at-once* (DAO): one track runs
straight into the next, with no gap. TaperBench reads the disc as one
continuous stretch, so the track files join back together without a
single sample added or lost, and a show split mid-song plays on without a
click.

Discs burned *track-at-once* (TAO) have a 2-second gap before every
track, and some discs have gaps of other lengths. TaperBench finds each
track's gap (its *pregap*, index 00) from the disc's subchannel. The
audio of a gap stays at the end of the track before it, as on the disc,
and the cue sheet records where each gap starts (`INDEX 00`), so burning
the cue sheet gives back the same disc. The log's **Gaps** line says what
kind of disc it is: gapless (DAO), 2 seconds before every track (TAO), or
as listed in the table of contents.

Audio before track 1 that a player only reaches by rewinding (a *hidden
track*) is ripped as track 00, "Hidden track", and the cue sheet puts it
back in front of track 1. Some drives can't read it; the log says so. If
it is all silence, no file is made and the cue sheet keeps the gap
(`PREGAP`).

## One file for the whole disc {#disc-image}

Tick **Whole disc as one file (image + cue)** (`--image`) to rip the disc
to one file, with a cue sheet that marks where each track starts in it,
like EAC's "Copy Image and Create CUE Sheet". Gaps, hidden audio before
track 1, flags and CD-Text are in the cue sheet. It's a faithful archive
of a disc as a whole: [Burn a CD](burn.md) burns the cue sheet back to an
identical disc, and **Split** in the shntool functions (or `taper split
--cue`) cuts the file into tracks.

The log still checks every track on its own: its CRCs, peak level,
quality and any problem spots, and says where each track starts in the
image. An image is always of the whole disc, so it can't be combined with
choosing tracks.

## Repairing problem spots {#repair}

When some sectors never read the same twice (**suspicious**) or couldn't
be read at all (**unreadable**, left silent), try first to get a clean
copy: clean the disc, rip at a lower speed or a higher error recovery,
or use another drive. If nothing reads them, **Repair problem spots…**
fills each one in from the audio around it, the way Audacity's Repair
effect does (see [Repair clicks](tools.md#repair-clicks)). After a rip
with problems it repairs that rip; otherwise it asks for a rip log.

The repaired tracks go into a **Repaired** folder beside the rip, with
an `.ffp` for FLAC; the rip itself stays as the disc gave it. Only the
listed sectors change. The files a log names must be in the log's own
folder: a log naming any other file (`../`, say) is refused, so a log
from someone else can't make it read or write elsewhere. A run of problem sectors longer than 53 ms (4
sectors) is too long to fill in well and is left as it is: the log says
which. Listen to every repaired spot. When trading a repaired copy, say
so in the info file.

```sh
taper repair --log "The Example Band - 1987-11-20 The Old Hall.log"
```

## Overread {#overread}

With a positive read offset (most drives), the offset correction needs a
few samples from past the disc's last sector, in the *lead-out*. With a
negative offset it needs a few from before the first sector, in the
*lead-in*. Drives that can read into the lead-out (**Overread into
lead-out**, on by default) give those samples; on other drives, and always
at the lead-in, they are left silent. That is usually silence anyway, and
at most a few hundredths of a second. The log's **Disc edges** line says
what happened. On a CD-Extra disc, a data session follows the audio
instead of a lead-out, so it isn't read.

## The log's checksum {#log-checksum}

Each rip log ends with a line `Log checksum (SHA-256): …`, a checksum of
the log's text. **Check a rip log…** (or `taper rip --check-log FILE`)
says whether a log is unchanged since TaperBench wrote it, so a log that
was edited, or damaged in copying, shows. Line ends changed between
Windows and other systems don't count as changes. The checksum can't
prove who wrote a log, since anyone can compute it; like EAC's, it guards
against edits that aren't owned up to.

## CD-Text {#cd-text}

Many CD burners wrote the album, performer and track titles onto the disc
itself as *CD-Text*. TaperBench reads it and uses it for the folder and
file names and the tags. Without CD-Text the tracks are named "01 Track
01" and so on; name them afterwards with [Edit tags](tags.md) or a
[setlist](show-info.md).

## Pre-emphasis {#pre-emphasis}

A few CDs (and DAT transfers) were mastered with *pre-emphasis*, a treble
boost that CD players undo on playback when the disc's flag says so. Read
disc and the log name the tracks that have it.

- Left as is (the default), the tracks are kept exactly as on the disc,
  and the cue sheet flags them (`FLAGS PRE`): the faithful archive.
  Software that doesn't honour the flag plays them too bright.
- With **Remove it (de-emphasize)** ticked (`--deemphasize`), the boost is
  removed while ripping, so the files sound right anywhere. The log still
  gives each track's CRC as read from the disc.

You can also de-emphasize later with [De-emphasize](tools.md#de-emphasis).

## CD-RW and worn discs {#cd-rw-and-worn-discs}

A CD-RW reflects about a third as much light as a CD-R, so it is harder to
read. TaperBench tells CD-R from CD-RW by the disc itself, and reads a
CD-RW at 4x with at least 40 re-reads. Drives made before about 1998
(without "MultiRead") often can't read CD-RW at all: TaperBench says so
instead of reading garbage. Try another drive.

**Speed** sets the read speed for any disc. A slower speed often helps a
worn, scratched or fading CD-R too. After the rip the drive is set back
to full speed.

Data discs of shows (CD-Rs, recordable DVDs and Blu-ray discs holding
`.shn` or `.flac` files rather than audio tracks) aren't ripped: copy them
off with [Import from disc](import.md), which retries unreadable spots and
checks the copies against the show's checksum files.

## From the command line {#command-line}

```sh
taper rip --list                        # the drives
taper rip --offset 6 -d ~/Music         # rip (FLAC), saving the drive's offset
taper rip --find-offset "01 Intro.flac" # find and save the offset from a reference rip
taper rip --test-drive                  # C2, accurate stream, cache, overread
taper rip --speed 4 --recovery highest  # a worn disc: slower, more reads must agree
taper rip --check-log "Show.log"        # is a rip log unchanged?
taper rip --deemphasize                 # remove pre-emphasis while ripping
taper rip --tracks 2,5-7 --burst        # some tracks, one read
taper rip --image                       # the whole disc as one FLAC and a cue sheet
taper rip --no-slow-down                # never lower the speed on errors
taper repair --log "Show.log"           # fill in the problem spots, into Repaired/
taper rip -f wav --no-c2                # WAV, without C2 error pointers
```
