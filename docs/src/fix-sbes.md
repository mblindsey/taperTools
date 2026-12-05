# Fix SBEs {#fix-sbes-tab}

## What's an SBE? {#what-is-an-sbe}

Audio CDs store sound in sectors of exactly 1/75 of a second (588 samples,
or 2,352 bytes). When a set of tracks that play back to back is burned to
CD, each track has to end exactly on a sector boundary. If it doesn't, the
burner pads the end with a sliver of silence, and you hear a tiny gap or
click between songs. A track that doesn't end on a boundary has a **sector
boundary error**, or SBE.

SBEs only matter for CD-quality audio (44.1 kHz, 16-bit, stereo). The
[Files](files.md#problems) tab marks affected files with **SBE**. Trading
groups usually ask for shows to be SBE-free.

## How fixing works {#how-fixing-works}

TaperTools joins the files in the order of the Files tab, as if they were
one continuous recording, then cuts them again with every break moved to the
nearest sector boundary. A few milliseconds of sound move from the end of
one track to the start of the next (or back), so nothing is lost and the
show plays exactly as before. The last track is padded with silence to fill
its final sector. This is the same as `shntool fix`, and the output is
byte-for-byte identical to it.

**Make sure the files are in the right order on the Files tab first.**

## Move breaks {#move-breaks}

- **backward** (the default): move each break earlier, to the boundary
  before it. This is shntool's default, and the right choice for almost
  everyone.
- **forward**: move each break later, to the next boundary.
- **nearest**: move each break to whichever boundary is closer.

## Checking {#checking}

**Check** lists each file as **OK** or **SBE**, and how many need fixing,
without changing anything.

## Fixing {#fixing}

Choose an **Output folder** first; it's required so your originals are never
overwritten. Then press **Fix**. Files that needed fixing are written to the
output folder (as **FIXED** in the log); files that didn't are reported as
unchanged. The fixed files use the [Convert](convert.md) tab's format, or
FLAC if that's set to a lossy format.

To avoid SBEs in the first place when splitting a recording, turn on
[Snap to CD frames](editor.md#snap-to-cd-frames) in the Editor.
