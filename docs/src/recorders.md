# Appendix: recorders and split files {#recorders}

Many field recorders split a long take into several files, but they don't
all split at the same size or in the same way. This page lists what the
recorders tapers use most actually do, as their makers document it, and
what TaperBench does with the files. Checked December 2026.

## What TaperBench does with split files

- **Recognised automatically**: a file that stops just under a size
  recorders split at (4 GB, 2 GB, 1.5 GB, 1 GB, 640 MB, 512 MB, 256 MB,
  128 MB or 64 MB, read either as decimal or binary, up to 3% short) is
  joined with the next file in the list that has the same format and is in
  the same folder; below 1 GB, the next file must also be named as the
  recorder's next part (see
  [Files split at the recorder's size limit](files.md#two-gb-parts)). It's
  a guess from the size, so check what the Files tab found.
- **Other split sizes**, or a split TaperBench missed: choose **Put all the
  files on one track** on the Files tab.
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
| Sound Devices 722 | 512 MB, 1 GB, 2 GB (default) or 4 GB | No samples lost | [722 manual](https://www.manualsdir.com/manuals/594212/sound-devices-722.html?page=42) | Joined automatically |
| Sound Devices MixPre II (3, 6, 10) | 4 GB (cards formatted exFAT) | No audio lost | [MixPre II guide](https://guides.sounddevices.com/mixpre-ii/) | Joined automatically |
| Sony PCM-M10 | 2 GB (WAV), 1 GB (MP3) | Recording continues as a new track | [PCM-M10 manual](https://www.manualowl.com/m/Sony/pcm-m10/Manual/116235?page=111) | Joined automatically |
| Sony PCM-A10, PCM-D10 | 4 GB (WAV), 1 GB (MP3) | "Some of the recording may be lost around the divided point" | Sony help guides ([A10](https://helpguide.sony.net/icd/pcma10/v1/en2/contents/TP0001668681.html), [D10](https://helpguide.sony.net/icd/pcmd10/v1/en/contents/TP0001981097.html)) | Joined automatically; listen across the join |
| Tascam DR-680 / DR-680mkII | 2 GB | New take, recording not interrupted | [DR-680mkII manual](https://www.manualsdir.com/manuals/789682/teac-dr-680mkii.html?page=34) | Joined automatically |
| Roland R-44 | 2 GB | New file, recording continues | [R-44 manual](https://www.manualslib.com/manual/670093/Roland-R-44.html) | Joined automatically |
| Roland R-09HR | Up to 2 GB (setting) | No interruption; rare dropouts, depending on the card | [Roland support](https://support.roland.com/hc/en-us/articles/360062339471) | At 2 GB: joined automatically. Other sizes: one track |
| Zoom F6 | 2 GB | No gap | [F6 manual](https://zoomcorp.com/documents/248/E_F6.pdf) | Joined automatically |
| Zoom H8 | 2 GB | FIELD and PODCAST apps: no gap. MUSIC app: recording stops | [H8 manual](https://zoomcorp.com/media/documents/E_H8_v2.pdf) | Joined automatically when it carried on |
| Marantz PMD661 | 4 GB | "Continuity of sound is not guaranteed" (card speed, file size) | [PMD661 manual](https://finearts.uvic.ca/sim/wp-content/uploads/2018/11/Marantz_PMD661_Manual.pdf) | Joined automatically; listen across the join |
| Korg MR-2 (MR series) | About 1 GB, WAV and DSD | New file | [MR-2 manual](https://www.manualslib.com/manual/523461/Korg-Mr-2.html?page=53) | Joined automatically |
| Fostex FR-2LE | 2 GB (default) or 4 GB | Recording stops | [FR-2LE manual](https://www.manualslib.com/manual/269768/Fostex-Fr-2le.html?page=105) | Nothing to join: the take ends at the limit |
| Edirol R-1 | 2 GB | Recording stops | [R-1 manual](https://www.manualslib.com/manual/399997/Edirol-R-1.html) | Nothing to join |
| Tascam DR-40 | 64 MB to 2 GB (setting; default 2 GB) | New file "without pausing recording" | [DR-40 manual](https://www.manualsdir.com/manuals/789572/teac-dr-40.html?page=64) | Joined automatically |
| Tascam DR-05 | 64 MB to 2 GB (setting; default 2 GB) | New file without pausing | [DR-05 manual](https://www.manualslib.com/manual/3375457/Tascam-Dr-05.html?page=26) | Joined automatically |
| Tascam DR-07, DR-07MKII | 64 MB to 2 GB (setting; default 2 GB) | New file, recording continues | Manuals ([DR-07](https://www.manualsdir.com/manuals/210128/tascam-dr-07.html?page=56), [MKII](https://www.manualsdir.com/manuals/789557/teac-dr-07mkii.html?page=69)) | Joined automatically |
| Tascam DR-100 | 64 MB to 2 GB (setting) | New file without pausing | [DR-100 manual](https://www.manualsdir.com/manuals/210899/tascam-dr-100.html?page=28) | Joined automatically |
| Tascam DR-60D | 64 MB to 2 GB (setting; default 2 GB) | New file without pausing | [DR-60D manual](https://www.manualsdir.com/manuals/789685/teac-dr-60d.html?page=58) | Joined automatically |
| Tascam DR-70D | 2 GB | New file without pausing | [DR-70D manual](https://tv.manualsonline.com/manuals/mfg/tascam/dr70d.html?p=24) | Joined automatically |
| Tascam DR-2d | 64 MB to 2 GB (setting; default 2 GB) | New file without pausing | [DR-2d manual](https://www.manualsdir.com/manuals/789564/teac-dr-2d.html?page=47) | Joined automatically |
| Tascam HD-P2 | 512 MB to 2 GB (setting; **default 1.5 GB** from firmware 1.03) | "Seamless" take transitions | [HD-P2 release notes](https://tascam.com/downloads/tascam/83/HDP2_Release_Notes_1.05_FINAL.pdf) | Joined automatically |
| Tascam FR-AV2 | 4 GB | New file, recording continues | [FR-AV2 manual, 8-8](https://manual.tascam.jp/fr-av2/om/en/manual.html) | Joined automatically |
| Tascam Portacapture X6, X8 | 4 GB | New file, recording continues | Reference manuals ([X6 p.36](https://www.hhb.co.uk/wp-content/uploads/PortacaptureX6_RM_vA.pdf), [X8 p.51](https://www.fullcompass.com/common/files/62730-PORTACAPTUREX8ReferenceGuide.pdf)) | Joined automatically |
| Zoom H5 | 2 GB | New file, "continue without pause" | [H5 manual p.25](https://www.manualslib.com/manual/895844/Zoom-H5.html?page=25) | Joined automatically |
| Zoom H6 | 2 GB | New file, "continue without pause" | [H6 manual p.27](https://finearts.uvic.ca/sim/wp-content/uploads/2018/11/H6-Manual.pdf) | Joined automatically |
| Zoom F3 | 2 GB | New file, no gap | [F3 manual](https://zoomcorp.com/manuals/f3-en/) | Joined automatically |
| Zoom F8 | A size you pick (the manual suggests 512 MB or 640 MB for CDs) | New take, "no gap will occur" | [F8 manual p.33](https://www.zoom.co.jp/sites/default/files/products/downloads/pdfs/E_F8_0.pdf) | Joined automatically |
| Roland (Edirol) R-4 | 2 GB | New file, recording continues; the parts show as separate projects. Gaps not mentioned | [R-4 manual](https://www.manualsdir.com/manuals/82092/edirol-r-4.html?page=22) | Joined automatically; listen across the join |
| Roland R-05, R-26 | 2 GB | New file, recording continues. Gaps not mentioned | Roland support ([R-05](https://support.roland.com/hc/en-us/articles/201977009-R-05-Can-I-Record-Files-Larger-Than-2GB), [R-26](https://support.roland.com/hc/en-us/articles/201976869-R-26-Can-I-Record-Files-Larger-Than-2GB)) | Joined automatically; listen across the join |
| Sony PCM-D50 | 2 GB | New track starts automatically; audio up to the limit "stored normally" | [PCM-D50 manual](https://www.manualsdir.com/manuals/445942/sony-pcm-d50.html?page=56) | Joined automatically |
| Sony PCM-D100 | 2 GB (LPCM, DSD), 1 GB (MP3) | Divided automatically, recording continues. Loss not mentioned | [PCM-D100 help guide](https://helpguide.sony.net/icd/pcmd100/v1/en/contents/TP0000226064.html) | Joined automatically |
| M-Audio MicroTrack II | 2 GB | WAV: new file, "virtually no time lost". MP3: recording stops | [MicroTrack II guide pp.13, 17](https://uwo.ca/visarts/resources/Sign-Out-Guides/Audio%20Recorder/M_Audio_MicroTrack_2.pdf) | Joined automatically; listen across the join |
| Zoom H2 (original) | 2 GB | Tapers report an 18-second gap on old firmware, fixed by an update | [Taperssection](https://taperssection.com/index.php?topic=209609.0) | Joined automatically; the gap stays |

Not confirmed from the maker:

- **Zoom H4n**: its manual doesn't say what happens at the size limit. A
  forum answer says it splits near 2 GB with no gap
  ([DVinfo](https://www.dvinfo.net/forum/all-things-audio/145625-new-h4n-recorder-10.html)).
- **Olympus LS-10**: the manual says a WAV file is limited to about 2 GB
  ([LS-10 manual p.67](https://www.manualslib.com/manual/301350/Olympus-Ls-10.html?page=67))
  but not what happens there. Users report it saving and stopping, and a
  later firmware lifting the limit.
- **Deity PR-2ii**: Deity says recordings are "segmented at approximately
  4 GB" ([PR-2ii page](https://deitymic.com/pr-2ii)) but not whether
  recording carries on without a gap.

Check yours: if the parts aren't recognised, put them on one track.

## Not handled

| Recorder or format | Why | What to do |
| --- | --- | --- |
| DAT decks (Sony TCD-D8, PCM-M1; Tascam DA-P1) | Tape, not files | Transfer through the digital out to a recorder or computer, then open the WAV |
| MiniDisc and Hi-MD (Sony MZ-M200, MZ-NH900, MZ-RH1) | ATRAC or PCM on disc, not WAV files | Upload to WAV with Sony's or other MiniDisc software, then open the WAV |
| Zaxcom MARF (`.zax`; Maxx, Nomad, Nova) | Zaxcom's own format, with no public specification | Convert to Broadcast WAV with Zaxcom's ZaxConvert, or use the BWF files the recorder writes |
| Audio interfaces (Sound Devices MixPre-D and USBPre 2, RME Babyface, DPA d:vice, Core Sound PDAudio-CF) | Not recorders: the app on the phone or computer writes the files and decides how they split | Open the files the app wrote |

TaperBench never records. It works on files a recorder has already made.
