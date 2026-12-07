# Rip a CD {#rip-a-cd}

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

![Tools › Rip a CD with a disc read: a CD-R with CD-Text names, its tracks and lengths, and the Rip button named after it](images/tools-rip-cd.png)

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

## Ripping {#ripping}

1. Click **Read disc**. TaperTools shows what is in the drive: CD-R or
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
  contents and gaps, and for each track its CRC, how well it is verified,
  and any problem spots.

The tracks are added to the Files tab. The log at the bottom of the window
shows the summary.

## Secure reading {#secure-reading}

The whole disc is read twice. Where the two reads differ, that stretch is
read again (up to 20 times; **Re-reads up to** changes it), reading
elsewhere on the disc in between so the drive can't just repeat what it
has in its memory. A sector is accepted when three reads agree. One that
never settles is kept as the most common version and listed in the log as
**suspicious** (with its time in the track); one the drive can't read at
all is left silent and listed as **unreadable**. Either way the log says
where to listen. If some of the reads elsewhere on the disc fail (on a
badly worn disc, say), the log counts them under **Reading**: the drive
may then have answered a re-read from its memory, so the sectors it lists
as corrected are less certain.

Each track's **Check** in the log says how sure the copy is:

- **verified by re-read**: every sector read the same at least twice. The
  copy is exact.
- **unverified (read once)**: **Quick (one read)** was on. It is about
  twice as fast, but nothing compared the reads. Leave it off for
  archiving.
- **NOT verified**: some sectors never read the same twice, or couldn't be
  read. Their times are listed: listen there, try another drive, a lower
  speed, or a cleaned disc.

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
straight into the next, with no gap. TaperTools reads the disc as one
continuous stretch, so the track files join back together without a
single sample added or lost, and a show split mid-song plays on without a
click.

Discs burned *track-at-once* (TAO) have a 2-second gap before every
track, and some discs have gaps of other lengths. TaperTools finds each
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

## CD-Text {#cd-text}

Many CD burners wrote the album, performer and track titles onto the disc
itself as *CD-Text*. TaperTools reads it and uses it for the folder and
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
read. TaperTools tells CD-R from CD-RW by the disc itself, and reads a
CD-RW at 4x with at least 40 re-reads. Drives made before about 1998
(without "MultiRead") often can't read CD-RW at all: TaperTools says so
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
taper rip --speed 4 --max-rereads 60    # a worn disc: slower, more re-reads
taper rip --deemphasize                 # remove pre-emphasis while ripping
taper rip --tracks 2,5-7 --burst        # some tracks, one read
taper rip -f wav --no-c2                # WAV, without C2 error pointers
```
