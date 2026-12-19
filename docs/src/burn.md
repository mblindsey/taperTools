# Burn a CD {#burn-a-cd}

*Video: [T11. Burn a CD](videos.md#t11-burn)*

**Tools › Burn a CD** writes a show to an audio CD exactly as its cue
sheet lays it out, then reads the disc back and checks every track
against the show. It is the other half of [Rip a CD](rip.md): a disc
burned here and ripped again gives back the same audio, to the sample.

Most burning programs write each track on its own and put two seconds of
silence between tracks, which breaks a show's flow, or write the tracks
in a way that leaves a click where a track doesn't end on a CD sector.
TaperBench writes the whole disc in one pass (*disc-at-once*, as EAC
does), so the audio runs on from track to track with nothing added.

![Tools › Burn a CD with the Files tab's five files chosen: their tracks, the write offset, speed and blanking, Check the disc after burning, Write CD-Text and Test write, and the end of the burn log with the check's result](images/tools-burn-cd.png)

## The burner {#burner}

Pick the CD writer and put a blank CD-R in it (or a CD-RW: see below).
On Linux you need the same access as for ripping: membership of the
`cdrom` (Debian, Ubuntu) or `optical` (Arch, Fedora) group. On a Mac and
on Windows any user can burn.

TaperBench burns with each system's own disc writing: on Linux through
libburn (the library behind cdrskin and xorriso, built into TaperBench),
on macOS through Disc Recording (what the Finder and Music use) and on
Windows through IMAPI2 (what Explorer uses). See
[Windows](#windows) for what IMAPI2 can't do.

## What to burn {#what-to-burn}

Click **Cue sheet or files…** and choose either:

- **A cue sheet** (`.cue`): the disc is laid out as it says. If the files
  it names aren't there, TaperBench looks for files of the same name in
  other formats, so a cue sheet made for WAVs works with the FLACs made
  from them. Everything a cue sheet can say is burned:
  - **gaps** (`INDEX 00`): the audio in them is kept, and a player counts
    down through them as on the original disc;
  - **hidden audio before track 1** (`INDEX 00` before `INDEX 01` in track
    1), which a player only reaches by rewinding from track 1;
  - **`PREGAP` and `POSTGAP`**: silence added before or after a track;
  - **index points** 02 and up;
  - **flags**: `PRE` (pre-emphasis) and `DCP` (digital copy permitted);
  - **CD-Text**: the disc's and each track's `TITLE` and `PERFORMER`.
- **Audio files**, one track each in the order you chose them, or click
  **The Files tab's files** to burn the [Files](files.md) tab's ticked
  lossless files (or all of them) in their order there. Their tags give
  the CD-Text: album, artist and titles.

The audio must be CD quality: 16-bit, 44.1 kHz stereo. Convert a 24-bit
or 48 kHz show first (in [Render](render.md) or [Convert](convert.md)).

The disc's layout is shown before you burn: each track's start, length,
gap and flags. A CD holds at most 99 tracks of at least 4 seconds each
(counted both with and without the gap after a track), and 79:57 on an 80-minute CD-R (as much as the disc itself says it
takes); TaperBench says what's wrong before it starts.

### Tracks that don't end on a sector boundary {#sector-boundaries}

A CD is made of sectors of 1/75 second, and a track can only start at the
start of one. Files that weren't cut on sector boundaries (an *SBE*: see
[Fix SBEs](fix-sbes.md)) are still burned without a gap or a click: the
audio is written as one stream, and each track mark is placed at the
start of the sector its first sample falls in, a fraction of a second
early. The layout and log say which tracks moved. Silence fills out the
last sector of the disc.

## Write offset {#write-offset}

Every burner model writes its audio a fixed number of samples early or
late: its *write offset*. As with the read offset when ripping, it's
inaudible, but corrected, a burned disc rips back identical to the show,
so its checksums match.

You don't have to look it up. Set the drive's read offset first (in
[Rip a CD](rip.md#read-offset)), then burn a disc with checking on: if
the burned audio is shifted, the check says by how much and suggests the
write offset. Click **Use it** (or add `--write-offset N` on the command
line) and later burns come out exact. It's remembered for each burner.
Without the read offset, the check still says the audio is shifted, but
suggests no write offset: the shift could be the read offset.

## Burning {#burning}

Choose the **speed** (Auto lets the drive pick; older drives and cheap
discs often burn better slower), then click **Burn**. Buffer underrun
protection is always on. The [progress window](getting-started.md#progress)
shows the step, how much of the show is written, the speed (*16.0× speed*)
and the time left. While the laser is writing or blanking, **Stop** asks
first: a CD-R stopped mid-burn can't be used again.

**Test write (laser off)** goes through the whole burn without writing
anything: a check that the drive, disc and speed work, without using up a
CD-R. Not every drive can do it, and Windows can't.

### CD-RW {#cd-rw}

A CD-RW that has been written must be blanked first: choose **Blank
quickly first** (only its table of contents, a minute or two) or **Blank
fully first** (all of it, as long as a burn) under **Used CD-RW**. A show
too long for the disc is refused before the disc is blanked. A CD-R
can only be written once: use a blank one.

## Checking the disc {#checking-the-disc}

With **Check the disc after burning** on (the default), TaperBench reads
the new disc back securely, as [Rip a CD](rip.md#secure-reading) does
(every sector twice, re-read where the reads differ), and compares:

- the disc's table of contents with the planned layout: every track
  where it should be;
- each track's CRC (and the hidden audio's) with the show's.

The log lists each track's CRC on both sides and ends with
"Verified: the disc holds the show bit for bit", or says what differs. If
the whole disc is shifted by a few samples, it says so and gives the
burner's write offset (see above). A few samples at the very start and
end of the disc may not be comparable when the read or write offset moves
them outside what the drive can read; the log says how many.

Like a rip log, the burn log ends with a checksum of its text, so an
edited log shows: check it with **Check a rip log…** in Rip a CD, or
`taper rip --check-log`.

## CD-Text {#cd-text}

**Write CD-Text** writes the names (album, performer and track titles)
onto the disc, where players and rippers that read CD-Text show them.
They come from the cue sheet's `TITLE` and `PERFORMER` lines, or from the
files' tags. CD-Text holds Latin characters (ISO 8859-1): others are
written as `?`.

## Windows {#windows}

Windows' own disc writing (IMAPI2) burns disc-at-once with the audio
exactly where it belongs, hidden audio before track 1, index points and
flags, but it can't:

- **mark gaps** as index 00: a gap's audio is written at the end of the
  track before it instead. Every track still starts where the cue sheet
  says and the audio is the same (the check passes), but a player shows
  the gap as the end of the previous track rather than counting down;
- **write CD-Text**;
- **test write**.

The burn log notes the gaps. Burning on Windows also needs room for a
copy of the disc's audio in your temporary folder while it burns (up to
800 MB).

## From the command line {#command-line}

```sh
taper burn --list                           # the burners
taper burn show.cue                         # burn as the cue sheet says, then check
taper burn --dry-run show.cue               # show the layout, burn nothing
taper burn d1t*.flac                        # files in order, one track each
taper burn --write-offset 6 show.cue        # with the burner's write offset (saved)
taper burn --blank show.cue                 # blank a used CD-RW (quickly) first
taper burn --simulate --speed 8 show.cue    # test write at 8x, laser off
taper burn --no-cd-text --no-verify show.cue
taper burn --log burn.log show.cue          # also save the log
```
