# Appendix: recorders and split files {#recorders}

Many field recorders split a long take into several files, but they don't
all split at the same size or in the same way. This page lists what the
recorders tapers use most actually do, as their makers document it, and
what TaperBench does with the files. Checked December 2026.

## What TaperBench does with split files

- **Recognised automatically**: a file that stops just under 2 GiB or
  4 GiB (within 64 MB) is joined with the next file in the list that has
  the same format and is in the same folder (see
  [Files split at the recorder's size limit](files.md#two-gb-parts)).
- **Other split sizes** (about 1 GB, 512 MB, or a size you picked on the
  recorder): choose **Put all the files on one track** on the Files tab.
- **Joins are exact**: every sample of every part, nothing added or
  dropped. If the recorder itself lost audio at a split, that gap stays;
  TaperBench can't put it back. A dashed join line in the Editor shows
  where to listen.
- **One file past 4 GB**: RF64, BW64 and Wave64 files are read, so
  nothing needs joining.

## Recorders checked against their makers' documents

"At the split" is what the maker's manual or support page says happens
when a file reaches its size limit.

| Recorder | Splits at | At the split | Source | In TaperBench |
| --- | --- | --- | --- | --- |
| Sound Devices 722 | 512 MB, 1 GB, 2 GB (default) or 4 GB | No samples lost | [722 manual](https://www.manualsdir.com/manuals/594212/sound-devices-722.html?page=42) | 2 GB and 4 GB: joined automatically. Smaller: one track |
| Sound Devices MixPre II (3, 6, 10) | 4 GB (cards formatted exFAT) | No audio lost | [MixPre II guide](https://guides.sounddevices.com/mixpre-ii/) | Joined automatically |
| Sony PCM-M10 | 2 GB (WAV), 1 GB (MP3) | Recording continues as a new track | [PCM-M10 manual](https://www.manualowl.com/m/Sony/pcm-m10/Manual/116235?page=111) | Joined automatically |
| Sony PCM-A10, PCM-D10 | 4 GB (WAV), 1 GB (MP3) | "Some of the recording may be lost around the divided point" | Sony help guides ([A10](https://helpguide.sony.net/icd/pcma10/v1/en2/contents/TP0001668681.html), [D10](https://helpguide.sony.net/icd/pcmd10/v1/en/contents/TP0001981097.html)) | Joined automatically; listen across the join |
| Tascam DR-680 / DR-680mkII | 2 GB | New take, recording not interrupted | [DR-680mkII manual](https://www.manualsdir.com/manuals/789682/teac-dr-680mkii.html?page=34) | Joined automatically |
| Roland R-44 | 2 GB | New file, recording continues | [R-44 manual](https://www.manualslib.com/manual/670093/Roland-R-44.html) | Joined automatically |
| Roland R-09HR | Up to 2 GB (setting) | No interruption; rare dropouts, depending on the card | [Roland support](https://support.roland.com/hc/en-us/articles/360062339471) | At 2 GB: joined automatically. Smaller: one track |
| Zoom F6 | 2 GB | No gap | [F6 manual](https://zoomcorp.com/documents/248/E_F6.pdf) | Joined automatically |
| Zoom H8 | 2 GB | FIELD and PODCAST apps: no gap. MUSIC app: recording stops | [H8 manual](https://zoomcorp.com/media/documents/E_H8_v2.pdf) | Joined automatically when it carried on |
| Marantz PMD661 | 4 GB | "Continuity of sound is not guaranteed" (card speed, file size) | [PMD661 manual](https://finearts.uvic.ca/sim/wp-content/uploads/2018/11/Marantz_PMD661_Manual.pdf) | Joined automatically; listen across the join |
| Korg MR-2 (MR series) | About 1 GB, WAV and DSD | New file | [MR-2 manual](https://www.manualslib.com/manual/523461/Korg-Mr-2.html?page=53) | Not recognised: one track |
| Fostex FR-2LE | 2 GB (default) or 4 GB | Recording stops | [FR-2LE manual](https://www.manualslib.com/manual/269768/Fostex-Fr-2le.html?page=105) | Nothing to join: the take ends at the limit |
| Edirol R-1 | 2 GB | Recording stops | [R-1 manual](https://www.manualslib.com/manual/399997/Edirol-R-1.html) | Nothing to join |
| Zoom H2 (original) | 2 GB | Tapers report an 18-second gap on old firmware, fixed by an update | [Taperssection](https://taperssection.com/index.php?topic=209609.0) | Joined automatically; the gap stays |

Other common taper recorders (Tascam DR-40, DR-05, DR-07, DR-100, DR-70D,
DR-60D, DR-2d and HD-P2; Zoom H4n, H5, H6, F3 and F8; Roland R-4, R-05 and
R-26; Sony PCM-D50 and PCM-D100; M-Audio MicroTrack II; Olympus LS-10)
are reported to split near 2 GB and carry on, and the Tascam FR-AV2,
Portacapture X6 and X8 and Deity PR-2ii near 4 GB. We haven't checked these
against their manuals yet. Check yours: if the parts aren't recognised, put
them on one track.

## Not handled

| Recorder or format | Why | What to do |
| --- | --- | --- |
| DAT decks (Sony TCD-D8, PCM-M1; Tascam DA-P1) | Tape, not files | Transfer through the digital out to a recorder or computer, then open the WAV |
| MiniDisc and Hi-MD (Sony MZ-M200, MZ-NH900, MZ-RH1) | ATRAC or PCM on disc, not WAV files | Upload to WAV with Sony's or other MiniDisc software, then open the WAV |
| Zaxcom MARF (`.zax`; Maxx, Nomad, Nova) | Zaxcom's own format, with no public specification | Convert to Broadcast WAV with Zaxcom's ZaxConvert, or use the BWF files the recorder writes |
| Audio interfaces (Sound Devices MixPre-D and USBPre 2, RME Babyface, DPA d:vice, Core Sound PDAudio-CF) | Not recorders: the app on the phone or computer writes the files and decides how they split | Open the files the app wrote |

TaperBench never records. It works on files a recorder has already made.
