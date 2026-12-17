# Editor {#editor-tab}

*Videos: [W6. Editor tour](videos.md#w06-editor-tour), [W7. Splits](videos.md#w07-splits), [W8. Track names and sets](videos.md#w08-names-sets), [W9. Trims, fades and set breaks](videos.md#w09-trims-breaks)*

The Editor is where the show is made to sound right and cut into
tracks. It shows the waveform (a picture of the sound: tall where it's loud,
flat where it's quiet), lets you listen, set up the
[processing](process.md) (fades, the track mixer, EQ, plugins and level),
mark where each track starts, [trim and fade](#trims) the ends of the
show and of single tracks, [cut out a set break](#set-breaks) left running
in the middle, and [split a recording of more than one band](#split-into-shows)
into a show for each.

**Nothing here changes a file.** Everything you do is a plan that
[Render](render.md) carries out, writing new files; your recording stays as
it came off the recorder. Save a [project](projects.md) to keep the plan.

## Formats it opens {#formats}

The Editor opens **lossless** recordings only, since anything you render
from it should be as good as the source:

| Opens in the Editor | Convert first, then open the copy | Never opens |
| --- | --- | --- |
| WAV (BWF, RF64), AIFF/AIFF-C, FLAC, Apple Lossless (ALAC), Wave64, CAF (PCM or ALAC), AU/SND, SHN, WavPack, APE, TTA | DSD (DSF, DSDIFF, WSD): [convert](convert.md#dsd) it to 24-bit PCM | MP3, AAC, Ogg Vorbis, Opus, and [listening WAVs](convert.md#what-converts-to-what) made from them |

Lossy files can't be made lossless again, so there's no way to edit them
here; [Convert](convert.md#what-converts-to-what) lists what they can
become.

## The recording {#opening-a-recording}

The **Recording** row at the top shows what's open: one box per track, each
listing its files. A track with two files (`ZOOM0001.WAV + ZOOM0001_002.WAV`)
plays them end to end, as one continuous recording; separate tracks play
side by side. The [Files](files.md#the-recording) tab decides how your files
start out; change it here:

- **Drag a file onto another track** to join it on the end of that track.
  Use it if two parts of a recording ended up on separate tracks.
- **Drag a file onto "new track"** to take it off its track and play it
  alongside the others.
- **Right-click a file** to move it earlier or later on its track, give it
  a track of its own, or take it out of the recording.

Your splits stay where they were when you rearrange the same files.
A dashed **join** line on the waveform marks where one file ends and the next
begins. TaperBench adds and drops nothing there, so the audio runs straight
across it when the recorder split cleanly; listen across a join if your
recorder can lose audio at its splits (see [Files](files.md#two-gb-parts)).
A split can go anywhere, including on a join.

**Open…** opens other audio files as a new recording (parts the recorder
split at its size limit are joined). If only some channels of a
[polywav](polywav.md) are open, the row says which; **all channels** shows
them all.

The line under the row shows the sample rate, bit depth, channels and
length. Long recordings take a moment to read; a small progress bar shows
how far along it is.

## Playback {#playback}

- **Space bar** plays from the playhead, and stops when it's playing.
- **Play / Pause** plays from the playhead, or pauses where you are.
- **Stop** stops playing.
- **Return on stop** (on unless you turn it off): stopping, with the Space
  bar or the Stop button, puts the playhead back where you started playing,
  so the next Space plays the same passage again, as in most recording
  programs. Click in the waveform while it plays to start from somewhere
  new. Turn it off to have the playhead stay where the audio stopped. The
  setting is kept for next time, whatever project you open.
- **Start** (Home key) goes back to the beginning of the show; End jumps
  to its end. When the show is [trimmed](#trims), those are the trims; press
  the key again to go on to the very start or end of the recording, to hear
  what's trimmed off. Mac keyboards without Home and End use **Cmd+Left**
  and **Cmd+Right** (Ctrl+Left and Ctrl+Right on Windows and Linux).
- Click in the waveform to move the playhead; the Left and Right arrow keys
  nudge it. Drag it to [scrub](#scrubbing).
- **Option+Left** and **Option+Right** (Alt+Left and Alt+Right on Windows
  and Linux) go to the previous and next split: see
  [Checking the splits](#checking-splits).
- Moving the playhead while playing (clicking, or any of these keys) keeps
  playing from the new spot, and Stop goes back to that spot when Return
  on stop is on.
- **Scrub** (on unless you turn it off): hear the audio while you drag the
  playhead. See [Scrubbing](#scrubbing).

The small strip above the waveform is an overview of the whole file; click
or drag it to move the view anywhere (see [Zooming and moving
around](#zooming) for the other ways).

## Scrubbing {#scrubbing}

Drag the playhead across the waveform and you hear the audio go by under
it, the way you'd find a spot on a reel to reel by rocking the reels back
and forth by hand. The sound follows your hand like tape: drag slowly and
it plays slow and low, drag quickly and it plays fast and high, drag left
and it plays backwards. Hold still and it slows to a stop and goes quiet,
as tape would. Let go and the playhead stays where you dropped it; if it
was playing when you grabbed it, it plays on from there.

A few things to know:

- The sound runs just behind the pointer (less than a tenth of a second at
  normal speed) and smoothly speeds up and slows down, so a jerky hand
  doesn't make it crackle.
- It runs up to four times normal speed either way. Drag further than it
  can keep up with (across a zoomed-out hour, say) and it fades out, jumps
  to just behind the pointer and fades back in. Zoom in to scrub through a
  passage in detail.
- What you hear goes through the same chain as playing (the mixer, EQ,
  plugins and level, with **Hear the processing** on), so plugins that add
  delay add it to scrubbing too.
- WAV, Wave64, CAF, AU, FLAC and ALAC files scrub smoothly anywhere. Shorten (SHN), APE,
  TTA, WavPack and other formats can't jump straight to a spot, so far
  into a long file, scrubbing backwards in one of them can stutter while
  it reads its way there.
- Dragging a split, a trim or a fade never scrubs; only the playhead does.

Turn **Scrub** off (beside the transport) to have dragging move the
playhead silently. The setting is kept for next time, whatever project you
open.

## The layout {#layout}

The Editor is laid out like a recording program's main window:

- the **Show:** row at the top left, with a button for each pane;
- the **recording** row and the **toolbar** along the top (transport,
  zoom, splits), with the clipping summary and the
  [Recenter stereo](#recenter) row under it;
- the **processing** panel on the left: [fades, the track mixer, EQ,
  plugins and level](process.md);
- the **track lanes** in the middle: one horizontal lane per channel of the
  recording, with its track's controls at the left end (a stereo track's
  cover both its lanes) and its waveform to the right (with the
  [trims and fades](#trims) drawn over it);
- the **mixer** docked along the bottom, with a strip for each track and one
  for the master (the mix that goes into your files);
- the **split list** on the right (the tracks Render will write).

![The Editor: track lanes, the mixer dock and the split list](images/editor-lanes-and-mixer.png)

**Processing**, **Mixer**, **Split list** and **Log** in the **Show:** row
at the top left of the tab show and hide the panel, the dock, the list and
the log at the bottom of the window, to give the waveform more room (they
slide in and out). Drag the edge of any of them to resize it, double-click
the edge to put it back to its starting size, or drag it past its smallest
size to close it. Right-click any of the four buttons for **Reset
layout**. The track lanes always keep room for the waveform, and the sizes
are remembered the next time you open TaperBench. Inside the lanes you can
also [resize the track controls, the overview strip and each
lane](#resize-lanes). See [Panes](getting-started.md#panes).

The tracks here are the same as the processing panel's [track
mixer](process.md#track-mixer): change something in one place and it changes
in the other, and Render uses it. Until you touch one of the controls the
mixer stays off and the recording plays as it was made.

### Track lanes {#track-lanes}

A stereo file's left and right are one **stereo track**, numbered with both
its channels (`1+2`) and named after the file; every other channel (a mono
file, or a channel of a multitrack recorder's file) is a track of its own.
See [Tracks for each source](#track-setup) to split, join, group and make
tracks mono.

Each track starts with its number, colour and name, then:

- **M** (mute) leaves the track out of the mix; its waveform dims.
- **S** (solo) plays only the soloed tracks; the others dim.
- **Ø** flips the track's [polarity](process.md#polarity).
- The **knob** is the pan: where the track sits between left and right. Drag
  it up or right to move right, down or left to move left; hold Shift for
  fine steps, and double-click it for the centre. On a stereo track it is a
  **balance**: turned toward one side, it turns the other side down, and in
  the centre each side stays where it was recorded.
- The **dB** box is the track's level. Drag it or type a value.
- **FX** opens the track's [effect chain](#fx-chains). It's lit while the
  chain has plugins and is on, and pointing at it says how many plugins
  there are. On a track in an [FX group](#fx-groups) it's in the group's
  colour and opens the group's chain. The power button beside it turns the
  whole chain on or off.

### Tracks for each source {#track-setup}

Many shows are recorded as a **matrix**: several stereo sources side by
side, say a soundboard feed, a pair of cardioids and a pair of omnis, each
a stereo file (or a pair of a multitrack recorder's channels). The tracks
can be set up the way you want to work on them: grouped to share plugins,
joined into stereo tracks or split into left and right, and made mono.

![A matrix of three stereo sources: the cardioids and the omnis in one FX
group, the soundboard picked, and the tracks' right-click
menu](images/editor-track-groups.png)

#### Picking tracks {#picking-tracks}

Click a track's lane header (anywhere that isn't a button), its name plate
in the mixer dock or its name in the processing panel's track list to pick
it; it lights up with an outline. **Ctrl-click** (**Cmd-click** on a Mac)
adds a track or takes it out again, and **Shift-click** picks every track
from the last one you clicked. Click a picked track on its own to unpick
it.

**Right-click** any track for what you can do with the picked tracks (a
track that isn't picked yet becomes the only one). What doesn't apply is
greyed out, and pointing at it says why:

- **Group: share one FX chain** and **Ungroup** ([FX groups](#fx-groups));
- **Join into one stereo track** and **Split into L and R tracks**
  ([stereo tracks](#stereo-tracks));
- **Make mono** and **Undo mono** ([mono tracks](#mono-tracks));
- **Pick all tracks**.

None of this changes your files: like the rest of the mixer, it's kept in
the project and applied when you render.

#### FX groups {#fx-groups}

An **FX group** is a set of tracks that share one [effect chain](#fx-chains):
one EQ for both cardioids, say, one compressor for both omnis and one
limiter for the soundboard pair, each set once instead of once per track.
Pick the tracks, right-click and choose **Group: share one FX chain**.

- Their **FX** buttons turn the group's colour (each group has its own),
  and a band in that colour runs down their headers and across the tops of
  their strips.
- **FX** on any of them opens the group's chain. Its window lists the
  tracks that share it, and **Group name** names it.
- Each track runs its own copy of the plugins on its own sound, with the
  group's settings: change a setting once and every track in the group
  follows. The power button beside **FX** turns the group's chain on or off
  for all of them.
- A new group starts with the plugins of the first picked track that has
  any. Other tracks' own plugins are set aside, not lost: they come back
  when the track leaves the group.
- Grouping more tracks with a track that is already in a group adds them to
  that group.
- **Ungroup** takes the picked tracks out. A track gets its own plugins
  back, or a copy of the group's if it had none, so it sounds the same. A
  group with no tracks left goes away.

Levels, pan, mute, solo, polarity and EQ stay each track's own.

#### Stereo tracks {#stereo-tracks}

A **stereo track** is two channels, a left and a right, treated as one:
one lane header across both lanes, one strip, one fader, one EQ for both
sides, and plugins that hear its left and right together (a stereo
compressor reacts to both sides at once, a reverb keeps the image). Its pan
knob is a **balance**.

- A stereo file opens as a stereo track. To work on its sides separately,
  right-click it and choose **Split into L and R tracks**: you get a left
  and a right track, panned hard left and hard right (so they sound the
  same as before), each with the stereo track's settings and a copy of its
  plugins.
- To go the other way, pick two one-channel tracks (usually a pair of mics,
  or two separate L and R files), right-click and choose **Join into one
  stereo track**. The track on the lower channel becomes the left. The
  stereo track keeps the left track's settings, and the right track's EQ,
  plugins or group where the left has none. "Omni L" and "Omni R" make
  "Omni".
- When a stereo track's channels aren't side by side, its header sits on
  the left lane and the right lane says which track it belongs to (click it
  to pick that track).

#### Mono tracks {#mono-tracks}

**Make mono** hears the picked tracks as mono, in the centre: a stereo
track's left and right are averaged into one channel (for a source that is
really mono, such as a soundboard feed sent to both sides, or a mono mic
recorded on two channels), and a one-channel track is moved to the centre.
The track's name shows "· mono", and its pan knob places the mono sound
anywhere between left and right. **Undo mono** puts the tracks back as
recorded.

The master strip's **Mono** is different: it makes the whole mix, and so
your files, one channel.

### Resizing the lanes {#resize-lanes}

The lanes area has three kinds of lines you can drag. Each lights up and
the pointer turns into a two-headed arrow when you're over it:

- **The line between the track controls and the waveform** makes the
  controls wider (the track names get the extra room) or narrower (what no
  longer fits is cut off at the line; the waveform gets the room).
- **The line under the overview strip** makes the strip taller, for a
  better look at the whole show, or shorter.
- **The line between two lanes** gives one of them more height and the
  other less, for example to look closely at one microphone pair in a
  multitrack recording. The lanes always fill the room there is: make the
  whole area taller by making the [mixer dock](#mixer-dock) shorter, or by
  closing it. A lane can't get shorter than one row of buttons while
  there's room for that; when it's too short for two rows, its controls
  fold onto one. With many tracks in a short window, the buttons on that
  row get smaller to fit, and only in a lane too thin even for those does
  the header show just the track's number and name.

Double-click a line to put it back: the controls and the overview to their
starting size, the lanes to equal heights. **Reset layout** (right-click
**Processing**, **Mixer**, **Split list** or **Log**) puts them all back.
TaperBench remembers the sizes the next time you open it.

![Resizing the lanes: wider track controls, a taller overview strip and
the first lane taller than the others, with the line between two lanes
lit up under the pointer](images/editor-resize-lanes.png)

### The mixer dock {#mixer-dock}

Each track has a strip with the same controls as its lane, plus a **fader**
(drag it, Shift for fine steps, double-click for 0 dB; or Tab to it and use
the [arrow keys](keyboard.md#mixer)) and a **meter**. The
meter shows the track as you hear it: after its EQ, FX plugins, level, mute
and solo (before the pan). The light at the top of a track meter comes on when the track reaches
full scale (0 dBFS); click it to clear it.

Like a mixing desk's channel strip, a strip keeps its buttons and its name
in place however short you make the dock: pan and **FX** stay at the top,
the level readout, **M**, **S** and **Ø** and the track's name stay at the
foot, and only the fader and meter between them get shorter. A name too
long for its strip is shortened with "…"; point at it to see all of it.
The dock can't be dragged shorter than the shortest strip, and in a window
too small for that the strips keep their size and the dock scrolls, so
nothing is ever drawn over anything else.

![The mixer dock at its shortest: each strip's pan, FX, level, M/S/Ø and
name in place, the faders shorter, and long track names shortened with
"…"](images/editor-mixer-squeezed.png)

The **master** strip at the left is the whole mix:

- its fader is the processing panel's [extra gain](process.md#extra-gain);
- **Mono** mixes everything down to one channel;
- **FX** opens the master effect chain, which runs on the mix after the
  master EQ, and the power button turns it on or off;
- its meter is the [left and right meters](#meters), standing up, with the
  [CLIP lights](#clip-lights) underneath. Click a light or a number to reset.

### FX chains {#fx-chains}

Every track, and the master, can have a chain of [VST3, CLAP, VST2 and Audio
Unit plugins](process.md#plugins). **FX** opens it in a window:

- **Find plugins** (or **Rescan**) looks for the plugins installed on your
  computer. Pick one and press **Add** to put it at the end of the chain. Add
  as many as you like; they run from the top down. The list has a [search
  box](process.md#picking-plugins): type part of a name, a maker or a kind
  of effect to narrow it, and group it by kind or by maker.
- **Plugin folders** adds [folders of your own](process.md#plugin-folders)
  to look in, for plugins installed outside the standard folders.
- The tick box beside each plugin turns just that one on or off (bypass).
- **Up** and **Down** change the order, and the trash can deletes it, with
  its settings.
- **Open plugin window** shows the plugin's own window, where you set it.
  A plugin with no window of its own (or whose window won't open) has
  **Settings** instead: its controls as sliders.
- **Chain on** (the power button on the strip) turns the whole chain off at
  once, so you can compare with and without, and back on with everything as
  it was.

A track's plugins get the track as a stereo pair, so stereo effects such as
reverb work: a [stereo track's](#stereo-tracks) left and right, or a
one-channel track's sound on both sides. The pan then places the result
like a balance control. Tracks in an [FX group](#fx-groups) share one chain. If
the plugins delay the sound (many look ahead a little), the other tracks are
delayed to match, so everything stays lined up and the files keep their
length.

![A track's FX chain with two CLAP plugins and a VST3 one, the second switched off](images/editor-fx-chain.png)

You hear the plugins as the Editor plays (with [Hear the
processing](#hear-process-settings) on), and Render applies them. Changing a plugin's settings, switching plugins on and off,
switching a whole chain and reordering are heard within a fraction of a
second, without reloading anything. Adding a plugin loads it, which may cause
a short gap in the sound.

The playhead and meters allow for the delay some plugins add, so they stay
in step with what you hear.

## Zooming and moving around {#zooming}

**Zoom in** shows less time across the window so you can find the exact gap
between songs, **Zoom out** shows more, and **Fit** shows the whole file.
The buttons and the + and - keys zoom around the playhead when it's in
view, so click where you want a closer look and zoom; otherwise they zoom
around the middle of the view. Every way of doing it, with whatever you
have to hand:

| To | Mouse with a wheel | Mouse without a wheel | Trackpad or Magic Mouse | Keyboard |
| --- | --- | --- | --- | --- |
| Zoom in or out | Scroll the wheel over the waveform (Ctrl+wheel too) | **Zoom in** / **Zoom out** | Swipe up or down, or pinch | + (or =) / - |
| Move earlier or later | Shift+wheel, or tilt the wheel sideways | Drag with the right or middle button | Swipe left or right | Page Up / Page Down (Fn+Up / Down on a Mac laptop) |
| Jump anywhere | Click or drag the overview strip | Click or drag the overview strip | Click or drag the overview strip | Home / End, Alt+Left / Right (Option on a Mac) between splits |
| See the whole show | **Fit** | **Fit** | **Fit** | F |

The wheel and the swipes zoom around the pointer. Dragging with the right
or middle button grabs the waveform like a page and slides it (the pointer
turns into a closed hand); it never moves the playhead or a split, and a
right-click that doesn't move is left alone. Page Up and Page Down move
nine tenths of a screen, so what was at one edge is still in view.

The overview strip above the waveform outlines the part in view. While
playing, the view follows the playhead. Move the view away by hand while it
plays and it stays where you put it, to look at another part of the show,
until the playhead comes back into view (or you click on the waveform, or
stop and play again); from then on it follows again.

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
row at full scale, or any sample over it (extra gain or EQ in the processing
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
[true-peak ceiling](process.md#true-peak-ceiling) helps with that.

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
  **Delete split** (Delete key) to remove it, or click the trash can at the
  end of its row in the split list. Either joins its track to the one
  before, and Undo brings it back. A deleted split's name goes with it;
  see [Names after deleting a split](#names-after-deleting) to keep the
  names in setlist order.
- **Hear split** (P key) plays from three seconds before the selected
  split, so you can check it lands in the right place.

### Checking the splits {#checking-splits}

To check every split quickly, start playing and press **Option+Right**
(**Alt+Right** on Windows and Linux) to go to the next split. Playing goes
on from there, so you hear the first few seconds of each track; press it
again for the next one. **Option+Left** (Alt+Left) goes back: within the
first second of a track it goes to the split before, otherwise to the start
of the track you're hearing, so you can hear it again. The first track
starts at the start trim, if the show is trimmed.

The split you go to is selected, so if it's in the wrong place the Left and
Right arrow keys nudge it (Shift for a second at a time), P hears it again
from just before, and Delete removes it.

Good places to split are just before the first note of a song, or in the
middle of the applause or tuning between songs.

## Trims and fades {#trims}

![Trims and fades: the show's head and tail trimmed behind white brackets, fades drawn as yellow curves, and the squares that drag them](images/editor-fades-and-trims.png)

Most recordings start a little before the band and run on after it: the
tape rolling while you set up, the walk-out music, the house lights. You
can cut those off and fade the ends here, by dragging on the waveform. As
with everything in the Editor, your recording isn't changed:
[Render](render.md) leaves the trimmed parts out of the tracks it writes.

### Trimming the head and tail

The white **brackets** at each end of the waveform are where the show
starts and ends. Drag the one at the start to the right to trim off the
head, and the one at the end to the left to trim off the tail. The part
that's left out is darkened, on the waveform and on the overview above it.
Or put the playhead where the show should start and press **Trim start**
([ key), or where it should end and press **Trim end** (] key).

The first track then starts at the trimmed start, and the last ends at the
trimmed end; the split list's start times and lengths show it. A trim
can't pass a split: move or delete the split first. Double-click a bracket,
or press **Clear trims**, to put the head or tail back. With **Snap to CD
frames** on, trims land on a CD frame, like splits.

### The show's fades

The squares just inside the brackets are the show's
[fade in and fade out](process.md#fades). Drag the one at the start to the
right to fade in over longer, and the one at the end to the left to fade
out over longer; drag it back to the bracket for no fade. The fade is drawn
over the lanes as a curve, with the part it turns down shaded. These are
the same fades as the processing panel's **Fade in over** and **Fade out
over**: change one and the other follows, and the panel's **curve** sets
the shape.

### Track fades {#track-fades}

Each split has two small squares beside it, just under its number: the one
on the left fades out the track before the split, and the one on the right
fades in the track after it. Drag one away from the split to fade over
longer. An empty square means no fade; a filled one has a fade. Hover over
a square (or drag it) to see how long the fade is, and double-click it to
take the fade off.

Use them when a track should stand on its own: a soundcheck jam you're
keeping as a bonus, an encore taken from another night, or a cut in a tape
flip you'd rather fade than leave abrupt. For a show that runs on from one
track to the next, leave them off, so the tracks play gaplessly.

A track's fades stay inside it, and use the processing panel's fade curve.
Deleting a split hands its track's fade out to the track before it, which
now ends where the deleted one did. Track fades, like the show's, are
applied when you render, not while you play.

On the command line, `taper render --start TIME --end TIME` trims a show
the same way, and a project's trims and fades are rendered as saved.

## Cutting out a set break {#set-breaks}

![A set break cut out between two splits: darkened behind its bracket, with its own row in the split list](images/editor-set-break.png)

Recorders are often left running through the set break, or between the
opening band and the headliner. That stretch is in the middle of the
recording, so the trims can't reach it; cut it out instead. It works like
trimming the head or tail, but between two splits:

1. Put a split where the set break starts (just after the applause for the
   last song of the set) and one where it ends (just before the next set
   starts). The stretch between them is a track for now.
2. Put the playhead anywhere in it and press **Cut set break** (B key), or
   choose **Cut out as a set break** from that track's **…** menu in the
   split list.

The set break is darkened on the waveform and the overview, like a trim,
and Render leaves it out: the track before it ends at its bracket, the next
track starts at the split after it, and it gets no file and no track
number, so the tracks are still numbered 01, 02, 03 straight through. It
isn't measured for [normalizing](process.md#level) either, so a loud PA or
crowd between sets doesn't turn the show down. The split list shows it as
a **cut** row between the two sets, with its start and length.

To change it:

- **Drag its bracket** to move where it starts, and drag the split after it
  to move where it ends. With **Snap to CD frames** on, both land on a CD
  frame.
- **Put it back**: double-click its bracket, press **Put back set break** (B
  again) with the playhead in it, or press **Put back** on its row in the
  split list. It comes back as a track of its own.
- **Delete the split after it**, and the set break goes back into the track
  before, which then runs on to the next split.

A set break can't be the first or last track: use the [trims](#trims) for
the head and tail. [Undo](#undo) takes back cutting one out or putting it
back. The info file's seed notes say a set break was cut out.

On the command line, `taper render --cut FROM-TO` cuts out a set break
the same way (`--cut 52:10-69:45`; repeat it for more than one), and a
project's set breaks are rendered as saved.

## Split into shows (more than one band) {#split-into-shows}

![Split into shows: the split to divide at, and each show's band, date and folder](images/editor-split-into-shows.png)

When one recording holds more than one band's set, often a long run of
files the recorder started at its size limit and the Editor joins end to end,
each band should be a show of its own, with its own folder, info file and
tracks. That might be an opener and the headliner, or a whole day at a
festival stage, five to eight acts recorded without ever pressing stop.
**Split into shows…** does that:

1. Put a split where one band's set ends and the next begins. If the
   changeover between them should go too, [cut it out](#set-breaks) first:
   a set break cut out just before the split you divide at is left out of
   both shows.
2. Press **Split into shows…**. The split nearest the playhead (or the
   selected one) is ticked; tick more for three bands or more. For a
   festival stage, the quickest way is to put a split only where each act
   changes over (cutting out each changeover too, if you like), then press
   **Every split** to tick them all. Song splits can come later, in each
   act's own project; any you've already placed go with their act.
3. Give each show its **band** and the **date** it was played (the date
   starts as Show info's, since the bands usually played the same day;
   change it for an act that went on after midnight, if you date shows
   that way).
   TaperBench doesn't know who played yet, so this is up to you. Each
   show's **folder** is named from them the way Render names show folders,
   with the [folder pattern](render.md#file-names) and the band's
   abbreviation (`goose2026-11-04`), without the format. Type over it to
   name it yourself.
4. Check **Make the folders in** (Render's **Save in**, or the recording's
   folder), and press **Split into 2 shows** (or however many there are).

For each show, TaperBench makes its folder and copies that part of the
recording into it, sample for sample, as one WAV (named after the folder;
with more than one track side by side, one WAV per track). The recorder's
metadata comes along, with the time each part starts. Beside it goes the
show's [project](projects.md): the splits that fall in that part (moved to
start from its beginning, with their names, fades and set breaks), the
processing and render settings, and Show info's details (venue, source,
lineage, taper and the rest) with that show's band and date. Another
band's show doesn't keep the setlist. The trims are left out, and so is
the changeover if you cut it out. Your recording isn't changed, and a
folder that already has files in it isn't used.

When it's done, **Open** one of the shows to work on it now, or press
**Later** and open each one when you're ready with
[Open project](projects.md). Each goes through the usual steps from there:
names from its own setlist, processing, then [Render](render.md), which
makes the show's folder (`goose2026-11-04.flac24`, say) inside the part's
folder, next to its WAV.

## Undo {#undo}

**Undo** (Cmd+Z on a Mac, Ctrl+Z elsewhere) takes back the last change to
the splits, trims and fades: adding, deleting, moving, nudging or importing
splits, accepting a [suggested split](#suggested-splits) (or all of them),
dragging, setting or clearing a trim or a fade, or cutting out a
[set break](#set-breaks) or putting one back. **Redo** (Shift+Cmd+Z / Shift+Ctrl+Z) puts it back.
Typing in the title boxes has its own undo while the box is selected.

## Finding gaps {#finding-gaps}

**Find gaps** suggests where the songs begin and end. It never adds a split
by itself: each suggestion is a dashed line you hear, then accept or
dismiss (see [Suggested splits](#suggested-splits)).

Live shows rarely go silent between songs. On an audience tape, or a
soundboard and audience matrix, the crowd claps and cheers, sometimes as
loudly as the band played. So Find gaps doesn't look for silence alone. It
looks for where the **band's bass drops out** (the kick drum and bass guitar
that carry nearly every song, and that applause, cheering, talking and
tuning lack), or where **everything goes quiet**. Both are measured against
this show's own level, not a fixed one, so a loud headliner and a quiet
opening set both work. Each suggestion sits at the gap's quietest half
second: usually the lull after the applause, before the count-in.

- **sensitivity** (1 to 10, 5 to start with) is how far the music must drop
  to count, compared with the rest of the show.
  See [Sensitivity](#gap-sensitivity).
- **gaps of at least** is how long the drop must last (2.5 seconds to start
  with).
- **tracks of at least** is the shortest track a suggestion may make (30
  seconds to start with). When two gaps are closer than this, only the
  clearer one is suggested. Suggestions keep this distance from the splits
  you've already placed, too.
- **as many as the setlist** (shown once there's a setlist) suggests no more
  splits than the setlist has songs, less the splits already placed,
  choosing the clearest gaps. Turn it off when the setlist leaves out
  tuning, banter or an encore break you want as tracks.

The first Find gaps reads the whole show in the background (the editor
keeps working; the message shows how far it has got). After that, change
the settings and press Find gaps again: it answers at once. These settings
are saved with the [project](projects.md), because each show needs its own.

### Sensitivity {#gap-sensitivity}

How much a crowd makes itself heard depends on the artist and the venue. A
rowdy crowd roars between songs; a reserved one, or a bar that's still
filling up during the opening set, gives a little polite applause.

- **Too few suggestions** (a polite crowd, a quiet set, songs that run into
  each other): raise the sensitivity, or shorten the gap.
- **Suggestions inside songs** (a breakdown with no bass, a quiet intro):
  lower the sensitivity, or lengthen the gap or the shortest track. Or
  just dismiss those.
- Segues (one song running into the next with no break) have no gap to
  find: add those splits by hand.

### Suggested splits {#suggested-splits}

![Suggested splits: the dashed line with a ? is where the split would go, the shaded band the gap; the bar above steps through them](images/editor-suggested-splits.png)

Suggestions are the dashed cyan lines, with the whole gap shaded behind
them and a `?` at the top. The one you're on is brighter, and the bar above
the waveform says where it is and why it was suggested ("the band stopped"
for applause or talk, "quiet" for silence). Small cyan ticks on the
overview show them all.

- **Hear** (P key) plays from three seconds before it.
- **Accept** (Enter key) makes it a split and moves on to the next one.
  Drag the split afterwards to fine-tune it, as with any split.
- **Dismiss** (X key) drops it and moves on.
- **Previous** and **Next** step through them without deciding.
- **Accept all** makes every suggestion left a split, and **Dismiss all**
  drops them. Undo takes back each accept, or a whole Accept all.

Opening another recording drops the suggestions. Your splits are never
moved or removed by Find gaps.

On the command line, `taper gaps FILE` prints the same suggestions as split
points, with each gap noted, for you to check and edit before
`taper split FILE --points`.

### Recorder marks {#recorder-marks}

If you pressed your recorder's mark button during the show (between songs,
say), its marks are in the file, and the Editor offers them the same way:
when you open a recording with no splits yet, each mark is a suggested split,
labelled "the recorder's mark" with its name, to hear and accept or dismiss
like any other. **Recorder marks (N)** brings them back after a Find gaps.
Marks from every part of a recording the recorder split are placed on the whole show.
See [Recorder metadata and timecode](recorder-metadata.md#what-recorders-write).

![Recorder marks: the take's first mark offered as a suggested split, with the bar above naming it](images/editor-recorder-marks.png)

## Snap to CD frames {#snap-to-cd-frames}

Audio CDs are divided into frames of 1/75 of a second. If a track break
falls in the middle of one, the tracks have a
[sector boundary error](glossary.md#sbe) and won't burn back to back
without a tiny glitch. With **Snap to CD frames** on, splits always land on
a frame boundary. Leave it on for CD-quality (44.1 kHz, 16-bit) recordings.
It does no harm on others.

## Hear the processing {#hear-process-settings}

With **Hear the processing** on, playback goes through the
[processing](process.md): the track mixer (mute, solo, pan, gain, EQ, FX),
stereo width, EQ, master FX and extra gain, so you hear your changes before
anything is written. Trims, fades and loudness normalization are worked out
when you [render](render.md), not while playing. Turn it off to hear the
recording as it was made.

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

- you hear it as you play here, whether or not **Hear the processing** is
  ticked;
- [Render](render.md) recenters the tracks it writes.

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

- **Import cue…** loads the splits and titles from a cue sheet. A cue sheet
  next to a one-file recording, with the same name, is loaded when it opens.
  Tracks that start after the end of the recording are left out; if all of
  them do, your splits stay as they were.
- **Export markers… › Cue sheet (.cue)** saves your splits and titles as a
  cue sheet for the recording's own file (see [Export markers](#export-markers)).
  It's for the recording as it is, so it ignores the [trims](#trims). It
  needs a one-file recording; [Render](render.md#cue-sheet) can write a cue
  sheet for the finished tracks. To keep your work, save a
  [project](projects.md): it keeps much more than a cue sheet.

A cue sheet's own PERFORMER fills in the Artist on Show info. A PERFORMER
on a single track is left out: every track takes the
show's artist, and a guest musician goes in the info file's notes.

## Export markers {#export-markers}

![Export markers: the formats, with the suggested splits included](images/editor-export-markers.png)

**Export markers…** saves your splits as markers for another audio editor,
so you can fine-tune them there (or keep working in a program you already
know). Each track becomes a marker named after its title (an unnamed one is
"Track 03"), with its set where the format has room for it. The tracks are
the ones Render would cut: the first starts at the [trimmed](#trims) start,
the last ends at the trimmed end, and a [set break cut out](#set-breaks)
is left between two tracks. While there are [suggested
splits](#finding-gaps) you haven't answered, **Include the suggested
splits** puts them in too, named "(suggested)".

| Choice | File | How to load it |
|---|---|---|
| Adobe Audition (.csv) | Audition's marker list (tab-separated). Each track is a range marker. | **Markers** panel › **Import markers**. **File › Export › Audio from range markers** then writes the tracks. |
| REAPER regions (.csv) | A region per track. | **View › Region/Marker Manager** › **Import**. |
| Audacity labels (.txt) | A region label per track. | **File › Import › Labels…**. **File › Export › Export Multiple** then writes the tracks. |
| Pro Tools marker list (.txt) | The marker list as Pro Tools' **Export Session Info as Text** writes it. | Marker tools for Pro Tools read it. Pro Tools itself reads markers from a MIDI file: use the next choice. |
| Logic Pro, Pro Tools and others: MIDI markers (.mid) | A MIDI file holding only markers (at 120 BPM). | Logic Pro: **File › Import › MIDI File**. Pro Tools: **File › Import › MIDI**, with **Import Markers** and **Import Tempo Map** ticked. Cubase, Nuendo and Studio One read it too. |
| Cue sheet (.cue) | A cue sheet for the recording's own file, times on CD frames. | CD burning and splitting programs. One-file recordings only. |
| Spreadsheet (.csv) | Track, title, set, start, end and length, in time, seconds and samples. A title starting with `=`, `+`, `-` or `@` gets a `'` in front, so the spreadsheet shows it as text rather than running it as a formula. | Any spreadsheet. |

Times are in the recording as the Editor shows it. For a recording made of
more than one file (two sets, or a recorder's split files), load the files
joined, as one, in the other program, so the markers line up. Markers
don't come back in from these files; to bring finished splits back, use
**Import cue…**, or keep working in a [project](projects.md).

The command line does the same from a saved project:
`taper markers show.ttproj -f reaper -o show.reaper.csv` (formats:
`audition`, `reaper`, `audacity`, `protools`, `midi`, `cue`, `csv`).

## Track names {#track-names}

![The split list: number, set, start, length, title and a trash can on each
row](images/editor-split-list.png)

Type each track's name in the **Title** box in the split list on the right,
or fill them from the setlist (below). The Title box takes all the room the
list has, and grows as you [widen the list](#layout). The band, date and venue come from the
[Show info](show-info.md) tab; the **Show** line at the top of the list
shows them.

When you [render](render.md), each track's name becomes its title in the
file's tags (and part of its file name only if you add `{title}` to the
[file name pattern](render.md#titles-in-file-names)), along with the track
number and count, the band and the show's details. Every track gets the
band from Show info as its artist. It's also the track's line in the info
file.

### Names from the setlist {#setlist}

![The split list with names filled from the setlist, an Intro first and a
Story inserted mid-show](images/editor-split-names.png)

1. The setlist lives on the [Show info](show-info.md#setlist) tab. Look it up
   there, or press **Get setlist** here, which does the same lookup with the
   artist and date (or the setlist link) from Show info. When it isn't
   online, type the songs there, one per line.
2. Choose the split the first song goes on in **from split** and press
   **Fill names**. If you split off the stage banter before the first song,
   name that track yourself and fill from split 2.

Songs that run straight into the next one end in ` >` (`Scarlet Begonias >`)
when **mark segues >** is ticked on Show info. The info file also marks a
segue on any track named after a song with ` >` in Show info's setlist, so
you don't need to fill the names again after ticking it.

A recording rarely has exactly one track per song on the setlist: there may
be banter before the first song, a long story mid-show, tuning, or an
encore break. Any songs no split is named after yet are listed under
**Not on a split yet**: click in a split's name (or click its number), then
click a song. The song replaces whatever name the split had, and that name
goes back under **Not on a split yet**. The next split is then selected, so
clicking the songs one after another names the splits in order, as in a CD
ripper's track list. Undo takes back each one.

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

### Names after deleting a split {#names-after-deleting}

![The split list after deleting two named splits: Keep names in order, with
the two names that went, above the list](images/editor-keep-names.png)

A name belongs to its split, as a marker's name does in a recording
program: deleting a split deletes its name too, and every other split keeps
its own. That's right when the split was a real song you don't want, but
when the names came from the setlist and the split was a false one (a gap
inside a song, or the sound check broken in two), the names after it are
now one split early.

So after deleting a named split, **Keep names in order** appears above the
split list, with the name that went beside it. It puts that name back on the
next split and moves every later name down one, so the names line up with
the setlist again. Deleting more splits next to each other before pressing
it adds their names too, in show order, so two false splits in a row are
put right with one press. A name pushed off the last split goes back under
**Not on a split yet**. The button goes away as soon as you change the
splits some other way, and Undo takes it back.

TaperBench doesn't ask every time you delete a split: most deletes don't
need it, and a question each time gets in the way. If you'd rather fix the
names by hand, click each split's name and then the song it should have
(above), or use **Insert a name here** in the split's **…** menu.

How the track files are named is set on [Render](render.md#file-names).

## Sets {#sets}

The **Set** column shows each track's set, the same as the
[Tracks](show-info.md#tracks) table on Show info: change it in either place.
A set in grey comes from the setlist's headings (`Set 2:`, `Encore:`), or
is a pick of yours that the setlist would give anyway; a white set is one
you picked that differs from it.

- Click a set to pick **Set 1**, **Set 2**, **Set 3**, **Encore**,
  **Encore 2** or **Soundcheck**, or type another name (`Late Show`) in the
  box under the list and press Enter.
- The rest of the track's old set moves with it. Sets play in a row, so
  picking **Set 2** on the track that opened the second set moves every
  track after it, up to the encore, in one go. With no setlist, the first
  pick puts the whole show in that set and each later pick splits it.
- **↺** beside a white set gives it, and the tracks that moved with it,
  back to the setlist; its tooltip names the set it gives back. Grey sets
  have no ↺, since giving them back would change nothing.

Undo takes a pick back. The set is the heading the info file lists the
track under. With **Set numbers in file names** on
[Render](render.md#file-names), it's also the `s1` in the file name; an
encore counts as part of the set before it.

## Splits become tracks {#splitting}

The split list shows how many tracks there will be. A track length shown in
red is shorter than 4 seconds, the shortest track an audio CD allows. A CD
also holds at most 99 tracks.

The Editor doesn't write the tracks: [Render](render.md) does, with all the
processing applied, in the format you choose. Your recording is not
changed.
