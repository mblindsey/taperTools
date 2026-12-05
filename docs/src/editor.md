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

## The layout {#layout}

The Editor is laid out like a recording program's main window:

- the **toolbar** along the top (file, transport, zoom, splits), with the
  clipping summary and the [Recenter stereo](#recenter) row under it;
- the **track lanes** in the middle: one horizontal lane per channel of the
  recording, with its controls at the left end and its waveform to the right;
- the **mixer** docked along the bottom, with a strip for each track and one
  for the master (the mix that goes into your files);
- the **split list** on the right (the CD tracks the file will be cut into).

![The Editor: track lanes, the mixer dock and the split list](images/editor-lanes-and-mixer.png)

**Mixer** and **Split list** in the toolbar show and hide the dock and the
list, to give the waveform more room. Drag the edge of either to resize it.

The tracks here are the same as the Process tab's [track
mixer](process.md#track-mixer): change something in one place and it changes
in the other, and it's used when you process files. (**Split into N tracks**
copies the recording exactly as it was made, without the mixer: to get mixed
tracks, split first, then process the tracks.) Until you
touch one of the controls the mixer stays off and the recording plays as it
was made.

### Track lanes {#track-lanes}

Each lane starts with the track's number, colour and name, then:

- **M** (mute) leaves the track out of the mix; its waveform dims.
- **S** (solo) plays only the soloed tracks; the others dim.
- **Ø** flips the track's [polarity](process.md#polarity).
- The **knob** is the pan: where the track sits between left and right. Drag
  it up or right to move right, down or left to move left; hold Shift for
  fine steps, and double-click it for the centre.
- The **dB** box is the track's level. Drag it or type a value.
- **FX** opens the track's [effect chain](#fx-chains); the number on it says
  how many plugins it has. The power button beside it turns the whole chain
  on or off.

### The mixer dock {#mixer-dock}

Each track has a strip with the same controls as its lane, plus a **fader**
(drag it, Shift for fine steps, double-click for 0 dB) and a **meter**. The
meter shows the track as you hear it: after its EQ, FX plugins, level, mute
and solo (before the pan). The light at the top of a track meter comes on when the track reaches
full scale (0 dBFS); click it to clear it.

The **master** strip at the left is the whole mix:

- its fader is the Process tab's extra **gain**;
- **Mono** mixes everything down to one channel;
- **FX** opens the master effect chain, which runs on the mix after the
  master EQ, and the power button turns it on or off;
