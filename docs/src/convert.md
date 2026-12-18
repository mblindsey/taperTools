# Convert {#convert-tab}

*Video: [T1. Convert](videos.md#t01-convert)*

Convert, on the [Tools](tools.md) tab, makes new copies of the Files tab's
files in another format: a standalone job, separate from rendering a show.
The usual jobs:

- **WAV to FLAC** for trading and archiving.
- **FLAC to MP3** (or AAC, Ogg or Opus) for listening on a phone or in the car.

Lossless files (WAV, AIFF, Wave64, CAF, AU, FLAC, WavPack, APE, SHN, TTA
and Apple Lossless in `.m4a`) convert to any format. DSD and lossy files
convert too, but only along the paths in
[What converts to what](#what-converts-to-what). Tags and album art are
copied to the new files, except into WAV and AIFF (kept plain for trading)
and Wave64, CAF and AU (which have no tags TaperBench writes). Your original
files are left as they are.

## What converts to what {#what-converts-to-what}

| From | Converts to | Can be edited? |
| --- | --- | --- |
| **Lossless**: WAV (BWF, RF64), AIFF/AIFF-C, FLAC, ALAC, Wave64, CAF, AU/SND, SHN, WavPack, APE, TTA | Any format: any lossless format, or MP3, AAC (Mac and Windows), Ogg Vorbis or Opus | Yes |
| **DSD**: DSF, DSDIFF (`.dff`), WSD | Lossless PCM only (24-bit, see [DSD](#dsd)) | No: convert it first |
| **Lossy**: MP3, AAC (`.m4a`, `.aac`), Ogg Vorbis, Opus | Another lossy format, or a WAV for listening only | No, never |

Blocked, with the reason shown when you point at the greyed-out format:

- **Lossy to FLAC or any other lossless format.** The detail the lossy
  encoder threw away doesn't come back, and a FLAC made from an MP3 would
  pass for a real lossless copy. The only lossless-looking file a lossy one
  can become is a **listening WAV** (below).
- **Writing DSD, AC3, Sound Designer II or WMA.** TaperBench reads DSD but
  doesn't make it, and doesn't read or write the others.

A **listening WAV** is what you get converting a lossy file to WAV: a
16-bit WAV, named after the format it came from (`song.from-mp3.wav`) and
marked inside as "transcoded from lossy" so that the mark survives a
rename. It's for playing in software that won't take the lossy file. The
[Editor](editor.md#formats), [Render](render.md) and [Upload](upload.md)
refuse it, so it can't end up traded as if it were lossless, and it can
only be converted on to a lossy format.

Lossy files are decoded with their encoder delay and padding removed, so a
converted copy lines up with the original sample for sample (except raw
ADTS `.aac` files, which don't record the delay).

## Output format {#output-format}

**Lossless** formats keep every bit of the original sound. Converting from
one lossless format to another and back gives you exactly what you started
with.

| Format | When to use it |
| --- | --- |
| **FLAC** | The standard for trading live music. About half the size of WAV. |
| WAV, AIFF | Uncompressed. For CD burning or editing software that wants them. |
| Wave64, CAF, AU | Uncompressed too, for software that asks for them: Wave64 (`.w64`) is Sony's WAV for files past 4 GB (Sound Forge, Vegas), CAF is Apple's (Logic, GarageBand) and AU (`.au`) is the old Sun/NeXT format. No size limit in Wave64 or CAF. |
| ALAC | Apple Lossless, in an `.m4a` file. For Apple Music and iPhones, which don't play FLAC everywhere. Holds tags and album art. |
| WavPack, APE, SHN, TTA | Older or less common lossless formats. Use FLAC unless someone asks for these. SHN files get a [seek table](#shn-seek-tables). |

**Lossy** formats throw away detail you're unlikely to hear to make files
much smaller. They're fine for listening, but **never trade or archive
lossy files**, and never convert them back to FLAC: the lost detail doesn't
come back, and the [lossy check](verify.md#check-for-lossy-source) will spot
it.

| Format | When to use it |
| --- | --- |
| MP3 | Plays everywhere. |
| Ogg Vorbis | Open format, a little better than MP3 at the same size. |
| AAC | What Apple Music, iPhones and most phones and cars play best, in an `.m4a` file. **Mac and Windows only** (greyed out elsewhere, with the reason): it's made by the computer's own AAC encoder, Core Audio on a Mac and Media Foundation on Windows, so TaperBench ships none. |
| Opus | The most efficient: sounds good at the smallest sizes. |

Files with more than two channels keep each channel in its place, in
TaperBench and in other players: Apple Lossless and Ogg Vorbis store
channels in their own order (centre first, or left, centre, right), and
TaperBench puts them in that order when it writes and back in WAV order
when it reads. A 6-channel file is taken as 5.1 surround, so in a
6-channel Ogg Vorbis file the fourth channel is the LFE (subwoofer)
channel, which the encoder keeps only the lowest frequencies of. For six
separate microphone tracks, make a lossless copy instead. MP3, AAC and
Opus hold at most two channels.

## DSD {#dsd}

DSD is the 1-bit format of SACDs and of recorders such as the Korg MR-1,
MR-1000 and MR-2000S, the Tascam DA-3000 and Sony's PCM-D100. TaperBench
reads it in all three of the files those recorders write: **DSF** (`.dsf`),
**DSDIFF** (`.dff`, not DST-compressed) and **WSD** (`.wsd`), from DSD64
(2.8 MHz) up to DSD512.

DSD can't be edited, processed or split: there is no way to change 1-bit
audio without converting it. So DSD files are **only converted**, to 24-bit
PCM, and the converted copy is what you open in the Editor, render, encode
to FLAC and trade. Convert straight to FLAC to do both at once.

**DSD becomes** (shown when DSD files are being converted) picks the rate:

| Choice | DSD64 | DSD128 and up |
| --- | --- | --- |
| The usual rate | 88.2 kHz | 176.4 kHz |
| 88.2 kHz | 88.2 kHz | 88.2 kHz |
| 176.4 kHz | 176.4 kHz | 176.4 kHz |

DSD at multiples of 48 kHz becomes 96 or 192 kHz instead. 88.2 kHz keeps
everything up to 30 kHz and is plenty for DSD64; to make CD-quality copies
afterwards, [resample](render.md#sample-rate) the PCM to 44.1 kHz.

How it's converted: the 1-bit stream is low-pass filtered (two linear-phase
filters with about 110 dB of rejection, so DSD's ultrasonic noise doesn't
fold back into the audio) and kept at the new rate, lined up exactly with
the original. Full DSD modulation is digital full scale, so an SACD-level
recording peaks around -6 dBFS: raise it in the Editor if you like.

On the command line: `taper convert -f flac show.dsf`, with
`--dsd-rate 88.2` or `--dsd-rate 176.4` to pick the rate.

## FLAC level {#flac-level}

FLAC is always lossless; the level only decides how hard it works to make
the file small. Level 8 makes slightly smaller files than level 5 and takes
longer to encode. Playback is the same speed either way. **Every level
sounds identical.** 5 is the usual default; 8 is popular for archiving.

## MP3 mode {#mp3-mode}

- **V0** to **V5** are *variable bit rate*: the encoder uses more data for
  complex passages and less for simple ones. **V0** is the highest quality
  and the usual choice; V2 is a good smaller option.
- **320**, **256**, **192** and **128** are fixed bit rates in kilobits per
  second. 320 is the largest and best.

MP3s are written with a "gapless" header, so live tracks play back to back
without a gap in players that support it.

## Vorbis quality {#vorbis-quality}

From -1 (smallest) to 10 (best). 5 or 6 sounds transparent to most people.

## Opus bit rate {#opus-bit-rate}

In kilobits per second. 128 to 160 kbps is very good for music. Opus sounds
good at lower bit rates than MP3.

## AAC bit rate {#aac-bit-rate}

96, 128, 160 or 192 kbps, and 256 kbps on a Mac (Windows' encoder stops
at 192). 192 kbps is very good for music and the default; 256 kbps is what
Apple sells music at. AAC is encoded at 44.1 kHz (from 88.2 or 176.4 kHz
recordings) or 48 kHz (from everything else), in mono or stereo; the
encoder's start-up delay is recorded in the file, so players and TaperBench
line it up with the original. On the command line: `taper convert -f aac
--aac-kbps 256`.

## SHN seek tables {#shn-seek-tables}

A Shorten file can only be played from the start: to jump into the middle,
a player has to decode everything before it. A **seek table** fixes that by
noting, every 100 blocks (about every 0.6 seconds of CD audio), where a player can pick
up. Players such as foobar2000 use it to skip around long `.shn` files.

`shorten` 3.x appends one to every file it makes, and so does TaperBench.
A Shorten file TaperBench writes, table included, is byte for byte the one
`shorten` 3.6.1 writes at its default settings, made by TaperBench's own
code, not `shorten`'s. A table can
also sit in a separate `.skt` file beside the `.shn`, which is how older
circulations often carry them. Players that don't know about tables just
ignore them, and they never change the audio, so a `.st5` (the checksum of
the audio) still matches. A `.md5` of the whole file, the kind usually
passed around with SHN shows, does change when a table is added to or
removed from a file: keep the show's files as they came, or write a
separate `.skt` (`taper skt add --skt`), which leaves the `.shn` untouched.

On the command line:

- `taper skt add FILES` makes a table and appends it (like `shorten -k`),
  replacing any that is there. `--skt` writes a `.skt` file instead (like
  `shorten -s`).
- `taper skt check FILES` checks each file's table against its audio.
  [Test files](verify.md#test-files) does this too.
- `taper skt remove FILES` takes tables off, appended or `.skt` (like
  `shorten -e`).
- `taper convert -f shn --no-seek-table` writes SHN files without one.

## Checksums {#checksums}

Tick these to write checksum files into each output folder as the files are
converted:

- **.ffp**: a FLAC fingerprint. Lists a fingerprint of each file's
  *audio*, so anyone can check the music is unchanged even if the tags are
  edited. This is what etree and the Live Music Archive expect. FLAC only:
  the box is shown only when the output format is FLAC.
- **.md5**: a checksum of each *whole file*. Lets people check their download
  is complete and undamaged.

More about checksums on the [Verify](verify.md#checksum-files) page.

## Replace existing files {#replace-existing-files}

When ticked, a file that already exists where a new file would go is
replaced. When off, existing files are left alone.

Either way, each new file is written under a hidden temporary name in the
output folder and only then moved into place, so a failed or stopped
conversion never leaves half a file. When replacing is off, the move never
replaces a file, even one another program or another computer put there
while the conversion ran. Most disks and shares can promise that in one
step. A few can't, such as SMB shares and FAT cards on a Mac, and
some shares mounted through FUSE on Linux (sshfs, for example). On a local
card the file is then moved over a placeholder TaperBench creates first; on
a network share, where another computer could swap that placeholder, the
file is copied into it instead, which takes longer (the file crosses the
network twice). The catch with that copy: if the computer crashes or loses
power during it, a partly copied file can be left under the final name, so
check the folder (or verify its checksums) after a crash. If the copy fails
any other way, the placeholder is removed. If the output folder itself is
moved or replaced while a file is being written (for a link to another
folder, say), the file isn't saved and you get an error saying so. On
Windows that's caught only if the folder is still moved or replaced when
the file is finished, and not at all on volumes whose full path Windows
can't look up (some RAM disks, VirtualBox shared folders). The temporary
file keeps a random name, so nothing can be set up in advance to catch its
writes. On Linux the file is written through the handle TaperBench opened
it with, wherever its folder goes. On a Mac and on Windows, copies,
settings and projects are written that way too, but the audio encoders
write by the file's path, so a folder swapped while they write can send
their writes elsewhere before the file is refused. Output folders you may
write in but not open (drop folders) work too.

## Output folder {#output-folder}

Where the new files go. Out of the box, each new file is written next to the
file it was made from. **Choose…** picks a folder for all of them, and
**Reset** goes back to "next to each file".

[Fix SBEs](fix-sbes.md) writes in this section's format, into its own
folder. [Render](render.md) has its own format settings.
