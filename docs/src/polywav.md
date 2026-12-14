# Polywav files {#polywav-tab}

*Video: [W2. Multitrack: polywav and recorder details](videos.md#w02-polywav)*

Multitrack recorders (Sound Devices, Zoom F-series, Tascam and others) can
record every input into a single WAV file, called a **polywav**. An 8-input
recorder makes one 8-channel file. Most players and editors only understand
stereo, so you'll usually want to pull out the channels you need: for
example, channels 1 and 2 from your microphones and 7 and 8 from a soundboard
feed.

A file holding one input on its own is called an **ISO track** (isolated
track).

## Choosing a file {#choosing-a-file}

When the [Files](files.md) list holds a WAV with more than two channels, a
**Polywav channels** panel appears at the bottom of the Files tab. Its
drop-down lists those files.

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

**ISO tracks as** FLAC or WAV, and **ISO folder** (next to the file unless
you choose one), set how **Export ISO tracks** writes them. 32-bit float
recordings need WAV: FLAC holds up to 24 bits.

FLAC ISO tracks keep the polywav's [recorder metadata](recorder-metadata.md):
the same timecode as the take, so they still line up with each other and
with video, and an iXML track list naming just the channels each file holds.

## Editing channels {#processing-channels}

**Edit these channels in the Editor** opens the polywav in the
[Editor](editor.md) with only the ticked channels, each in its own lane.
Mix them with the [track mixer](process.md#track-mixer), process them and
[render](render.md) the show from them. If the recorder split the polywav at
its size limit (a polywav gets there sooner than a stereo file, since it
holds every channel), its other parts come along, joined end to end. Nothing is
written until you render, and the polywav itself is never changed.

This is the quicker way to work on a pair of ISO tracks: there's no
export to wait for and no extra files to clear up afterwards. Either way,
the info file's **Recorded @** line names the poly WAV and the ISO tracks
you used, for example `WAV (BWF), 32-bit float / 48 kHz, 4-track poly
WAV, ISO tracks 3 (Ch1) and 4 (Ch2) as L/R` (see
[Show details](show-info.md#show-details)). For exported ISO files that
needs the poly WAV left beside them.