- its meter is the [left and right meters](#meters), standing up, with the
  [CLIP lights](#clip-lights) underneath. Click a light or a number to reset.

### FX chains {#fx-chains}

Every track, and the master, can have a chain of [VST3
plugins](process.md#plugins). **FX** opens it in a window:

- **Find plugins** (or **Rescan**) looks for the plugins installed on your
  computer. Pick one and press **Add** to put it at the end of the chain. Add
  as many as you like; they run from the top down.
- The tick box beside each plugin turns just that one on or off (bypass).
- **Up** and **Down** change the order, and **Remove** takes it out.
- **Settings** shows the plugin's controls as sliders.
- **Chain on** (the power button on the strip) turns the whole chain off at
  once, so you can compare with and without, and back on with everything as
  it was.

A track's plugins get the track as a stereo pair, so stereo effects such as
reverb work, and the pan then places the result like a balance control. If
the plugins delay the sound (many look ahead a little), the other tracks are
delayed to match, so everything stays lined up and the files keep their
length.

![A track's FX chain with two plugins, the second switched off](images/editor-fx-chain.png)

You hear the plugins as the Editor plays (with [Hear Process tab
settings](#hear-process-settings) on), and they're applied when you process
or split files. Changing a plugin's settings, switching plugins on and off,
switching a whole chain and reordering are heard within a fraction of a
second, without reloading anything. Adding a plugin loads it, which may cause
a short gap in the sound.

The playhead and meters allow for the delay some plugins add, so they stay
in step with what you hear.

## Zooming {#zooming}

**Zoom in** (+ key, or scroll the mouse wheel) shows less time across the
window so you can find the exact gap between songs. **Zoom out** (- key)
shows more, and **Fit** shows the whole file.

## Levels and clipping {#levels-and-clipping}

### Meters {#meters}

The two peak meters (left and right) are on the master strip of the
[mixer dock](#mixer-dock), or under the transport buttons when the dock is
hidden. They show the level of what you're hearing, after the mixer, EQ,
FX plugins and gain.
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

- **Add split** (S key) puts a split at the playhead. This works while
  playing, so you can tap S as each song starts and tidy up afterwards.
  (M, the key earlier versions used, still works too.)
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
gain, EQ, FX), stereo width, EQ, master FX and extra gain, so you can hear
your changes before writing anything. Fades and loudness normalization are
applied only when the files are written, not while playing.

## Recenter stereo {#recenter}

Audience recordings often lean to one side: one mic was closer to the PA,
one channel's level was set hotter, or you were standing off to the side.
**Recenter stereo** fixes this automatically. It keeps listening to the
recording and evens out the two sides, so it also fixes a lean that comes
and goes, such as a soloist who moves across the stage.

It is separate from each track's [pan](#track-lanes). Pan
puts each track where you choose; recentering then moves the whole picture
back to the middle. Turn it on and off at any time to compare.

When it's on:

- you hear it as you play here, whether or not **Hear Process tab settings**
  is ticked;
- files written on the [Process](process.md) tab are recentered too (its
  **Recenter stereo** box is the same switch);
- **Split into N tracks** still copies the audio exactly as recorded. To
  get recentered tracks, split first, then process the tracks.

It needs a stereo recording (or a mixer that makes stereo). It only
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
it can't fix this. Press **Ø** on the flipped track's [lane](#track-lanes)
or mixer strip (see [Polarity](process.md#polarity)); it fixes the problem
exactly.

## Cue sheets {#cue-sheets}

A cue sheet (`.cue`) is a small text file listing where each track starts
and what it's called. It's a common way to share track splits.

- **Import cue…** loads the splits and titles from a cue sheet.
- **Export cue…** saves your splits and titles as a cue sheet, to finish
  later or use in other programs (such as CD burning software).

## Track names {#track-names}

Type each track's name in the **Title** box (and **Performer**, if it
differs from the band) in the split list on the right, or fill them from
the setlist (below). **Album** sets the show title and band for all tracks,
and **Date** the show date. These are filled in from the recording's tags,
or the date from a taper-style name such as `gd1977-05-08`, where they can
be.

When you split, each track's name goes into its file's **tags** as the
title, along with the track number and count, the band (or the track's own
performer), the show title and the date. Players and tagging programs then
show the song names. Tags are written for FLAC, WAV, AIFF, APE, WavPack, MP3,
M4A, Ogg and Opus files; any other format is split without them, and the log
says so.

### Names from the setlist {#setlist}

![The split list with names filled from the setlist, an Intro first and a
Story inserted mid-show](images/editor-split-names.png)

1. Check the band (**Album**'s performer box) and the **Date**, or paste the
   show's page into **setlist link** (setlist.fm, phish.net, jerrybase.com,
   a band's own site: see [Setlist link](info-file.md#setlist-link) for
   which sites work and how).
2. Press **Get setlist**. It uses the same sites, saved copies and
   [keys](profiles.md#setlistfm-key) as the [info file](info-file.md#set-list)
   lookup. The line under it says how many songs it found and where from.
3. Choose the split the first song goes on in **from split** and press
   **Fill names**. If you split off the stage banter before the first song,
   name that track yourself and fill from split 2.

Tick **mark segues >** to put ` >` after songs that run straight into the
next one (`Scarlet Begonias >`), as many tapers write it.

A recording rarely has exactly one track per song on the setlist: there may
be banter before the first song, a long story mid-show, tuning, or an
encore break. Any songs no split is named after yet are listed under
**Not on a split yet**: select a split (click its number) and click a song
to give it that name.

### Inserting and shifting names {#shifting-names}

Each name has a **…** menu:

- **Insert a name here** gives this split an empty name and moves its name
  and every later one down a split. Use it when the setlist names have
  lined up until a story or jam that isn't on the setlist: insert at that
  split, then name it. A name pushed off the last split is listed under
  **Not on a split yet**.
- **Remove this name** takes this split's name out and moves every later
  name up a split.
- **Intro**, **Crowd**, **Banter**, **Tuning**, **Story**, **Encore Break**
  and **Outro** name the split in one click. Tapers use different words for
  these, so type your own if you prefer.
- **Setlist song** picks any song from the setlist.

Undo (Cmd+Z / Ctrl+Z) takes back a fill, an insert or a removal.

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
