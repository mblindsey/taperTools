# Glossary {#glossary}

Plain-English meanings of the audio words used in TaperTools.

## Bit depth {#bit-depth}

How many bits describe each sample. More bits means quieter detail can be
captured below the loudest sound. **16-bit** (CD) covers about 96 dB, plenty
for listening. **24-bit** (most recorders) covers about 144 dB, which gives
you room to record at a safe level and adjust later. **32-bit float** can
hold sounds far louder than full scale without clipping, so the level can be
fixed afterwards. Reducing bit depth should be done with
[dither](#dither).

## C2 error pointers {#c2}

A CD drive's own flags for bytes it couldn't correct after the disc's
built-in error correction. They are an early sign of a scratched disc or a
CD-R whose dye is fading. TaperTools re-reads flagged sectors when
[ripping](rip.md#c2-error-pointers).

## CD-Text {#cd-text}

Album, performer and track titles written onto a CD itself, usually by
the CD burner. TaperTools uses them to [name and tag a rip](rip.md#cd-text).

## Checksum {#checksum}

A short code calculated from a file's contents (MD5, CRC32 and others). If
the file changes by even one bit, the checksum changes. Checksum files
(`.md5`, `.ffp`, `.st5`, `.sfv`) let anyone confirm their copy is perfect.
See [Verify](verify.md#checksum-files).

## Clipping {#clipping}

Digital audio can't go louder than its maximum (0 dBFS, "full scale").
Sound pushed past it gets its peaks chopped flat, which sounds like crackling or harsh
distortion. Clipping in a recording can't really be undone, so record with
headroom (peaks around -6 to -12 dBFS) and use a
[true-peak ceiling](process.md#true-peak-ceiling) when raising the level.

## DAO and TAO {#dao-tao}

Two ways of burning a CD. **Disc-at-once** (DAO) writes the whole disc in
one go, so tracks run into each other with no gap: the way to burn a live
show. **Track-at-once** (TAO) writes each track separately, with a
2-second gap before every one. See [gaps when ripping](rip.md#gaps-and-hidden-tracks);
[Burn a CD](burn.md) always burns disc-at-once.

## Decibel (dB) {#decibel}

The unit for level differences. It follows how ears hear: +6 dB is about
double the signal level, +10 dB sounds roughly twice as loud, and 1 dB is
about the smallest change most people notice. **dBFS** is decibels below
full scale (the digital maximum), so levels are negative: -1 dBFS is just
under the maximum.

## Dither {#dither}

A tiny amount of noise added when reducing [bit depth](#bit-depth), so the
quietest sounds fade smoothly instead of breaking up into grainy distortion.
It matters going to 16-bit; going to 24-bit it's optional, because the
recording's own hiss already does the job. See [Dither](render.md#dither).

## FLAC {#flac}

Free Lossless Audio Codec. Shrinks audio to about half the size of WAV with
no loss at all: decode it and you get back exactly the original. The standard
format for trading live music.

## Lossless and lossy {#lossless-and-lossy}

**Lossless** formats (WAV, AIFF, Wave64, CAF, AU, FLAC, WavPack, APE, SHN, TTA, ALAC) keep
every bit of the sound. **Lossy** formats (MP3, AAC, Ogg Vorbis, Opus) throw away
detail to make files much smaller. A lossy file converted back to a lossless
format is still lossy-sounding; see
[Check for lossy source](verify.md#check-for-lossy-source).

## Inter-sample over {#inter-sample-over}

A peak that falls *between* two stored samples and goes above full scale
when the audio is played back or converted, even though no single sample
does. Measuring [true peak](#true-peak) catches these.

## LUFS {#lufs}

Loudness Units relative to Full Scale: a measure of how loud audio *sounds*
over its whole length, rather than how high its peaks go. Streaming services
play music at around -14 LUFS. A difference of 1 LU is the same as 1 dB.

## Normalize {#normalize}

Turning a recording up or down by one fixed amount so it reaches a target
level, either a peak level or a loudness in [LUFS](#lufs). See
[Normalize](process.md#normalize).

## Polarity {#polarity}

Whether the waveform goes up or down first. Flipping polarity turns it
upside down. Two mics with opposite polarity cancel each other out when
mixed. See [Polarity](process.md#polarity).

## Broadcast WAV (BWF) {#bwf}

A WAV file with a `bext` chunk: who recorded it, when, the timecode and the
coding history, as field recorders write. Often with **iXML** too, which adds
the scene, take, input names and timecode rate. See
[Recorder metadata and timecode](recorder-metadata.md).

## Polywav {#polywav}

A single WAV file holding many channels, as written by multitrack field
recorders. See [Polywav files](polywav.md).

## Pre-emphasis {#pre-emphasis}

A treble boost some CDs and DAT recordings were made with, flagged on the
disc so that players undo it. Audio with pre-emphasis sounds too bright
where the flag is ignored; [de-emphasis](tools.md#de-emphasis) removes
it. See [ripping](rip.md#pre-emphasis).

## Pregap {#pregap}

The stretch before a CD track's start (its index 00) that a player counts
down through: the gap between tracks, or hidden audio before track 1. A
cue sheet keeps it as `INDEX 00`.

## RF64 {#rf64}

A WAV file for audio over 4 GB, the most a plain WAV can describe: the same
layout with 64-bit sizes in an extra `ds64` chunk. Also called BW64.
Some field recorders write one for a long take; TaperTools reads them, and
a Broadcast WAV it writes becomes one past 4 GB.

## Read offset {#read-offset}

The fixed number of samples every CD drive model starts reading early or
late. Correcting it makes rips from different drives identical. See
[Rip a CD](rip.md#read-offset).

## Sample rate {#sample-rate}

How many times per second the sound is measured. **44,100 Hz** (44.1 kHz)
is CD, **48 kHz** is the video and recorder standard. Higher rates
(88.2, 96, 192 kHz) capture frequencies above human hearing. Whatever the
rate, it can reproduce sound up to half that frequency.

## SBE (sector boundary error) {#sbe}

A CD-quality track whose length isn't a whole number of CD sectors
(1/75 second). Burned to CD as part of a continuous show, it causes a tiny
gap or click between tracks. See [Fix SBEs](fix-sbes.md).

## Source and lineage {#source-and-lineage}

**Source** is the recording chain (microphones > preamp > recorder).
**Lineage** is everything that happened after (recorder > card > software >
FLAC). Together they tell traders exactly how a recording was made. See
[Taper fields](tags.md#taper-fields).

## Timecode {#timecode}

A clock written into a recording (`hours:minutes:seconds:frames`), for
lining audio up with video. See
[Timecode](recorder-metadata.md#timecode).

## True peak {#true-peak}

The real highest point of the sound wave once it's turned back into an
analog signal, which can be slightly higher than the highest stored sample.
Measured in dBTP. See [inter-sample over](#inter-sample-over). Keeping true peaks at -1 dBTP or lower avoids distortion in
players and MP3 encoders.

## Write offset {#write-offset}

The burning counterpart of the read offset: every burner model writes
its audio a fixed number of samples early or late. TaperTools finds it by
reading a burned disc back ([Burn a CD](burn.md#write-offset)).
