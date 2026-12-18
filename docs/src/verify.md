# Checksums and checks {#verify-tab}

*Video: [T2. Checksums and checks](videos.md#t02-checks)*

**Checksums and checks**, on the [Tools](tools.md) tab, checks files before
you share them, or after you download them. [Render](render.md#checksums)
makes .ffp and .md5 files with a show's tracks; this is for checking them,
or making them for files you already have.

## Test files {#test-files}

**Test files (decode + MD5)** reads every file from start to finish to make
sure it plays all the way through. FLAC, WavPack and APE files also store a
fingerprint (an [MD5](glossary.md#checksum)) of their audio when they're
made; TaperBench checks the audio still matches it. A file that fails was
damaged in copying or downloading: get it again from the source. A SHN
file's [seek table](convert.md#shn-seek-tables) is checked against its audio
too: a table that doesn't match makes players jump to the wrong place, and
`taper skt add` makes a new one.

"Decoded cleanly (no stored MD5)" means the file played through but has no
fingerprint to compare against, which is normal for some older encoders.

A *hybrid* WavPack file is a lossy `.wv` plus a `.wvc` correction file
that makes it lossless again. With the `.wvc` beside it (same name), the
pair is tested like any lossless file. Without it, the file is reported as
**lossy** (`LOSSY` from `taper test`) rather than damaged: only the lossy
part is there, and the stored MD5 is of the lossless audio, so it can't be
checked. Convert, Render, the Editor and the other tools refuse such a
file, so it never becomes a FLAC that looks lossless: put its `.wvc`
beside it first. A `.wvc` that belongs to another file, or a damaged
block, stops them with an error too.

## Check for lossy source {#check-for-lossy-source}

MP3 and other lossy encoders throw away the highest frequencies, which
leaves a sharp "brick wall" cut-off in the sound, typically at 16 to 19 kHz.
Converting an MP3 to WAV or FLAC doesn't bring that back, so a FLAC with a
brick wall was almost certainly made from an MP3. Trading communities treat
these as fakes.

**Check for lossy source** looks for that cut-off. Files that look suspicious
are marked **LOSSY?** in red in the log, with the cut-off frequency and the
kind of encoder that usually leaves it. Files marked **OK** have content
reaching higher.

It's a strong hint, not proof: a recording made with a lowpass filter, or of
music with little high-frequency content, can look similar. Listen and check
the lineage before accusing anyone.

## Checksum files {#checksum-files}

A checksum is a short fingerprint calculated from a file. If even one bit of
the file changes, the checksum changes. Traders include checksum files with
every show so that anyone can check their copy is perfect.

Under **Make checksum files**, choose a **Kind** and press **Create, one
per folder** to write one checksum file into each folder of the files being
worked on. The kind is only for making checksum files: checking reads any
kind.

| Kind | What it checks | Notes |
| --- | --- | --- |
| **ffp** | The audio inside each FLAC | The etree and Live Music Archive standard. Still matches after tags are edited. FLAC only. |
| **md5** | Each whole file | Common and simple. Changes if the tags change. |
| **st5** | The audio, any lossless format | Same as `shntool hash -m`. |
| **sfv** | Each whole file (CRC32) | Used by some older trading groups. |

Use **ffp** and **md5** for FLAC shows unless your group asks for something
else.

## Check files against their checksum files {#verify-checksum-files}

Do this with every show you download before you share it on. There are
three ways to start, and each starts checking at once:

- **Choose checksum files…** asks you to pick one or more `.ffp`, `.md5`,
  `.st5` or `.sfv` files.
- **Choose a show folder…** asks for a folder and checks every checksum
  file in it, and in its disc folders (`d1`, `d2`…) too.
- **These files' folders** checks the checksum files in the folders of
  the files on the [Files](files.md) tab (the ticked ones, or all).

You can also drop checksum files on the window, or use **Verify checksums**
in the [right-click menus](right-click.md).

The results show right under the buttons:

![Checksums and checks: a show's .ffp and .md5 checked, with two tracks failing](images/tools-verify-checksums.png)

The first line sums it up: how many files were checked and whether they
all match. Below it, each checksum file has a list with a line for every
file it names:

- **OK**: the file matches. It's exactly as it was when the checksum file
  was made.
- **FAILED, doesn't match**: the file is damaged, or was changed after the
  checksum file was made. Get it again from the source. With an `.md5`
  (or `.sfv`), editing a file's tags also changes it. An `.ffp` match means
  only that the fingerprint saved in the FLAC's header matches the list,
  so a FLAC that fails the `.md5` but passes the `.ffp` may have had only
  its tags changed, or may be damaged: run **Test files (decode + MD5)**
  before accepting its audio or throwing away the original.
  ([Import from disc](import.md) decodes every FLAC it checks by `.ffp`.)
- **FAILED, missing**: the checksum file names a file that isn't in the
  folder.
- **FAILED, line N isn't a checksum line**: a line of the checksum file
  is cut short or damaged, so the file it was for wasn't checked.

A checksum file that can't be read at all (empty, or not a checksum file)
is listed as "couldn't be read". The same results go to the log too, with
a summary line for each checksum file. The next check replaces them.

Names are matched regardless of upper and lower case, since checksum files
made on Windows often differ from the files' names only in case. To copy
shows off old CD-Rs and DVDs and check them in one go, use
[Import from disc](import.md).
