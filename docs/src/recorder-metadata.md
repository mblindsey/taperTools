# Recorder metadata and timecode {#recorder-metadata}

Field recorders write more into a WAV file than the audio: which recorder
made it, when the take started, the timecode, the names of the inputs, and
the marks you dropped with the mark button. TaperBench reads all of it,
shows it on [Show info](show-info.md#recorder), and keeps it in the files
you make, adjusted for each track.

## What recorders write {#what-recorders-write}

- **Broadcast WAV (`bext`)**, the EBU's standard (EBU Tech 3285), written
  by Sound Devices, Zoom, Tascam, Sony and most other field recorders: a
  description (often the recorder's settings, as lines like
  `zSPEED=29.970DF`), the recorder's name (*originator*) and its own
  reference for the file, the date and time the take started, the **time
  reference**, a UMID (a unique ID for the take), loudness figures, and a
  **coding history**: one line per step the audio has been through, such as
  `A=PCM,F=48000,W=24,M=stereo,T=ZOOM F6`.
- **iXML**, a standard many recorders write alongside `bext`: project,
  scene, take, tape and notes, the **timecode rate**, and a name for each
  input (the [polywav](polywav.md) track names).
- **Marks**: the `cue` chunk with the labels of a `LIST` chunk, one per
  press of the recorder's mark button. Tapers often press it between songs.
- **RF64 (or BW64)**: the same file with 64-bit sizes, for takes over 4 GB.
  See [RF64](glossary.md#rf64).

## Timecode {#timecode}

Timecode is a clock written into a recording, as `hours:minutes:seconds:frames`,
so audio and video recorded at the same time can be lined up. In a
Broadcast WAV it's the **time reference**: the take's first sample counted as
samples since midnight. iXML adds the **frame rate** (24, 25, 29.97,
30 frames a second...) and whether it counts **drop-frame**, the 29.97 fps
convention that skips frame numbers `00` and `01` at each minute (except
every tenth) so the timecode keeps up with the clock. Drop-frame timecode is
written with a `;` before the frames: `20:14:03;02`.

If you only work with audio, timecode tells you when each track was
recorded. If you or someone you trade with syncs your audio to video shot at
the same show, it's what lines the two up, so it has to stay right:

- **Every track gets its own time reference.** Split a show into tracks and
  each track's timecode is where it starts in the show, to the sample, not
  the time the whole take started. Trimming the head, padding the start with
  silence, or joining the parts a recorder split back together does the same.
- **Changing the sample rate keeps the time.** The time reference counts
  samples, so at 44.1 kHz it's counted in 44.1 kHz samples: the time stays
  the same.

Without an iXML frame rate, TaperBench shows the time reference as a time of
day (`20:14:03.000`) instead of timecode.

## What TaperBench keeps {#what-is-kept}

| Output | Recorder metadata |
|---|---|
| FLAC (Render, Convert, `taper encode`, split...) | Kept, always |
| WAV | Left out unless you ask: Render's **Keep recorder metadata (BWF)** box, or `--keep-meta all` |
| Other formats | Left out: they have nowhere to keep it |
| Strip, Fix SBEs | Left out: those are for plain WAVs |

**FLAC** keeps the WAV's chunks the way the reference `flac` program does
with `--keep-foreign-metadata`, so they survive any tag editor, and
`flac -d --keep-foreign-metadata` (or TaperBench, decoding to WAV with
`--keep-meta all`) gives you a Broadcast WAV back. Players ignore them.

**WAV** output is a plain 44-byte-header WAV unless you ask, because that is
what shntool, CD burners and many trading tools expect, and what traders
check against. Asked, it is a Broadcast WAV with the `bext`, iXML and marks;
and past 4 GB it becomes RF64 rather than failing.

What changes on the way:

- **Time reference and marks** move with each track, as above. A track keeps
  only the marks inside it.
- **Coding history** gets a line saying what TaperBench wrote, such as
  `A=PCM,F=44100,W=16,M=stereo,T=TaperBench 0.1.7`, when the audio was
  changed (processing, a new sample rate or bit depth). Cutting tracks
  doesn't change the audio, so it adds no line.
- **The UMID** names the original take, so it stays only on a whole,
  unchanged copy (converting a WAV to FLAC). **Loudness figures** stay only
  when the audio is unchanged.
- **Track names** (iXML) stay when the channels are the recording's own,
  and name just the channels you kept when you pick some (polywav ISO
  tracks, or channels picked for Render). Mixing drops them.
- Everything else the recorder wrote (`LIST` info, `axml` and so on) stays on
  a whole, unchanged copy only.

## Where you see it {#where-you-see-it}

- **[Show info](show-info.md#recorder)** lists it under **From the
  recorder**, fills the **Date** from it when the tags and file name don't
  give one, and **Add to notes** puts the recorder and start time in the info
  file.
- **[Editor](editor.md#recorder-marks)**: the recorder's marks are offered as
  suggested splits, to hear and accept.
- **`taper info FILES`** prints it after the file's details.

## On the command line {#command-line}

`convert`, `encode`, `decode`, `join`, `split`, `trim`, `pad`, `resample`,
`deemph`, `dc`, `repair`, `process`, `fix` and `rip` take
`--keep-meta drop|flac|all`: `flac` (the default) keeps it in FLAC output
only, `all` in WAV output too, `drop` nowhere. `taper strip` always drops
it. `taper render` takes it from the project: FLAC tracks always keep it,
and WAV tracks are Broadcast WAVs when the project has **Keep recorder
metadata (BWF)** ticked on [Render](render.md#recorder-metadata).

```sh
taper info take007.wav                         # what the recorder wrote
taper split take007.wav --cue show.cue -f flac  # each track with its own timecode
taper split take007.wav --cue show.cue --keep-meta all  # Broadcast WAV tracks
```
