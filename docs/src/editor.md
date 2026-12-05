# Editor: splitting a recording {#editor-tab}

If your recorder made one long file for the whole show (or one per set), the
Editor tab is where you cut it into tracks, one per song. It shows the
waveform (a picture of the sound: tall where it's loud, flat where it's
quiet), lets you listen, and lets you mark where each track starts.

## Opening a recording {#opening-a-recording}

Pick a file from the drop-down list (it shows the files on the
[Files](files.md) tab), or press **Open…** to open any audio file. The line
next to it shows the sample rate, bit depth, channels and length. Long files
take a moment to read; a small progress bar shows how far along it is.

## Playback {#playback}

- **Play / Pause** (Space bar) plays from the playhead.
- **Stop** stops and jumps back to where you started playing.
- **Start** (Home key) goes back to the beginning. End jumps to the end.
- Click in the waveform to move the playhead; the Left and Right arrow keys
  nudge it.

The small strip above the waveform is an overview of the whole file; click
it to jump anywhere.

## Zooming {#zooming}

**Zoom in** (+ key, or scroll the mouse wheel) shows less time across the
window so you can find the exact gap between songs. **Zoom out** (- key)
shows more, and **Fit** shows the whole file.

## Levels and clipping {#levels-and-clipping}

### Meters {#meters}

