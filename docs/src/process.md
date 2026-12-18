# Processing {#process-tab}

*Videos: [W10. Balance the mics](videos.md#w10-balance), [W11. EQ and level](videos.md#w11-eq-level), [W12. Plugins and FX chains](videos.md#w12-plugins)*

The **Processing** panel on the left of the [Editor](editor.md) changes
the sound: fades, balancing the mics, EQ, plugins and loudness. Turn it on
and off with **Processing** in the **Show:** row at the top left of the
Editor.

Nothing here writes a file. You hear most of it as the Editor plays (with
[Hear the processing](editor.md#hear-process-settings) on), and
[Render](render.md) applies all of it when it writes the tracks. Your
recording is never changed. The output format, bit depth, sample rate and
dither are chosen on [Render](render.md).

The steps run in the order this page lists them: the track mixer first,
then EQ and plugins, fades, and the level. Normalization measures the sound
after the EQ and fades, so the level it picks is what you get.

## Fades {#fades}

A **fade in** brings the sound up from silence at the start; a **fade out**
takes it down to silence at the end. They soften an abrupt start or trim
off the crowd noise and walk-out music at the end of a show. Tick **Fade in
over** and/or **Fade out over**, and set how many seconds each takes, or
drag the squares just inside the ends of the Editor's waveform (see
[Trims and fades](editor.md#trims)). They go on the start and end of the
show (the first and last tracks); if you [trimmed](editor.md#trims) the
head or tail, they start and end at the trims. They are applied when you
render, not while you play. 2 to 5 seconds is typical for a fade in, 5 to
15 for a fade out.

A single track can also fade in or out on its own, at its splits: see
[Track fades](editor.md#track-fades). Those use the same curve.

### Fade curve {#fade-curve}

The shape of the fade. **linear** changes the level evenly, which can sound
abrupt at the quiet end. **sine** and **log** follow how our ears hear
loudness and usually sound smoother.

## Track mixer {#track-mixer}

**Mix the tracks** treats each source as its own track, like the channel
strips on a mixing desk: one row per track of the recording (a stereo
file's left and right as one stereo track, every other channel on its
own), mixed back to stereo (or to one channel with **mono output**).
Right-click a row (or click, Ctrl-click and Shift-click to pick several
first) to [group tracks to share plugins, join or split stereo tracks, or
make them mono](editor.md#track-setup).
The rows are the same tracks as the Editor's lanes and mixer dock; touching
a control there turns the mixer on too. This is how you:

- balance two pairs of mics, or the left and right of a pair;
- make a **matrix**: mix an audience recording with a soundboard feed;
- leave out a bad channel.


### Mixer controls {#mixer-controls}

- **M** (mute): leave this channel out.
- **S** (solo): hear only soloed channels. Handy for listening to one mic.
- **Gain**, in [decibels](glossary.md#decibel): turn the channel up or down.
  +6 dB is about twice the level; -6 dB about half.
- **Pan**: where the channel sits between the speakers. `C` is centre,
  `L100` hard left, `R100` hard right.
- **EQ**: an [EQ](#eq) just for this channel.

### Polarity {#polarity}

**Ø** flips the channel's polarity (turns the waveform upside down). When
two mics pick up the same sound at slightly different times, or a soundboard
feed is mixed with audience mics, they can partly cancel out, leaving the
mix thin and hollow with weak bass. Flipping one of them often fixes it.
Try it both ways and keep whichever sounds fuller.

### Files side by side {#combining-files}

Separate files that play at the same time (a recorder that wrote `L.wav`
and `R.wav`, or an audience recording and a soundboard recording) are
separate tracks of the [recording](editor.md#opening-a-recording): each
file gets its own row here (a stereo file one stereo track), with the
channels numbered one after another, ready to mix. The files should start
at the same moment. Separate left and right files can be [joined into one
stereo track](editor.md#stereo-tracks).

## Stereo width {#stereo-width}

Makes the stereo image narrower or wider. **0** folds it to mono, **1**
leaves it as recorded, and above 1 spreads it wider. Values up to about 1.3
can open up a narrow recording; much more starts to sound unnatural.

**Recenter stereo** pulls a recording that leans to one side back to the
middle. It's in the row above the Editor's waveform, where you can hear it
as you change it: see [Recenter stereo](editor.md#recenter). Render applies
it after the track mixer and before the stereo width.

## EQ {#eq}

EQ (equalization) turns ranges of frequencies up or down, like the bass and
treble knobs on a stereo but more precise. Common live-taping uses:

- remove low rumble from the stage, wind or handling: a
  [rumble filter](#rumble-filter);
- tame boomy bass in a venue: cut a few dB around 100-200 Hz;
- soften harsh cymbals or a shrill PA: cut a little around 3-6 kHz;
- bring out vocals: boost a little around 1-3 kHz.

**+ band** adds a band, and each band's row has its settings and a trash
can that deletes it. When there are bands, a graph shows the combined effect
from 20 Hz (left) to 20 kHz (right). The EQ under **EQ (all channels)**
applies to everything; each mixer track can have its own as well.

Small changes go a long way. Cutting what's wrong usually sounds more natural
than boosting what's missing.

### Filter types {#eq-filter-types}

- **peak**: boost or cut a range around one frequency.
- **low-shelf**: boost or cut everything below a frequency.
- **high-shelf**: boost or cut everything above a frequency.
- **highpass**: remove everything below a frequency (lets the highs
  "pass"). For rumble and wind.
- **lowpass**: remove everything above a frequency. For hiss.

### Frequency {#eq-frequency}

Where the filter works, in hertz (Hz). Low numbers are bass, high numbers
treble. Rough guide:

| Range | What's there |
| --- | --- |
| below 40 Hz | rumble you feel more than hear |
| 40-250 Hz | bass, kick drum, boominess |
| 250 Hz-2 kHz | body of voices and instruments; "muddiness" around 300-500 Hz |
| 2-6 kHz | presence, clarity, and harshness |
| above 6 kHz | cymbals, "air", hiss |

### Gain {#eq-gain}

How much to boost (+) or cut (-), in [decibels](glossary.md#decibel). Only
peak and shelf filters have gain. Try 2 to 3 dB before anything bigger.

### Q {#eq-q}

How wide a band is. A low Q (0.5 to 1) affects a broad range and sounds
gentle; a high Q (5 and up) affects a narrow slice, for notching out one
ringing tone or feedback. For shelves and passes it changes how sharp the
corner is; the default is usually right.

### Rumble filter {#rumble-filter}

**+ rumble filter** adds a highpass filter at 40 Hz. It removes low-frequency
energy from the stage, air handling, wind and mic handling that you barely
hear but that makes the recording seem quieter and muddier. It's safe on
almost every audience recording.

## Plugins (VST3, CLAP, VST2, Audio Units) {#plugins}

Plugins are add-on effects (compressors, de-noisers, reverbs, EQs) made by
other companies. TaperBench loads them in four formats: **VST3**, which most
audio software uses; **CLAP**, a newer open format; **VST2**, the older
format many plugins (REAPER's free ReaPlugs among them) still come in; and
on a Mac **Audio Units** (AU), Apple's own, which includes the effects that
come with macOS. You can add them to the processing chain. They run after
the EQ. The list shows each plugin's format after its name, so a plugin
installed as both VST3 and VST2 appears twice; either works, and the VST3
or CLAP one is the better choice when you have it.
[How TaperBench's VST2 support was written](vst2-provenance.md) explains
where its VST2 code comes from.

### Finding plugins {#finding-plugins}

**Find plugins** looks in the standard plugin folders, the ones each
format's own documentation names, and in the folders inside them:

- Windows: `C:\Program Files\Common Files\VST3` and
  `C:\Program Files\Common Files\CLAP`, and for plugins installed for you
  alone, `VST3` and `CLAP` in `%LOCALAPPDATA%\Programs\Common`. VST2
  plugins have no single standard folder on Windows: TaperBench looks in the
  folder installers record in the registry
  (`HKEY_LOCAL_MACHINE\SOFTWARE\VST`, `VSTPluginsPath`), then
  `C:\Program Files\VSTPlugins`, `C:\Program Files\Steinberg\VSTPlugins`,
  `C:\Program Files\Common Files\VST2` and
  `C:\Program Files\Common Files\Steinberg\VST2`. If yours are anywhere
  else (REAPER asks where to put ReaPlugs), add that folder as one of your
  own, below.
- macOS: `/Library/Audio/Plug-Ins/VST3`, `/Library/Audio/Plug-Ins/CLAP`,
  `/Library/Audio/Plug-Ins/VST` (VST2) and the same three under
  `~/Library/Audio/Plug-Ins`, plus
  `/Network/Library/Audio/Plug-Ins/VST3`; Audio Units come from
  macOS's own list of installed ones (those in
  `/Library/Audio/Plug-Ins/Components`, `~/Library/Audio/Plug-Ins/Components`
  and the ones apps bring, macOS's own effects among them)
- Linux: `~/.vst3`, `/usr/lib64/vst3`, `/usr/lib/vst3`,
  `/usr/local/lib64/vst3`, `/usr/local/lib/vst3`, and `~/.clap`,
  `/usr/lib/clap`, `/usr/local/lib/clap`; for VST2, `~/.vst`, `~/.lxvst`,
  and `vst` and `lxvst` in `/usr/lib64`, `/usr/lib`, `/usr/local/lib64` and
  `/usr/local/lib`

#### Your own plugin folders {#plugin-folders}

Plugins installed somewhere else can still be found: open **Plugin
folders** under the plugin list, press **Add folder…** and pick the folder.
TaperBench looks for plugins again straight away, and keeps looking there
every time (the folder is saved with your settings, not with a project).
The trash can beside a folder stops looking there. The section also lists
the standard folders, greyed out where they aren't on your computer. On the
command line, `taper plugins add-folder FOLDER`, `taper plugins
remove-folder FOLDER` and `taper plugins folders` do the same.

The `TAPERBENCH_PLUGIN_PATH` environment variable also adds folders
(several separated as in `PATH`; the older name `TAPERTOOLS_PLUGIN_PATH` still works); `VST3_PATH`, `CLAP_PATH`, `VST_PATH`
and `LXVST_PATH` work too.

TaperBench loads VST3, CLAP and VST2 plugins only from these folders: a project
that names a plugin anywhere else (say, one from someone else pointing into
the show folder) gets a message instead, so opening a project can't run a
program you didn't install. So add only folders you install plugins into,
not a show folder. Audio Units are always taken from macOS's list
of installed ones, by name, never from a file a project points at. See
[Projects](projects.md).

#### Plugins TaperBench can't use {#plugins-not-found}

- **Effects built into a recording program**, such as REAPER's ReaEQ and
  ReaComp inside REAPER, or Logic's Channel EQ, are part of that program and
  only work inside it. REAPER's free ReaPlugs download is a separate set of
  VST2 plugins, and those do work: point TaperBench at the folder you
  installed them in if it isn't one of the folders above.
- **VST2 instruments and shell plugins**: TaperBench loads VST2 effects. A
  VST2 instrument (a synthesizer) isn't listed, and a "shell" library that
  holds many plugins in one file (as some makers' bundles do) is skipped
  with a note in the log; install those plugins' VST3 version instead.
- **The oldest VST plugins**, from the first version of the format, which
  can only add their sound to what's already in the output instead of
  replacing it, aren't loaded.
- **32-bit plugins** (in `C:\Program Files (x86)`) can't be loaded by
  64-bit TaperBench.

Each plugin is tested in a separate process first, so a broken plugin is
skipped (and listed in the log) instead of crashing TaperBench. **Rescan**
looks again after you install more.

![Plugin folders opened: one folder of your own, Add folder, and the standard folders, greyed out where they aren't on this computer](images/plugin-folders.png)

### Picking a plugin {#picking-plugins}

Open the list of plugins found, choose one and press **Add**. Each name
ends with its maker and format, so a plugin installed as both VST3 and
CLAP shows up twice; either works.

The list has a search box at the top, ready for typing as soon as the
list opens. Type part of a plugin's name, its maker or a kind of effect,
and only the plugins that match stay in the list; every letter you add
narrows it further. Several words narrow it to plugins that match them
all ("riverbend limiter"). **Enter** picks the first plugin left.

**Group by** sorts the list into groups:

- **kind**: the kind of effect each plugin says it is (EQ, Dynamics,
  Reverb, Delay, Restoration, Mastering, Analyzer and so on). TaperBench
  reads this from the categories the plugin reports itself (a VST3
  plugin's sub-categories, a CLAP plugin's features), never from its name,
  so it's only as good as the maker's labelling. A plugin that reports
  more than one kind (a mastering limiter is both Dynamics and Mastering)
  is in each group. Plugins that report no kind, Audio Units among them
  (they say only that they're effects), are under **Other effects**.
- **maker**: the company or person that made it, as the plugin reports it.
- **none**: one list, A to Z.

![The plugin list grouped by kind, with the search box at the top](images/plugin-list-kinds.png)

![Typing "lantern" with the list grouped by maker: only that maker's three plugins are left](images/plugin-list-search.png)

The first time a plugin is added or used after TaperBench starts, it is
also tried out in a separate copy of TaperBench: switched on, given a few
moments of silence, and its settings saved and restored. This takes a
second or two. If the plugin crashes or stops responding there, it isn't
loaded, and a red note says so, instead of the plugin taking TaperBench and
your unsaved work down with it.

### The plugin chain {#plugin-chain}

Plugins run in order from the top. **Up** and **Down** change the order,
the trash can deletes a plugin and its settings, and the tick box beside each one switches it
off (bypass) while keeping it in the chain, to compare with and without.
**Master chain on** switches the whole chain off and on.

When a plugin works on a different number of channels than the recording,
TaperBench bridges the gap: a mono track through a stereo-only plugin is fed
to both of its inputs and its two outputs are mixed back to one; a mono-only
plugin on a stereo track hears only the left channel; a plugin with
fewer outputs than the recording has channels repeats its last output on the
remaining ones. A plugin that has no audio outputs at all isn't loaded.

Some plugins delay the sound they pass on (a limiter that looks ahead, a
linear-phase EQ) and say by how much. TaperBench takes that delay back
out, so the processed show lines up with the original to the sample. When
the delay depends on a setting, TaperBench hands the plugin its settings
and, if the plugin reports a new delay, restarts it before reading the
delay, both when rendering and when playing.

Each track of the mixer can have its own chain too: press its **FX** button
here or in the Editor's mixer. See [FX chains](editor.md#fx-chains).

![A plugin's own window on Linux (Dragonfly Room Reverb), opened from the FX chain](images/plugin-window-linux.png)

### Plugin settings {#plugin-settings}

A plugin opens in **its own window** when you add it, looking
just as it does in other recording programs. **Open plugin window** shows it
again after you close it. The window can go anywhere on the screen, and the
plugin may open more windows of its own. What you change there is heard as
the Editor plays, and is kept with the plugin (all its settings are saved
when you close its window, when removing or moving a plugin in the chain
closes the chain's windows, and when you save the [project](projects.md)).
The FX chain window can be moved outside TaperBench's window too.

A plugin without a window of its own has **Settings** instead: its
controls as plain sliders, with **reset** to go back to the default.
**Settings** also shows up if a plugin's window won't open (on Linux
without X11, say), so it can still be set. A plugin that has a window
doesn't show the sliders: they'd be the same controls as its window,
without the layout its maker designed.

Some formats differ a little:

- A **CLAP** plugin that only makes its own free-standing window (rather
  than drawing inside one TaperBench gives it) opens that window instead.
- An **Audio Unit** without an interface of its own opens in Apple's generic
  view: a slider for each of its controls. Audio Units on a Mac are listed by
  maker and name; the command line shows their ID (three four-letter codes)
  where other plugins show their file.

On Linux, plugin windows are X11 windows; under Wayland they show through
XWayland, as in other recording programs.

## Level {#level}

How loud the result is. Digital audio has a hard ceiling (0 dBFS); anything
pushed past it is chopped off, which sounds like crackly distortion
([clipping](glossary.md#clipping)).

### Normalize {#normalize}

Normalizing raises or lowers the whole show by one amount so it hits a
target:

- **loudness**: set how loud it *sounds*, in [LUFS](glossary.md#lufs). Best
  for listening copies, because it matches how ears work. Common targets:
  -14 LUFS (streaming services), -16 LUFS (portable players, podcasts),
  -23 LUFS (broadcast).
- **sample peak**: set the loudest single sample to a level, for example
  -1 dB.
- **true peak**: like sample peak, but also counts the peaks that appear
  *between* samples when the audio is played or converted to MP3. Safer.
- **off**: leave the level alone.

Loud live recordings often already peak near the maximum, so a loudness
target can ask for more gain than there's room for. Turn on the
[true-peak ceiling](#true-peak-ceiling) to keep peaks safe.

### Normalize each track on its own {#normalize-each-file}

Normally one amount of gain is used for the whole show, which keeps the
difference between quiet and loud songs as it was on the night. Tick **each
track on its own** to normalize every rendered track separately instead,
for unrelated tracks.

### True-peak ceiling {#true-peak-ceiling}

Keeps the peaks from going above this level, measured as
[true peak](glossary.md#true-peak) (dBTP). -1 dBTP is a safe ceiling,
especially if the files will later be turned into MP3s, which can create
new peaks.

### Extra gain {#extra-gain}

Turn everything up or down by a fixed number of decibels, after
normalizing.

### Measuring levels {#measuring-levels}

**Measure levels** shows each of the recording's files' loudness (LUFS),
sample peak and true peak, and the same for the whole show, in the log,
without writing anything. Use it to see where a show stands before choosing
a target.

## Bit depth, sample rate and dither {#output}

These belong to the finished files, so they're on the [Render](render.md)
tab: [bit depth](render.md#bit-depth), [sample rate](render.md#sample-rate)
and [dither](render.md#dither).
