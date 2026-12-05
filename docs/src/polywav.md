# Polywav ISO tracks {#polywav-tab}

Multitrack recorders (Sound Devices, Zoom F-series, Tascam and others) can
record every input into a single WAV file, called a **polywav**. An 8-input
recorder makes one 8-channel file. Most players and editors only understand
stereo, so you'll usually want to pull out the channels you need: for
example, channels 1 and 2 from your microphones and 7 and 8 from a soundboard
feed.

A file holding one input on its own is called an **ISO track** (isolated
track).

## Choosing a file {#choosing-a-file}

The drop-down lists the WAV files on the [Files](files.md) tab that have more
than two channels. Add your recorder's files there first.

## Channels and levels {#channels-and-levels}

**Read channels and levels** shows one row per channel with:

- **Track name**: the name you gave the input on the recorder, if it saved
  one (from the file's iXML data).
- **Peak dBFS**: the loudest moment on that channel. dBFS means decibels
  below *full scale*, the loudest a digital file can go. 0 dBFS means the
  channel hit the maximum and may have [clipped](glossary.md#clipping);
  -6 to -12 is healthy for a live recording.
- **RMS dBFS**: the average level. A channel far quieter than the rest
  (say -70) is probably an input with nothing plugged in.

## Exporting {#exporting}

Tick the channels you want (**All** and **None** help), then choose:

- **one mono file per channel**: each ticked channel becomes its own file.
- **one file with these channels**: the ticked channels are written together,
  for example two microphone channels as one stereo file.

**Export ISO tracks** writes them using the [Convert](convert.md) tab's
format and output folder. 32-bit float recordings stay float in WAV, AIFF and
WavPack.

## Processing channels {#processing-channels}

**Use in Process tab** puts the ticked channel numbers in the
[Process](process.md#channels) tab's Channels box and takes you there, so you
can fade, EQ and normalize just those channels, or mix them with the
[track mixer](process.md#track-mixer).
