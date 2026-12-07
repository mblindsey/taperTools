# Record {#record-tab}

The Record tab records a show straight from an audio interface plugged into
your computer, like a field recorder would: pick the inputs, set the
levels, press **Record**. The take is saved as WAV files as it goes, and
when you stop it lands in the [Files](files.md) list, ready to open in the
[Editor](editor.md).

![The Record tab: four inputs with live meters, recording a polywav take](images/record-tab.png)

## Choosing the input {#choosing-the-input}

**Audio interface** lists every input device your computer has, with how
many inputs each one offers. Plug the interface in (and switch it on)
before opening TaperTools, or press **Refresh** afterwards.

- **macOS**: the first time, macOS asks whether TaperTools may use the
  microphone. Say **OK**: that is how macOS names every audio input. If
  you said no, turn it on again in **System Settings › Privacy & Security
  › Microphone**.
- **Windows**: TaperTools records through Windows' own audio system
  (WASAPI), so the interface's normal Windows driver is used. ASIO isn't
  supported yet. In **Settings › Privacy › Microphone**, let desktop apps
  use the microphone.
- **Linux**: TaperTools records through ALSA, which PipeWire and
  PulseAudio systems also provide. Pick the interface itself (its own
  name) rather than "default" for the most direct path. Software devices
  such as "default" can open any number of inputs, so they get an
  **Inputs** choice (two at first).

## Sample rate and bit depth {#sample-rate-and-bit-depth}

**Sample rate** lists the rates the interface supports. 48 kHz is the usual
choice for live taping, 44.1 kHz if the show is only ever going to CD,
96 kHz or more for hi-res releases. See
[sample rate](glossary.md#sample-rate).

**Bit depth** is the file's format, chosen separately from what the
interface sends (shown under the meters, for example "32-bit integer"):

- **24-bit** is the usual choice. It has so much room that you can keep
  peaks well below full scale and lose nothing. A 24-bit interface is copied
  into the file exactly.
- **32-bit float** can't clip in the file: an interface that sends float
  audio (some do) keeps peaks above full scale, and you can bring them down
  later. Files are a third bigger than 24-bit.
- **16-bit** makes the smallest files. Samples are rounded, with no dither,
  so record at 24-bit if you can and let [Render](render.md) make the
  16-bit copies.

## Inputs and meters {#inputs-and-meters}

Every input of the interface has a strip: its peak level, a meter, a tick
box and a name. **Tick the inputs to record.** One ticked input makes a
mono file, two a stereo file, and three or more one multitrack
[polywav](polywav.md) file with a track per input, in the order of the
inputs. **All** and **None** tick or untick every input.

Give each input a name (such as "AKG L" or "SBD R"). The names are saved in
the file's iXML chunk, as field recorders do, and the Editor's mixer, the
[polywav list](polywav.md#channels-and-levels) and other audio software
show them.

The line under the strips says how many inputs you're recording, in what
kind of file, and how much disk an hour takes.

## Setting levels {#setting-levels}

Press **Show levels** to open the interface and watch every input's level
without recording anything. The meters show the level as the interface
sends it, in dB below full scale (dBFS): the bar jumps up with each peak
and falls back slowly.

- Aim for the loudest moments to peak around **-12 to -6**. At 24-bit
  there's no need to go hotter.
- The number above each meter is the highest peak since you last cleared
  it, in red once it reaches full scale.
- The light at the top of each meter comes on when the input clips (three
  samples in a row at full scale, or any over), and stays on until you
  click the meter, so a clip that flashed past isn't missed.

Clicking a meter or its number clears both. Change the gain on the
interface or preamp: TaperTools records exactly what the interface sends.
**Hide levels** closes the interface again.

## Recording {#recording}

Press **Record** to start a take. The clock shows how long it has been
recording, and beside it the size so far, how many files and how many
markers. While recording, the settings above are locked; the meters keep
running.

You can switch to any other tab while recording (to fill in
[Show info](show-info.md), say). The tab bar shows a red **REC** clock;
click it to come back. Press **Stop** to finish the take. If you close
the window while recording, TaperTools asks first, and **Stop and quit**
finishes the files before it closes.

## Markers {#markers}

Press **Add marker**, or **S** or **M** on the keyboard, to drop a marker at
the current moment: a set break, the start of a song you'll want to find
again. When you open the take in the Editor, every marker is a split.
They're also saved next to the take as `name-markers.txt`, one time per
line (`minutes:seconds.milliseconds`), the form
`taper split --points` and `taper render --points` read.

## Files and splitting {#files-and-splitting}

**Save in** is the folder takes go in (at first, a `TaperTools Recordings`
folder in your Music folder, or your home folder if there's no Music
folder). Choose a fast disk inside the computer or
plugged into it, with plenty of space. Network folders and cloud-synced
folders are best avoided while recording.

**Take name** is the file name. Leave it empty and each take is named from
the date and time it started, such as `rec-2026-12-06_2104.wav`.
TaperTools never overwrites a file: if a take of that name exists, it asks
you for another name.

**Start a new file every** works like a field recorder:

- **2 GB** (the default): a new file just before 2 GB, which every program,
  disk format and older tool can handle. At 48 kHz / 24-bit stereo that is
  about every 2 hours.
- **4 GB**: a new file just before 4 GB, the most a WAV file can hold.
- **never**: one file however long the take. Past 4 GB it becomes an
  [RF64](glossary.md#rf64) file, which TaperTools and most audio software
  read, but some older tools don't.

The files of one take are `name.wav`, `name_part02.wav`, `name_part03.wav`
and so on, with no gap between them. The [Files](files.md) tab joins them
back into one recording, just as it does a recorder's parts.

Each file is a standard WAV (Broadcast Wave) with the take's start date and
time in its `bext` chunk and the input names in its `iXML` chunk.

## Disk space {#disk-space}

Under the file settings, TaperTools shows the free space on the disk and
about how long you can record at the current settings: in orange under an
hour, in red under ten minutes. It keeps checking while you record. When
less than 30 seconds of space is left, the take **stops by itself** with
its files properly finished (rather than the disk filling up mid-write),
and says why.

## Dropouts {#dropouts}

Audio from the interface waits in a buffer of about ten seconds before it's
written to disk. If the disk can't keep up for longer than that (a busy or
failing drive, a sleeping USB disk, a network folder), the audio that
doesn't fit is lost. TaperTools counts it and shows a red **Dropouts** line
with how much was lost, and warns earlier when the buffer is more than half
full. It also warns if no audio arrives from the interface at all (a
cable pulled, the interface switched off). If the interface goes away
completely, the take stops and everything up to then is kept.

## If the computer crashes {#crash-safety}

Every two seconds TaperTools brings the file's header up to date and asks
the system to put everything on the disk. So if the computer crashes, the
power goes or the disk is unplugged, the WAV file is still a valid,
playable file holding everything up to a couple of seconds before.

While a take is recording, a small `name.recording` file sits next to it.
If it's still there when you next open the Record tab, TaperTools says the
take was interrupted and offers **Recover**, which repairs the take's files
to include everything that reached the disk (often right up to the crash)
and adds them to the Files list.

## After recording {#after-recording}

When you stop, the take is added to the [Files](files.md) list, and
**Last take** shows its files. **Open in the Editor** opens it there with
its markers as splits. From there it's the same as any other show: the
[Editor](editor.md), then [Render](render.md) and [Upload](upload.md).
