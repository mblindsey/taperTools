# Convert {#convert-tab}

Convert, on the [Tools](tools.md) tab, makes new copies of the Files tab's
files in another format: a standalone job, separate from rendering a show.
The usual jobs:

- **WAV to FLAC** for trading and archiving.
- **FLAC to MP3** (or Ogg or Opus) for listening on a phone or in the car.

Only lossless files (WAV, AIFF, Wave64, CAF, AU, FLAC, WavPack, APE, SHN,
TTA, and Apple Lossless in `.m4a`) can be converted. Tags and album art are
copied to the new files, except into WAV and AIFF (kept plain for trading)
and Wave64, CAF and AU (which have no tags TaperTools writes). Your original
files are left as they are.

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
| Opus | The most efficient: sounds good at the smallest sizes. |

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

## SHN seek tables {#shn-seek-tables}

A Shorten file can only be played from the start: to jump into the middle,
a player has to decode everything before it. A **seek table** fixes that by
noting, every 100 blocks (about every 0.6 seconds of CD audio), where a player can pick
up. Players such as foobar2000 use it to skip around long `.shn` files.

`shorten` 3.x appends one to every file it makes, and so does TaperTools.
The tables are byte for byte the ones `shorten` 3.6.1 writes, made by
TaperTools' own code, not `shorten`'s. A table can
also sit in a separate `.skt` file beside the `.shn`, which is how older
circulations often carry them. Players that don't know about tables just
ignore them, and they never change the audio or its checksums (`.st5`,
`.md5` of the audio).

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

## Output folder {#output-folder}

Where the new files go. Out of the box, each new file is written next to the
file it was made from. **Choose…** picks a folder for all of them, and
**Reset** goes back to "next to each file".

[Fix SBEs](fix-sbes.md) writes in this section's format, into its own
folder. [Render](render.md) has its own format settings.
