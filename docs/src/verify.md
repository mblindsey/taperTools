# Checksums and checks {#verify-tab}

**Checksums and checks**, on the [Tools](tools.md) tab, checks files before
you share them, or after you download them. [Render](render.md#checksums)
makes .ffp and .md5 files with a show's tracks; this is for checking them,
or making them for files you already have.

## Test files {#test-files}

**Test files (decode + MD5)** reads every file from start to finish to make
sure it plays all the way through. FLAC, WavPack and APE files also store a
fingerprint (an [MD5](glossary.md#checksum)) of their audio when they're
made; TaperTools checks the audio still matches it. A file that fails was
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
checked.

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

Choose a kind and press **Create** to write one checksum file into each
folder of the files being worked on:

| Kind | What it checks | Notes |
| --- | --- | --- |
| **ffp** | The audio inside each FLAC | The etree and Live Music Archive standard. Still matches after tags are edited. FLAC only. |
| **md5** | Each whole file | Common and simple. Changes if the tags change. |
| **st5** | The audio, any lossless format | Same as `shntool hash -m`. |
| **sfv** | Each whole file (CRC32) | Used by some older trading groups. |

Use **ffp** and **md5** for FLAC shows unless your group asks for something
else.

## Verify checksum files {#verify-checksum-files}

**Verify checksum files…** asks you to pick one or more `.ffp`, `.md5`,
`.st5` or `.sfv` files, then checks every file they list. Each line in the
log says **OK**, **FAILED** (the file doesn't match: it's damaged or was
changed) or **FAILED missing** (the file isn't there). Do this with every
show you download before you share it on.

Names are matched regardless of upper and lower case, since checksum files
made on Windows often differ from the files' names only in case. To copy
shows off old CD-Rs and DVDs and check them in one go, use
[Import from disc](import.md).
