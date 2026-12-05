# Process {#process-tab}

The Process tab changes the sound: fades, balancing channels, EQ, plugins,
loudness, and the bit depth and sample rate of the result. It treats the
files you're working on as **one show, in list order**: the fade in goes on
the first file, the fade out on the last, and loudness is set for the whole
set at once (unless you ask otherwise).

Nothing happens until you press **Process**, and **your original files are
never changed**: new copies are written with `-processed` added to the
names. You can hear most of these settings before writing anything with
[Hear Process tab settings](editor.md#hear-process-settings) in the Editor.

Roughly, the steps run in the order this page lists them: channels and the
track mixer first, then EQ and plugins, fades, the level, and last the
conversion to the output bit depth (with dither). Normalization measures the
sound after the EQ and fades, so the level it picks is what you get.

## Fades {#fades}

A **fade in** brings the sound up from silence at the start; a **fade out**
takes it down to silence at the end. They soften an abrupt start or trim
off the crowd noise and walk-out music at the end of a show. Tick **Fade in
first track over** and/or **Fade out last track over**, and set how many
seconds each takes. 2 to 5 seconds is typical for a fade in, 5 to 15 for a
fade out.

### Fade curve {#fade-curve}

The shape of the fade. **linear** changes the level evenly, which can sound
abrupt at the quiet end. **sine** and **log** follow how our ears hear
loudness and usually sound smoother.

## Track mixer {#track-mixer}

**Split channels into tracks** treats each channel (each microphone or
input) as its own track, like the channel strips on a mixing desk. After
pressing **Make tracks** you get one row per channel, and the tracks are
mixed back to stereo (or to one channel with **mono output**). This is how
you:

- balance two pairs of mics, or the left and right of a pair;
- make a **matrix**: mix an audience recording with a soundboard feed;
- leave out a bad channel.

The same settings apply to every file in the set.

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

### Combining files {#combining-files}

**Combine the files into one** reads the files you're working on side by
side, as channels of one recording, instead of one after another. Use it
when a recorder wrote separate files for each input (for example `L.wav` and
`R.wav`), or to line up an audience recording with a soundboard recording.
One output file is written. The files should start at the same moment.

## Stereo width {#stereo-width}

Makes the stereo image narrower or wider. **0** folds it to mono, **1**
leaves it as recorded, and above 1 spreads it wider. Values up to about 1.3
can open up a narrow recording; much more starts to sound unnatural.

**Recenter stereo** pulls a recording that leans to one side back to the
middle. It's set up on the Editor tab, where you can hear it as you change
it: see [Recenter stereo](editor.md#recenter). When it's on, files processed
here are recentered too, after the track mixer and before the stereo width.

## EQ {#eq}

EQ (equalization) turns ranges of frequencies up or down, like the bass and
treble knobs on a stereo but more precise. Common live-taping uses:

- remove low rumble from the stage, wind or handling: a
  [rumble filter](#rumble-filter);
- tame boomy bass in a venue: cut a few dB around 100-200 Hz;
- soften harsh cymbals or a shrill PA: cut a little around 3-6 kHz;
- bring out vocals: boost a little around 1-3 kHz.

**+ band** adds a band, and each band's row has its settings and a
**Remove** button. When there are bands, a graph shows the combined effect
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

## Plugins (VST3) {#plugins}

Plugins are add-on effects (compressors, de-noisers, reverbs, EQs) made by
other companies, in the **VST3** format that most audio software uses. You
can add them to the processing chain. They run after the EQ, on every file.

### Finding plugins {#finding-plugins}

**Find plugins** looks in the standard plugin folders:

- Windows: `C:\Program Files\Common Files\VST3`
- macOS: `/Library/Audio/Plug-Ins/VST3` and `~/Library/Audio/Plug-Ins/VST3`
- Linux: `~/.vst3`, `/usr/lib/vst3` and `/usr/local/lib/vst3`

Each plugin is tested in a separate process first, so a broken plugin is
skipped (and listed in the log) instead of crashing TaperTools. Choose one
from the list and press **Add**. **Rescan** looks again after you install
more.

The first time a plugin is added or used after TaperTools starts, it is
also tried out in a separate copy of TaperTools: switched on, given a few
moments of silence, and its settings saved and restored. This takes a
second or two. If the plugin crashes or stops responding there, it isn't
loaded, and a red note says so, instead of the plugin taking TaperTools and
your unsaved work down with it.

### The plugin chain {#plugin-chain}

Plugins run in order from the top. **Up** and **Down** change the order,
**Remove** takes a plugin out, and the tick box beside each one switches it
off (bypass) while keeping it in the chain, to compare with and without.
**Master chain on** switches the whole chain off and on.

Each track of the mixer can have its own chain too: press its **FX** button
here or in the Editor's mixer. See [FX chains](editor.md#fx-chains).

### Plugin settings {#plugin-settings}

On a Mac, a plugin opens in **its own window** when you add it, looking
just as it does in other recording programs. **Open plugin window** shows it
again after you close it. The window can go anywhere on the screen, and the
plugin may open more windows of its own. What you change there is heard as
the Editor plays, and is kept with the plugin (all its settings are saved
when you close its window). The FX chain window can be moved outside
TaperTools' window too.

**Settings** under a plugin shows its controls as plain sliders, with
**reset** to go back to the default. On Windows and Linux, and for plugins
without a window of their own, that is how they're set for now.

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

### Normalize each file on its own {#normalize-each-file}

Normally one amount of gain is used for the whole set, which keeps the
difference between quiet and loud songs as it was on the night. Tick **each
file on its own** to normalize every file separately instead, for
unrelated tracks.

### True-peak ceiling {#true-peak-ceiling}

Keeps the peaks from going above this level, measured as
[true peak](glossary.md#true-peak) (dBTP). -1 dBTP is a safe ceiling,
especially if the files will later be turned into MP3s, which can create
new peaks.

### Extra gain {#extra-gain}

Turn everything up or down by a fixed number of decibels, after
normalizing.

### Measuring levels {#measuring-levels}

**Measure levels** shows each file's loudness (LUFS), sample peak and true
peak, and the same for the whole set, without writing anything. Use it to
see where a show stands before choosing a target.

## Output {#output}

What the processed files are written as. Out of the box each file is written
next to the original, in its own format. Tick **Write in the Convert tab's
format and folder** to use the [Convert](convert.md) tab's settings instead.

### Bit depth {#bit-depth}

How many bits each sample uses, which sets how quiet the quietest detail can
be. **16** is CD quality, **24** is what most recorders use, **32** is
32-bit whole numbers and **32f** is 32-bit floating point. **same** keeps
each file's own. See [bit depth](glossary.md#bit-depth).

### Dither {#dither}

When you reduce bit depth (24 to 16), the quietest details are rounded off,
which can make fade-outs and quiet passages sound grainy. Dither adds a tiny
amount of noise first, which turns that graininess into a smooth, far quieter
hiss you'll almost never notice.

- **tpdf**: the safe, standard choice.
- **shaped**: moves the noise up above 15 kHz, where ears are least
  sensitive (for 44.1 and 48 kHz).
- **rpdf**: a lighter, older kind. Rarely the best choice.
- **none**: plain rounding. Only for special cases.

Dither is only used when going to 16 or 24 bits.

### Sample rate {#sample-rate}

Samples per second. **44100 Hz** is CD, **48000 Hz** is video and most
recorders, and 88.2, 96 kHz and up are "high resolution". **same** keeps
each file's own. Convert to 44100 Hz for CD. See
[sample rate](glossary.md#sample-rate).

### Channels {#channels}

Which channels to keep, by number, separated by commas: `7,8` keeps one pair
from an 8-channel file. Leave it as **all** to keep every channel. The
[Polywav](polywav.md#processing-channels) tab can fill this in.