Under the transport buttons, two peak meters (left and right) show the level
of what you're hearing, after the [Process](process.md) tab's gain and EQ.
Like a recorder's meters, they jump up at once and fall back slowly. The
number beside each is the loudest peak so far, in
[dBFS](glossary.md#decibel): 0 is the digital maximum ("full scale"), so a
healthy live recording peaks somewhere around -6 to -12.

### CLIP lights {#clip-lights}

**CLIP** lights when the sound hits the maximum: three or more samples in a
row at full scale, or any sample over it (extra gain or EQ on the Process tab
can push the sound past full scale; playing at a different sample rate can too). A
single sample at full scale is usually harmless; three in a row means the
waveform was flattened, which sounds like a crackle or distortion (see
[clipping](glossary.md#clipping)). The light stays on until you click it, so
you won't miss a clip while looking away.

### Finding clips in a file {#finding-clips}

When it opens a file, the Editor checks all of it for clipping. Clips show as
red bands on the waveform and red ticks on the overview strip above it, and
a summary says how many there are. Hover over the summary for each channel's
peak and true peak.

**Previous clip** and **Next clip** (Shift+C and C) move the playhead from
one clip to the next so you can listen to each one. A clip in the crowd noise
may not matter; one in the middle of a quiet song might be worth lowering the
level for, or noting in the info file. Turning the level down afterwards
doesn't remove distortion that was recorded, but it stops new clipping when
you add gain or convert to MP3. The **True-peak ceiling** on the
[Process](process.md#true-peak-ceiling) tab helps with that.

On the command line, `taper clips FILES` gives the same report.

## Adding and moving splits {#splits}

A *split* marks where a new track begins. The first track always starts at
the beginning of the file.

- **Add split** (M key) puts a split at the playhead. This works while
  playing, so you can tap M as each song starts and tidy up afterwards.
- Double-click the waveform to add a split there.
- Drag a split to move it.
- Select a split (click it, or its number in the track list) and press
  **Delete split** (Delete key) to remove it.
- **Hear split** (P key) plays from three seconds before the selected
  split, so you can check it lands in the right place.

Good places to split are just before the first note of a song, or in the
middle of the applause or tuning between songs.

## Undo {#undo}

**Undo** (Cmd+Z on a Mac, Ctrl+Z elsewhere) takes back the last change to
the splits: adding, deleting, moving, nudging or importing them, or a
**Find gaps** run. **Redo** (Shift+Cmd+Z / Shift+Ctrl+Z) puts it back.
Typing in the title boxes has its own undo while the box is selected.

## Finding gaps {#finding-gaps}

**Find gaps** adds a split in the middle of every quiet stretch between
songs. A stretch counts as a gap when it stays quieter than the level you
set (in dBFS; 0 is the loudest possible, -40 is quiet) for at least the time
you set.

- No gaps found? Raise the level (try -35 or -30) or shorten the time.
- Splits landing inside quiet songs? Lower the level or lengthen the time.

This works best on soundboard and studio recordings. Audience recordings
rarely go quiet between songs, because the crowd keeps going, so expect to
place those splits by hand. Undo takes back a whole Find gaps run.

## Snap to CD frames {#snap-to-cd-frames}

Audio CDs are divided into frames of 1/75 of a second. If a track break
falls in the middle of one, the tracks have a
[sector boundary error](glossary.md#sbe) and won't burn back to back
without a tiny glitch. With **Snap to CD frames** on, splits always land on
a frame boundary. Leave it on for CD-quality (44.1 kHz, 16-bit) recordings.
It does no harm on others.

## Hear Process settings {#hear-process-settings}

With **Hear Process tab settings** on, playback goes through the
[Process](process.md) tab's channel choice, track mixer (mute, solo, pan,
gain, EQ), stereo width, EQ and extra gain, so you can hear your changes
before writing anything. Fades, loudness normalization and plugins are
applied only when the files are written, not while playing.

## Recenter stereo {#recenter}

Audience recordings often lean to one side: one mic was closer to the PA,
one channel's level was set hotter, or you were standing off to the side.
**Recenter stereo** fixes this automatically. It keeps listening to the
recording and evens out the two sides, so it also fixes a lean that comes
and goes, such as a soloist who moves across the stage.

It is separate from the [track mixer](process.md#track-mixer)'s pan. Pan
puts each track where you choose; recentering then moves the whole picture
back to the middle. Turn it on and off at any time to compare.

When it's on:

- you hear it as you play here, whether or not **Hear Process tab settings**
  is ticked;
- files written on the [Process](process.md) tab are recentered too (its
  **Recenter stereo** box is the same switch);
- **Split into N tracks** still copies the audio exactly as recorded. To
  get recentered tracks, split first, then process the tracks.

It needs a stereo recording (or a track mixer that makes stereo). It only
turns each side up or down: it never mixes one side into the other, so the
stereo width is kept and the result still sounds right in mono. It holds its
setting through quiet gaps between songs instead of chasing the hiss, and it
won't correct more than 15 dB, because a bigger difference usually means a
channel is dead, which turning it up can't fix.

### Amount {#recenter-amount}

How much of the lean to fix. **100%** centers it. Less leaves some of the
original lean, which can sound more natural if you were really standing off
to the side. Above 100% pushes past the middle.

### Reacts over {#recenter-reacts-over}

How many seconds of sound it listens to before deciding where the middle
is. The default, 2 seconds, suits most recordings. Longer is smoother and
steadier. Shorter follows a moving sound faster but can make the image
wobble.

### 4 bands {#recenter-bands}

Fixes four frequency ranges separately: below 150 Hz, 150 Hz to 1.2 kHz,
1.2 to 5.5 kHz, and above 5.5 kHz. Try it when different parts of the
sound lean different ways, such as the bass coming from one side of the
stage and the vocals from the other.

### Mono bass below {#recenter-mono-bass}

Makes everything below the frequency you set mono. Low bass carries little
sense of direction, and when it is louder on one side, that side reaches the
maximum level sooner. 80 to 120 Hz is a good place to start.

### The lean gauge {#recenter-gauge}

While it plays, the small gauge shows where the sound sits. The grey mark
is the recording as it is and the green mark is after recentering. The
text beside it says how far the recording leans.

An orange note, **one side sounds flipped**, means the two channels carry
the same sound with one of them upside down (reversed polarity, usually a
mic or cable wired backwards). It sounds hollow, hard to place, and nearly
disappears when played in mono. Recentering only evens out the levels, so
it can't fix this. Set up the [track mixer](process.md#track-mixer) and
press **Ø** on the flipped channel (see [Polarity](process.md#polarity));
it fixes the problem exactly.

## Cue sheets {#cue-sheets}

A cue sheet (`.cue`) is a small text file listing where each track starts
and what it's called. It's a common way to share track splits.

- **Import cue…** loads the splits and titles from a cue sheet.
- **Export cue…** saves your splits and titles as a cue sheet, to finish
  later or use in other programs (such as CD burning software).

## Track names {#track-names}

Type each track's **Title** (and **Performer**, if it differs from the
band) in the list under the waveform. **Album** sets the show title and
performer for all tracks.

**File names** sets how the track files are named:
`%n` is the track number, `%t` the title and `%p` the performer. For example
`%n %t` gives `01 Bertha.flac`. For etree-style names such as
`gd1977-05-08d1t01`, see [Batch rename](tools.md#batch-rename).

## Splitting {#splitting}

A track length shown in red is shorter than 4 seconds, the shortest track an
audio CD allows. A CD also holds at most 99 tracks.

**Split into N tracks** writes one file per track. Your original recording
is not changed. The tracks go next to the recording, in the same format,
unless **Convert tab's format and folder** is ticked; then they use the
format and output folder set on the [Convert](convert.md) tab.
