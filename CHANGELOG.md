# Changes

## Unreleased

Fixes from an independent code review of 0.1.28 (finding IDs in brackets).

### Your files are safer
- Split checks every track's name before writing any: no track can land
  on the file being split (even with `--force`), and no two tracks on
  one file (the same title twice, or titles that clean up to one name).
  Before, splitting `01.wav` with `-n %n --force` replaced the master
  with its first track. [TB-01]
- Converting never replaces the file it reads, even with Replace existing
  files: Tools › Convert in the app could turn a FLAC into itself and
  lose its tags. [TB-03]
- `--delete-source` deletes a source only once its copy is complete and
  every checksum file asked for is written: a source that fails `taper
  test` (a truncated WAV), whose tags didn't copy, or whose lossless copy
  doesn't hold exactly the same audio is kept, with a warning. [TB-04]
- Render never replaces another show's project file of the same name
  without Replace files already there; its own (from an earlier render)
  is still brought up to date. [TB-07]
- Render never writes a show photo over its own original (a cover
  already in the show folder under the name Render gives it): it stops
  before writing anything. [TB-08]
- Encoding a second batch into a folder adds to its `.ffp` and `.md5`
  instead of replacing them with the second batch alone; in the app a
  checksum file that can't be written now fails the job instead of
  ending it as done. [TB-09]
- A listening WAV made from an MP3 (or another lossy file) gets its
  "decoded from lossy" mark before it gets its name, so it can never be
  left without one. [TB-20]
- `taper render` asks for `--force` on every run: a project saved with it
  (or with Replace files ticked) replaces nothing without it, and `-d` is
  saved as a full path, so rendering the project from another folder
  writes to the same place. [TB-02]
- A show folder copied with its project uses its own recording, not the
  one it was copied from that's still at the old place; the app and
  `taper render` say when a moved project's recording comes from outside
  its folder. [TB-10]

### Checks you can trust
- A hybrid WavPack file without its `.wvc` correction file is refused by
  Convert, Render and the Editor instead of becoming a FLAC that looks
  lossless; a `.wvc` that belongs to another file, or a damaged block,
  stops them too. `taper test` still reports such a file as LOSSY. [TB-05]
- Import from disc decodes every FLAC it checks by an `.ffp`: a FLAC cut
  short on the disc keeps its header, so its `.ffp` line still matched.
  [TB-06]
- Verifying a checksum file reports a line it can't read (cut short,
  damaged) instead of skipping it, and `taper checksum create -o` refuses
  a checksum file outside the files' folder, whose names wouldn't find
  them. [TB-19]
- `taper render --dry-run` fails where the render would (a `--tracks`
  number the show doesn't have, file names that clash). [TB-18]
- Downloads from archive.org say how many files matched its MD5, how many
  were checked by size only and how many had nothing listed to check
  against, instead of counting them all as MD5 matches. [DOC-01]

### Sharing and privacy
- Opening a project resets the Upload tab (the band look-up, identifier,
  confirmations, folder and photos) and picks the project's own taper
  profile or your default, never the profile the last show used, so one
  show can't get another taper's name and email. [TB-11]
- Uploading looks at the show folder again first: if a file was added,
  removed or replaced, or the info file changed, since you confirmed,
  nothing is sent and you're asked to confirm again. [TB-12]
- A band look-up that answers after the artist was changed is dropped,
  so it can't set the wrong band's collection or the Taper's Section.
  [TB-13]
- An archive.org answer TaperBench can't read (an error page, an unknown
  error, an item with no file list, a task list that isn't one) stops the
  upload or check with an error, instead of passing for "no such item" or
  "nothing left to take in". [TB-14]
- Downloads are written to a new hidden temporary file of their own, so
  an item holding both `notes.txt.part` and `notes.txt` gets both, and a
  file already in the folder is never used as scratch space. [TB-15]
- The settings folder's `install-key` (which seals projects) is readable
  by you only on macOS and Linux, and an older one is made so. [TB-16]
- When a photo's location can't be found to take out (metadata
  TaperBench can't read), the photo is made again without any metadata,
  instead of passed on as it was. [TB-17]
- Copying a show to a folder, drive or cloud folder leaves its project
  file behind, as uploading and torrents do: it names folders on your
  computer. [TB-21]
- Saved setlist.fm answers are deleted after 7 days, not just no longer
  used, including those an older TaperBench saved. [LIC-04]
- Show info shows **Setlist from** with a link to the show's page under
  the lookup, also when a project is reopened, as setlist.fm asks
  wherever its setlists are used. Another night's songs used as a guide
  (Try nearby shows) are credited to that show's page too, and pasted
  songs no longer keep an earlier lookup's credit. [LIC-04]

### Releases and notices
- A release is published only after the dependency license check passes
  and the shipped license list matches `Cargo.lock`. [LIC-03]
- Each release comes with `taperbench-VERSION-source.tar.xz`: that
  version's source with the source of every crate it's built from (LAME's
  C source included), which builds with no network. [LIC-01]
- The README, the About window, `taper --help`, the guide and the notices
  all say the same thing: TaperBench's source code is GPL-3.0-or-later,
  and the release programs, built with two LGPL-3.0-only crates (LAME's
  Rust bindings), are GPL-3.0-only. [LIC-02]
- The VST 3 SDK's copyright notice and MIT license are in
  `licenses/VST3-SDK-MIT.txt`. [LIC-05]
- The guide says which commands take `--keep-meta` and where `taper
  render` gets it [DOC-02], where every license text is and what `taper
  licenses` prints [DOC-03], and the README which Rust Clippy is checked
  with [TOOL-01].

Fixes from a second independent review of 0.1.28 (its finding IDs in
brackets, prefixed R2).

### Second review: security
- Windows' `reg.exe` and macOS' `drutil` are run by their full paths, so a
  program of the same name left beside TaperBench (in Downloads, say) is
  never run in their place; a test keeps every program run by its full
  path. [R2 SEC-1]
- Setlist lookups refuse local-network addresses in the lookup the
  connection itself uses, so a name that looks up to a public address
  when checked and a local one when asked (DNS rebinding) is refused too,
  and more inward addresses are refused: IPv4 carried in IPv6 (NAT64,
  6to4, IPv4-compatible), multicast, reserved and benchmarking ranges.
  Your own proxy is unaffected. [R2 SEC-4]
- Each release lists every download's SHA-256 in `SHA256SUMS.txt` and
  carries GitHub's signed build provenance (`gh attestation verify`); the
  README says how to check a download. [R2 SEC-2]
- The demo-video workflow builds with a read-only token; only a separate
  job that runs nothing but `gh` can attach files to the release.
  [R2 SEC-3]
- SECURITY.md: report a security problem privately with GitHub's Report a
  vulnerability, not a public issue. [R2 SEC-5]
- The disc image test's `pycdlib` is pinned by hash, and Dependabot now
  proposes updates to the hash-pinned Python packages. [R2 SEC-6]

### Second review: fixes
- A `robots.txt` rule with both `*` and `$` (such as `Disallow:
  /*.php$`) now matches every path it should; before, a path where the
  last piece also appeared earlier slipped through. [R2 LOG-1]
- Checksum files check tracks whose names start with `#` or `;` (`#1
  Jam.flac` in an `.ffp`) instead of skipping them as comments; a `.sfv`,
  where `;` always starts a comment, refuses to list such a name. [R2 LOG-2]
- Upload looks for other recordings of the show only after the band shown
  on Show info has been looked up, for the Taper's Section as for the LMA:
  editing the band sends nothing until it is looked up again. The privacy
  notes say when Upload goes online. [R2 LOG-3]

### Second review: videos and docs
- The install video gives the Mac steps that work since macOS 15 (Open
  Anyway in Privacy & Security). [R2 VID-1]
- Video scripts and the video tools are checked on every pull request
  (`video_scripts_are_well_formed`, `docs/video/test_make_video.py`).
  [R2 VID-2]
- The video capture writes its made-up files under `taperbench-video` in
  the temporary folder and clears only that, never another `Music` or
  `Shows` folder there. [R2 VID-3]
- Each video says "SHN" the same way whichever videos were narrated
  before it, and spoken sentences are kept per voice model. [R2 VID-4]
- A video that fails partway leaves none of its files behind, and only
  whole videos are attached to a release. [R2 VID-5]
- The guide and the Convert video say that a seek table leaves a `.st5`
  matching but changes a whole-file `.md5`. [R2 VID-6]
- SPEC.md lists VST2 among the plugin formats [R2 DOC-1]; full CI runs
  build with the oldest Rust the README names, and the tests use
  `--locked` [R2 DOC-2]; `deny.toml` and the notices say the fonts are
  embedded as data under their own licences [R2 LIC-1].
- Every video is made again at the next release (the video tools and the
  on-screen file paths changed).

### Second review: from running the commands
- `taper fix` never writes over the files it fixes, even with `--force`
  and however the folder is spelled (`-d .`, `sub/..`, a link to it):
  fixing moves audio across track breaks, so the originals couldn't be
  rebuilt from the result. Without `-d`, the fixed files now go beside
  the originals as `NAME-fixed.wav`, as shntool names them. [R2 RUN-1]
- `taper join` (and Tools › Join) never writes the joined file over one
  of the files it joins, even with `--force`. [R2 RUN-2]
- `taper render` from audio files writes the info file, as its help and
  the README said, once `--artist` and `--date` say whose show it is.
  [R2 RUN-3]
- A `--titles` file reads the same in `render`, `split` and `tags`: blank
  lines (between sets) are skipped instead of taking a track each, a
  line of just `-` leaves a track untitled, and a byte-order mark is
  dropped. The warning for extra names gives both counts. [R2 RUN-4]
- Checksum files keep spaces at either end of a file name (` lead.flac`)
  and read `.st5` and `.md5` names that start with `*` as written; a
  round trip of awkward names through all four types now checks every
  file. [R2 RUN-5]
- A damaged ALAC file is reported as damaged without the decoder's own
  panic text on the screen, and released builds catch the same damage
  the tests do (the ALAC decoder keeps its overflow checks). [R2 RUN-6]
- `taper split` names the two tracks that would share a file, reports a
  split point past the end as typed, and its help explains `m:ss.nnn`,
  `m:ss.ff` and bytes; `taper test` explains `OK*` and `LOSSY` only when
  it printed them. [R2 RUN-7]
- Downloads from archive.org refuse, with a reason, a file whose name
  Windows can't hold (`CON`, `aux.txt`, a trailing dot or space,
  `* ? " < > |`) and a second file whose name differs from another's only
  in case, so a show folder always copies to Windows, a Mac or exFAT
  whole.
- The videos say `.ffp`, `.md5`, `.st5` and `.sfv` apart from a name
  before them, and the lexicon covers SBE, DATs, EQs, MP3s, SACD(s),
  dBFS, dBTP, iXML, NoSBD and DSDIFF.

Fixes from a fourth review, of the code no earlier review had read:
codecs, DSP and render, plugin hosts, CD rip and burn, projects, tags,
cue sheets and torrents (finding IDs in brackets).

### Fourth review: tags, projects and shntool jobs
- Measuring ReplayGain again on a WAV, AIFF or MP3 replaces the old
  values (a track-only gain drops the old album gain); before, the old
  values were put back, and Replace dropped them. [R4 J-1]
- A project that can't be saved (a file name that isn't valid Unicode)
  fails with a message instead of writing an empty file over the last
  good one. [R4 J-2]
- Fix SBEs refuses two files of the same name from different folders
  going to one output folder (before, one silently replaced the other),
  and never replaces a file that appears meanwhile without `--force`.
  [R4 J-3]
- Fix SBEs keeps each track's tags (before, the fixed files had none).
  [R4 J-4]
- A project saved on Windows finds its `C:\...` files when opened on a
  Mac or Linux computer. [R4 J-5]
- Split by cue sheet refuses a sheet naming several files, whose times
  start again at each file, instead of cutting at the wrong places with
  the wrong titles. [R4 J-6]
- Torrent verify counts BEP 47 padding files as present instead of
  reporting a complete download as damaged; making a torrent stops if a
  file changes size meanwhile. [R4 J-7]

### Fourth review: codecs
- Apple Lossless files with 3 or more channels read back reliably: about
  one in ten failed with "damaged packet" or, rarely, read back wrong, from
  a bug in the ALAC decoder TaperBench uses (now kept as a fixed copy).
  [R4 C-1]
- Apple Lossless with 3 or more channels keeps each channel in its place
  in other players (ALAC stores the centre first), and ALAC files made
  elsewhere read with their channels in WAV order. [R4 C-2]
- 8-bit Shorten files decode as FFmpeg and `shorten` decode them, and the
  8-bit Shorten files TaperBench writes now decode correctly elsewhere
  (8-bit files written by 0.1.28 or earlier are off in other programs and
  now in TaperBench too). [R4 C-3]
- WavPack files with 3, 4, 5, 7 or more channels open in FFmpeg-based
  players (VLC, mpv): they now carry speaker positions. [R4 C-4]
- Ogg Vorbis files with 3 or more channels are written in Vorbis's own
  channel order, so each channel plays from the right place. [R4 C-5]
- A DSDIFF (.dff) file with a damaged chunk size near 2^64 is read up to
  that chunk instead of being refused (or crashing a debug build). [R4 C-6]

### Fourth review: processing and render
- Rendering with no processing no longer shifts later parts onto the
  wrong channels when an earlier part was cut off partway through a
  frame. [R4 D-1]
- `taper process` treats files of one format as one recording cut into
  tracks: EQ, resampling and plugins run across the track changes, so
  split tracks no longer click where they join, and resampled tracks add
  up to the whole. `--per-track` processes each file on its own. [R4 D-2]
- With shaped dither, audio after a fade or other processed stretch stays
  bit-exact again instead of being dithered to the end. [R4 D-4]
- An EQ gain, normalize target, track gain or pan, gain, ceiling, width or
  fade that isn't a number (NaN, inf) is refused instead of writing
  silence or full scale. [R4 D-5]
- A NaN or infinite sample in a float recording no longer silences the
  rest of a processed render; it's read as silence. [R4 D-6]
- The Editor's player stops with a warning instead of crashing when a
  recording's sample rate can't be played on the output device. [R4 D-7]

### Fourth review: plugins
- A VST3 plugin's settings changed in its own window while nothing is
  playing are no longer lost when the window closes. [R4 P-1]
- Live playback no longer reuses a running plugin that has a parameter
  set which its new place leaves alone, so playback sounds as the render
  does. [R4 P-2]
- Parameter changes for running VST3 plugins are sent from the main
  thread, as VST3 requires. [R4 P-3]
- VST3 plugins with side-chain inputs or extra outputs get buffers for
  every bus, as the VST3 SDK specifies. [R4 P-4]
- On Linux, VST3 plugins get their library handle at load, so VSTGUI
  plugins find their resources. [R4 P-5]
- The test run each plugin gets in a separate copy before its first use
  no longer runs on the app's main thread, so a plugin that hangs there
  can't freeze TaperBench. [R4 P-6]
- A plugin's own output can no longer hide the plugin finder's or the
  test copy's result. [R4 P-7]
- Removing or moving a plugin keeps the settings made in the chain's
  other open plugin windows. [R4 P-8]

### Fourth review: CD rip, burn and import
- A rip no longer calls a track "Verified" when some of its samples,
  moved by the read offset correction, came from an unreadable or
  suspicious sector outside it (or in the lead-out); that sector is now
  listed for every track whose audio it holds. [R4 R-1]
- Ripping with de-emphasis no longer ticks at each track change: the
  filter runs on across tracks that follow each other. [R4 D-3]
- Burning on Windows no longer leaves its temporary track files (up to
  about 800 MB) in the temp folder. [R4 R-2]
- Import from disc › CD image refuses a cue sheet for a WAV, FLAC or
  other audio file instead of cutting it as raw sectors (header and all);
  split such a file by its cue sheet instead. [R4 R-3]
- A show too long for a used CD-RW is refused before the disc is
  blanked. [R4 R-4]
- A track under 4 seconds from its own gap to the next track's gap is
  refused before burning; libburn would have padded it with silence and
  moved every later track. [R4 R-5]
- Import from disc reports a folder whose list of files can't all be
  read, instead of skipping the files after the bad spot. [R4 R-6]
- A CD-Text pack with a bad checksum no longer moves the later track
  titles onto the wrong tracks. [R4 R-7]
- CD-RW discs are recognized on Windows (the ATIP request was refused).
  [R4 R-8]

## 0.1.28

### Security
- VST2 plugins: parameter numbers and the program number from a project
  are only passed to the plugin when it has them. Many VST2 plugins use
  them unchecked, so a project from someone else could crash the app.
- A project opened from another folder takes its cover and show photos
  only from its own folder, so it can't name a picture elsewhere on your
  computer and have Render copy it into the show you share.
- A project keeps Render's output folder, its "make the show folder in"
  folder and Replace files only when this computer's TaperBench saved it
  in the folder it is opened from. Before, a project from someone else
  could name your folder (or just `.`) as the one it was saved in and
  keep them. Saved projects now carry a seal made with a key kept in the
  settings folder; older projects get one the next time they are saved.
- A project from someone else that names a file on a network server
  (`\\server\share`) no longer makes TaperBench look at it, which on
  Windows sends that server your sign-in.
- VST2 plugins: settings from a project are kept to 0..1 (values that
  aren't numbers are left out), and a block of saved settings is only
  handed to a plugin that keeps its settings that way.
- A track title with a line break in it can no longer add lines to the
  cue sheet Render writes for the tracks.
- The Download button for a new version only opens TaperBench's own
  release pages.
- Plugin folders inside your home folder are left out when there is no
  home folder, instead of being looked for in the current folder.
- Spreadsheet (.csv) marker exports put a `'` before a title starting
  with `=`, `+`, `-` or `@`, so a song title from a web page can't run as
  a spreadsheet formula.

### Plugins
- A VST3 plugin whose latency depends on one of its settings (a
  limiter's lookahead, say) is now lined up correctly: TaperBench hands
  it its settings and restarts it when it reports a new latency, before
  reading the latency, in renders and when live playback reuses it
  (also when the plugin reported the change from its own window).
  Before, the output could come out late by the difference.

### Shorten
- Shorten files TaperBench writes are now byte for byte what `shorten`
  3.6.1 writes at its default settings, seek table included: TaperBench
  picks each block's predictor and coding width, writes silent blocks as
  zero blocks and pads the end the same way. The audio inside is
  unchanged. A test compares the two on
  every build. (The golden checksums for `shn/cd.shn` and `shn/mono.shn`
  change because of this.)

### Writing to network shares
- When existing files aren't to be replaced, a new file never replaces
  one that another computer wrote to the same network share meanwhile.
  On SMB shares on Linux, the system's "don't replace" move only checks
  what this computer has cached, so a hard link is used instead (the
  server checks it); on shares with neither (SMB shares on a Mac), the
  file is copied into a placeholder created for it instead of moved over
  it, which is slower but never replaces anything.
  If the computer crashes during that copy, a partly copied file can be
  left under the final name; any other failure removes the placeholder.
- Temporary files have random names, and are created, checked, moved
  into place and flushed through one open handle on the output folder (on
  macOS and Linux). Copies, settings and projects are written through the
  file's own handle; encoders write through it on Linux too, but on macOS
  and Windows (and Linux without `/proc`) they write by the file's path.
  A file is not saved if its folder was moved or swapped for a link while
  it was being written (on Windows, only while the folder stays moved or
  swapped). Where encoders write by path, such a swap can still redirect
  their writes before the file is refused. Write-only drop folders still
  work, and on Windows, volumes whose full path can't be looked up (some
  RAM disks, VirtualBox shared folders) are written to without that check.
- Fixing a long show (`taper fix`, Fix SBEs) keeps no file open per
  finished track while the rest are written, so shows of hundreds of
  tracks no longer run out of open files (macOS allows 256).

### Fixes found by the new damaged-file tests
- A damaged JPEG or PNG claiming billions of pixels is refused when it
  would have to be shrunk (for Upload, album art or a case insert),
  instead of the app asking for gigabytes of memory and quitting.
- A damaged HEIC photo whose EXIF item claims to be gigabytes long is
  refused before it is decoded, for the same reason.
- Damaged DSF, DSDIFF and CAF headers with absurd sizes give an error
  instead of an arithmetic overflow.
- Reading tags no longer reads a file's audio properties, which it
  didn't use; a damaged DSF length overflowed them in the tag library.

### Building from source
- The minimum Rust version is now 1.95, which the current dependencies
  need (Cargo.toml said 1.80). CI checks that it stays high enough.

### Tests
- Damaged-file tests now also cover Wave64, AU, CAF, RF64, MP3, Ogg
  Vorbis, Opus, DSF and DSDIFF files and show photos (JPEG, PNG, GIF and
  HEIC): each must give a result or an error, never a crash or a hang.

### Other
- README: the steps for opening the Mac app the first time now go
  through System Settings › Privacy & Security › Open Anyway, as macOS 15
  and later require (right-click › Open no longer works there).
- Dependencies updated to their latest compatible versions (egui 0.38.1
  among them; mp3lame-sys stays at 0.2.0, whose next version breaks the
  static Linux build); THIRD_PARTY_LICENSES.html regenerated.
- Split by points: the warning about a split point that is not on a CD
  sector boundary now also shows in the app's results, not only on the
  command line's stderr.

## 0.1.27

Fixes from a second code review: clearer license notices for the MP3
encoder, and FLAC files never lose a recorder's WAV chunks unnoticed.

### Render and convert
- Writing a FLAC that keeps a recorder's WAV chunks (iXML, bext and the
  like) now fails with a message if a chunk can't be stored, instead of
  writing the file without them.

### Licenses
- THIRD_PARTY_NOTICES.md and the guide's Licenses page now say which
  license each layer of the MP3 encoder is used under: the LAME C library
  LGPL-2.0-or-later, its Rust crates `mp3lame-sys` and `mp3lame-encoder`
  LGPL-3.0-only.
- THIRD_PARTY_LICENSES.html lists r-efi under MIT, one of the licenses it
  offers, rather than LGPL-2.1-or-later, matching the licenses CI allows.

## 0.1.26

Fixes from a security and code review: setlist lookups never read your
own computer or local network, plain-text archive.org keys are found
however they're spelled (and you're told to replace them), archive.org
downloads keep files that have no MD5, and the demo videos' tools are
pinned and checked.

### Show info
- A setlist link (or a redirect) to your own computer or local network
  (`localhost`, `127.0.0.1`, `192.168.…`, `10.…`, `169.254.…` and the
  like, by name, address or what a name looks up to) is refused, so a
  link in a downloaded info file can't make TaperBench ask your router or
  another device on your network anything.
- A site's `robots.txt` is read from the page's own port, as RFC 9309
  says, and only rules for TaperBench by name apply to it (not those for
  a name that's only part of it, such as `taper`).

### Settings and keys
- archive.org keys left in plain text in `profiles.toml` by 0.1.10 or
  earlier are now found under any spelling and anywhere in the file,
  removed, and reported in the log and status line, with a reminder to
  make new keys. If they can't be removed, it says so.
- The settings file's temporary copy is private (mode 600 on macOS and
  Linux) from the moment it's made.

### Tools
- Download from archive.org keeps a file already in the folder that
  archive.org lists no MD5 for when its size matches, instead of fetching
  it again every time, and the log says whether a file was kept by MD5 or
  by size.
- Download from archive.org's progress bar counts only files that
  arrived: a file that fails is taken out of the total, so the bar no
  longer reaches 100% for a download that didn't finish.
- Verify torrent is much faster on a badly damaged download of thousands
  of files, and no longer names an empty file as damaged.

### Demo videos
- Every Python package the videos are made with is pinned to one version
  and checked against its hash, and the voice model's files are checked
  against their SHA-256 after downloading and before every use.
- A script with no beats, or a beat that says or shows nothing, is
  refused with a message saying which; a damaged `video-inputs.txt` line
  is an error rather than silently remaking a video; every narration clip
  must be at the voice's sample rate.

## 0.1.25

Clearer folder names on Render: the help explains `{extra}` and
`{format}`, and a Name extra no longer leaves two dots in an etree folder
name. Releases now remake only the demo videos that changed.

### Render
- The Folder name help and its tooltip now spell out that `{extra}`
  writes Show info's Name extra and is empty for most shows, and that
  `{format}` is the format and bit depth you render to, with examples of
  folder names with and without a Name extra.
- A Name extra with `.` after it no longer gives two dots in a folder
  named by the etree preset: `goose2026-11-04.dpa.flac24`, not
  `goose2026-11-04.dpa..flac24`.

### Demo videos
- A release makes again only the demo videos that changed (in their
  pictures, script or the tools that make them) and copies the rest from
  the last release, so its videos are ready sooner. Each video's YouTube
  chapter list (`<name>.chapters.txt`) is now attached to the release too.

## 0.1.24

Fewer false joins on the Files tab: songs already cut into tracks are no
longer joined as a recorder's split parts. The Mac app now comes only as
its zip, and exported MIDI markers stay readable from a trimmed project.

### Files tab
- Songs already cut into tracks are no longer taken for a recorder's
  split parts when one happens to end near 64, 128 or 256 MB (a 24/48
  song of about 3:40 is near 64 MB). Below 1 GB, a file is now joined with
  the next only when the next is named as the recorder's next part
  (`T01_1.WAV` after `T01.WAV`, `DR0000_0002.WAV` after
  `DR0000_0001.WAV`); at 1 GB and above the size is still enough.

### Downloads
- The Mac app comes only as `TaperBench-macos-universal.zip`. The
  separate `taperbench-macos-universal` file, the same program without
  its app wrapper (no icon, opening in a Terminal window), is no longer
  published.

### Fixes
- **Export markers…** (and `taper markers -f midi`) writes a readable MIDI
  file even from a project whose start is trimmed past its first split
  (possible only in a hand-edited project); before, such a file was
  damaged.

## 0.1.23

Library updates: tag writing, MP3/AAC/Ogg Vorbis decoding and Windows'
burning and AAC interfaces are on their latest versions, with the same
decoded audio as before. Tagged FLACs no longer repeat the encoder's name
in an extra `ENCODER` field.

### Updated libraries
- Tag writing (lofty 0.26), MP3, AAC and Ogg Vorbis decoding (Symphonia
  0.6) and Windows' burning and AAC encoding interfaces (windows 0.101)
  are on their latest versions. Converting MP3, AAC and Vorbis gives the
  same samples as before.
- FLACs that TaperBench tags no longer carry an `ENCODER` field that only
  repeated the file's vendor string (`reference libFLAC …`); the vendor
  string itself is still there, as the `flac` tool writes it.

## 0.1.22

TaperTools is now TaperBench: a new name, the same app. Your settings,
profiles, plugin folders and archive.org keys carry over by themselves the
first time it runs, and the guide is at <https://taperbench.com>. Settings
can check GitHub for a newer version (off unless you turn it on), the
Editor exports its splits as markers for Audition, REAPER, Audacity, Pro
Tools, Logic and others, more recorders' split files are joined
automatically, and the Mac About panel no longer shows garbled characters.
34 short narrated videos, on the guide's new Videos page, show every part
of the app.

### TaperTools is now TaperBench
- The app has a new name, TaperBench, because another tool for tapers
  uses the old one. The desktop app is now `taperbench` (TaperBench.app
  on macOS, bundle ID `io.github.taperbench`) and its downloads are named
  to match; the command-line tool is still `taper`, and projects are still
  `.ttproj` files. The icon's tape label says TaperBench.
- Nothing needs setting up again: the first time it runs, TaperBench
  copies the settings folder from `TaperTools` to `TaperBench` (the old
  one is left as it was), picks up archive.org keys saved in the keychain
  under the old name, and still reads `TAPERTOOLS_CONFIG_DIR` and
  `TAPERTOOLS_PLUGIN_PATH` when the new `TAPERBENCH_…` names aren't set.
  On macOS the Keychain may ask once to let TaperBench read the keys.
- Tools › Right-click menus (and `taper integrate`) replace menus added
  under the old name instead of adding a second set; removing them
  removes both.

### The guide has its own address
- The user guide is now at <https://taperbench.com>. The app's Help menu,
  tooltips' "Learn more" links, the README and the macOS About window all
  point there; the old mblindsey.github.io/taperbench address forwards to it.

### Videos for every part of the app
- 34 short narrated videos, with captions: getting started (3), working on
  a show from Files to Upload (16) and every tool (15). They're on the
  guide's new [Videos](https://taperbench.com/videos.html) page, which plays them from the
  guide's own site, and each matching guide page links to its video.
- They're made from the repo, not recorded: one script per video in
  [`docs/video/scripts/`](https://github.com/mblindsey/taperbench/blob/main/docs/video/README.md) says what the app does on
  screen and what the narrator says, and `python3 docs/video/make_video.py`
  builds them all on a made-up show. Each release builds them again
  (`videos.yml`), attaches them to the release and republishes the guide,
  so they always match the version you can download.

### Check for updates
- Settings has a new **Check for updates automatically** box, off unless
  you turn it on. When it's on, TaperBench asks GitHub for a newer
  release when it opens, once a day at most, and a line under the tabs
  offers it: **Download** (the release's page), **Skip this version** or
  **Not now**. **Check now** beside the box asks straight away. Nothing is
  downloaded or installed by itself, and the request carries only
  TaperBench's name and version.

### Export split markers for other editors
- The Editor's **Export cue…** is now **Export markers…**: the splits,
  with their titles and sets, as markers for Adobe Audition, REAPER
  (regions), Audacity (labels), Pro Tools (marker list text), Logic Pro,
  Pro Tools and others (MIDI markers), a cue sheet, or a spreadsheet CSV,
  to fine-tune them in another editor. The tracks follow the trims and
  cut-out set breaks, and suggested splits not yet answered can go in
  too, marked "(suggested)".
- `taper markers PROJECT -f FORMAT` does the same from a saved project.

### More recorder splits joined automatically
- The Files tab and the Editor's **Open…** now recognise parts a recorder
  split at 1.5 GB, 1 GB, 640 MB, 512 MB, 256 MB, 128 MB and 64 MB, not only
  near 2 GB and 4 GB, reading each size as decimal or binary. That covers
  the Tascam HD-P2 (1.5 GB by default), the
  smaller sizes Tascam's handhelds, the Zoom F8 and Sound Devices recorders
  let you pick, and Korg MR recorders (1 GB).
- [Recorders and split files](https://taperbench.com/recorders.html) now lists what the
  makers' manuals say for 20 more recorders, including the Tascam DR-40,
  DR-05, DR-07, DR-100, DR-60D, DR-70D, DR-2d, HD-P2, FR-AV2 and
  Portacapture X6/X8, Zoom H5, H6, F3 and F8, Roland R-4, R-05 and R-26,
  Sony PCM-D50 and PCM-D100 and M-Audio MicroTrack II. The Zoom H4n,
  Olympus LS-10 and Deity PR-2ii are marked as not confirmed by the maker.

### Link previews
- Links to the repository and to the user guide now show a picture of
  TaperBench (its icon, name, tagline and the Editor) in chat apps and on
  social sites, instead of a plain card.

### Fixed
- On a Mac, the About panel (TaperBench menu › About TaperBench) showed
  garbled characters such as "Â·" and "â€º" where its text has "·" and
  "›". Its credits file now says it's UTF-8, and a test checks that every
  HTML file the app bundle carries does.
- Typing over a split's name in the Editor kept only the first letter when
  the name was a setlist song: the song moved under Not on a split yet and
  the box lost the focus. It keeps it now.
- Tools › Convert said "Convert 1 files" for a single file.

## 0.1.21

Show info takes the show's photos, straight from a phone, with one as the
cover, and Render writes them into the show folder, upright, shrunk and
without their location; the cover becomes every track's album art. Files
re-added to the Files list are no longer doubled, the Editor's lane
controls shrink to fit instead of disappearing, every mixer FX button says
FX, and picture previews load on Windows.

### Show photos come in on Show info and go out with Render
- Show info's **Album art** square is now **Photos**: the show's photos
  (stage, band, ticket, rig), straight from a phone (JPEG and HEIC, PNG
  and GIF too), with one marked **Cover**. Drop them there, or anywhere
  on the window with the recording's files (every tab but Upload and
  Tools); the first becomes the cover, and **Make cover** picks another.
  They're saved in the project.
- The cover is used everywhere a show needs one picture: every track's
  album art, the case inserts' front picture, and the picture archive.org
  shows next to its player.
- Render's new **Show photos** writes them into the show folder, named
  like the info file: `wgb2026-12-09_cover.jpg`, then
  `wgb2026-12-09_photo01.jpg` and on. HEIC becomes JPEG, photos are turned
  upright, shrunk to 1000 pixels (the Live Music Archive's advice) and
  lose where they were taken, each unless you untick it. Photos stay out
  of the checksum files.
- The album art embedded in every track is the cover shrunk to 1000
  pixels if larger, without its GPS position, instead of the original
  photo copied into every track.
- `taper render` takes `--cover`, `--photos`, `--no-photos`,
  `--photos-full-size` and `--photos-keep-location`; `--dry-run` lists the
  photos it would write.
- Upload › Show photos stays, for adding photos to a show rendered before,
  and names them as Render does.
- The pre-render check warns about a photo that's gone missing.

### Fixes
- On Windows, the picture previews on Show info and in Edit tags now
  load (they were given a path egui took for a network share).
- Files already in the Files list aren't added again, even when reached
  another way (a link, another spelling of the path), so re-adding files
  still ticked in the file dialog no longer doubles them in the recording.
  A different file with the same name as one in the list is still added,
  with a warning in the status bar and the log.
- Editor: with many tracks in a short window, the lane headers' controls
  shrink to fit instead of disappearing.
- Mixer: every FX button says **FX**, the master's and grouped tracks'
  included; it no longer shows a plugin count ("FX 1") or a group number
  ("G1"), which read like track numbers. Pointing at it says how many
  plugins the chain has; a grouped track's is in its group's colour.

## 0.1.20

TaperTools now shows its workflow as numbered steps, 1 Files to 5 Upload,
each with one main button in a status bar, and Upload has a single Send to.
Render checks the show first and lists errors, warnings and tips with
one-click fixes. The Editor works with a screen reader and the keyboard,
the mixer's controls are larger, and a new High contrast theme meets WCAG
AAA. A first demo video is made from the repo.

### Screen readers in the Editor, and 24-pixel mixer controls
- The waveform reads as the playhead (time, track and title), and with
  the keyboard focus on it (Tab) the Editor's keys work; a screen reader's
  increase and decrease go from split to split. The overview strip reads
  the stretch in view.
- Faders and pan knobs read their value and move with the arrow keys
  (Shift for fine steps, Home for 0 dB or centre); meters read their
  peaks and clip lights. Each lane header and strip is a group named
  after its track, and the split list names each row's controls by track.
- New log lines and a running job's progress (each tenth) are read out
  from a status line in the bottom bar.
- The mixer strips' and track headers' buttons, knobs and level boxes are
  24 pixels, like the rest of the app (strips are a little wider, the
  track headers start a little wider).

### High contrast theme
- New **Theme › High contrast**: white text and yellow highlights on
  black, every text colour at 7:1 or more (WCAG 2.2 AAA), 2-pixel edges on
  every control and a 3-pixel yellow focus ring. A test measures every
  colour pair. Also in Settings › App.
- New picture and section on the guide's Accessibility page.

### Pre-render check
- Pressing **Render** first looks the show over and writes what it finds
  to the log as plain-text **ERROR:** (red), **WARNING:** (amber) and
  **TIP:** (blue) lines: clipping in the recording; missing artist, date
  or venue; no dither going down in bit depth; splits off the CD sector
  boundaries for CD audio; a folder name that doesn't follow etree's
  naming; files that will be replaced; true-peak overs for lossy output;
  and missing album art.
- When it finds anything, a window asks **Render anyway** or **Go back**,
  with one-click fixes (**Turn on dither**, **Snap splits to CD frames**)
  and **Don't show this again**. Settings › App turns it back on.
- It never stops a render; the Render button is still greyed for what
  would make a render fail.

### Workflow cues: numbered steps and one main button
- The tabs are numbered steps: 1 Files, 2 Show info, 3 Editor, 4 Render,
  5 Upload; Tools stands apart after a divider. The tab you're on is in
  bold. Nothing is ever marked done: go to any tab, in any order.
- Each step has one main button, filled with the highlight colour and in
  bold, at the bottom right: Next: Show info, Next: Editor, Next: Render,
  Render and Upload. Render's button replaces "Render to output files".
- A status bar along the bottom holds that button, Clear log, a running
  job's progress, and what the button will do or still needs (Render's
  folder, or what's in the way, in red). The log above it starts a little
  shorter, since the status line moved out of it.
- Upload has **Send to** (archive.org, a folder, drive or cloud folder, or
  a .torrent): only that destination's settings are shown, and **Upload**
  sends the folder there. It replaces "Upload to archive.org", "Copy the
  show folder" and "Make .torrent".
- Text hierarchy: titles 18 px bold, section titles 15 px bold, text and
  buttons 14 px (was 12.5), code 13 px. Bold is a real bold weight (Ubuntu
  Bold, Ubuntu Font Licence, like egui's Ubuntu Light).
- Buttons, tick boxes and menus are at least 24 px tall (WCAG 2.2 Target
  Size). The mixer strips and track headers keep their packed controls
  for now.
- The guide's steps are renumbered to match, with a new
  [Moving through the steps](docs/src/getting-started.md#steps) section and
  Upload's [Send to](docs/src/upload.md#send-to); every screenshot is redone,
  and five that were made by hand are now made by the app's tests.

### Demo videos, made from the repo
- A first demo video, an overview of the app and what's new, is built
  from a script in [`docs/video/`](docs/video/README.md): a test drives
  the real app on a generated, made-up show and saves its frames, a free
  voice that runs locally (Kokoro) reads the narration, and ffmpeg puts
  them together with captions and YouTube chapters. After a change to the
  app, `python3 docs/video/make_video.py docs/video/overview.toml` makes it
  again. Nothing in it ships with TaperTools.

## 0.1.19

TaperTools converts more formats: DSD (DSF, DSDIFF, WSD) to PCM, Wave64,
CAF and AU in and out, and MP3, AAC, Ogg Vorbis and Opus files to other
lossy formats or listening WAVs, never to lossless. Convert and Render make
AAC listening copies on Mac and Windows with the system's own encoder.
Screen readers can use the app, every control is named, and Light and Dark
meet WCAG AA contrast with a visible focus ring. The guide describes
recorder file splits accurately, and the About window thanks the people who
helped.

### Settings window and text size
- New **Settings** window (the button beside Theme, or Cmd+, / Ctrl+,).
  **App**: text size, theme and Reduce motion. **New projects**: the
  Render settings and Recording choice every new project starts with,
  with "Use this project's settings" and "TaperTools' own". A project you
  open still keeps its own.
- Text size from 100% to 200% (WCAG 2.2's Resize Text), with Cmd/Ctrl +
  and − in 10% steps and Cmd/Ctrl 0 to reset, anywhere in the app. The
  size is remembered; egui's own unremembered zoom keys are off.
- Reduce motion turns off the slide and fade of menus and sections.
- New guide page, [Settings](docs/src/settings.md); Keyboard shortcuts,
  Accessibility, Getting started and the screenshots show the new button.

### Accessibility: screen readers, keyboard and contrast
- Screen readers can now use TaperTools: the app describes its window
  through the system's accessibility interface (AccessKit), for
  VoiceOver, Narrator, NVDA and Orca. It was built without it before.
- Every button, tick box, menu, slider and text box has a name a screen
  reader reads out, usually the label beside it. About 60 that had none
  now do, and the desktop app's tests fail on any control without one.
- Light and Dark meet WCAG 2.2 AA contrast: hint and help text is
  brighter (it was about 2.7 to 1, now at least 4.5 to 1), links are
  darker in Light, and buttons, tick boxes and text boxes have an edge
  that stands out from the window. A test measures every colour pair.
- The control with the keyboard focus has a 2-pixel ring around it.
- Cmd+1 to Cmd+6 (Ctrl off a Mac) go straight to each tab.
- The Theme menu says the retro themes are for fun and not
  contrast-checked.
- New guide page, [Accessibility](docs/src/accessibility.md); the
  screenshots are redone for the new colours.

### Recorder file splits described accurately
- The Files tab, tooltips, user guide and README no longer say every
  recorder splits at 2 GB and carries on without losing audio. Recorders
  split at different sizes (commonly near 2 GB or 4 GB, some at 1 GB or a
  size you pick), some lose a little audio at the split, and some stop
  recording at the limit. TaperTools' own join still adds and drops
  nothing; the guide now says what it recognises (files just under 2 GiB
  or 4 GiB) and to put parts split at other sizes on one track.
- New guide appendix, [Recorders and split files](docs/src/recorders.md):
  what common taper recorders do when a file reaches its size limit,
  checked against their makers' manuals, what TaperTools does with the
  files, and what it doesn't handle (DAT, MiniDisc, Zaxcom MARF, audio
  interfaces) and why.

### Acknowledgements
- Help › About TaperTools, the macOS About panel, the README and the guide
  now thank the people who are part of the project, starting with Brian
  Price (aka phanophish). They all come from one list,
  `ACKNOWLEDGEMENTS.md`, which says how to add someone.

### AAC listening copies on Mac and Windows
- Convert and Render can make **AAC** (`.m4a`) files, the format Apple
  Music, iPhones and most cars play best, at 96 to 192 kbps (256 on a
  Mac): `taper convert -f aac --aac-kbps 192`. Tags and album art are
  written, as for ALAC.
- AAC is encoded by the computer's own encoder (Core Audio on a Mac,
  Media Foundation on Windows), so TaperTools ships none; on Linux AAC is
  greyed out with the reason.

### MP3, AAC, Ogg and Opus convert, along set paths
- MP3, AAC (`.m4a` and `.aac`), Ogg Vorbis and Opus files can now be
  converted on the Tools tab and with `taper convert`: to another lossy
  format, or to a **listening WAV** (16-bit, named `song.from-mp3.wav` and
  marked inside as transcoded from lossy). Encoder delay and padding are
  removed, so the copy lines up with the original.
- Lossy files can't become FLAC or any other lossless format: those
  choices are greyed out, with the reason when you point at them. The
  Editor, Render and Upload refuse lossy files and listening WAVs.
- The Convert guide has a new
  [What converts to what](docs/src/convert.md#what-converts-to-what)
  table, and the Editor guide lists the formats it opens.
- Decoding uses Symphonia (MPL-2.0) for MP3, AAC and Vorbis, and libopus
  for Opus. No FFmpeg.

### DSD recordings convert to PCM
- DSD (1-bit) recordings, from the Korg MR series, the Tascam DA-3000,
  Sony's recorders and SACD rips, can be added on the Files tab and
  converted on the Tools tab (or with `taper convert`) to 24-bit PCM, or
  straight to FLAC: DSF, DSDIFF (`.dff`, not DST-compressed) and WSD files,
  DSD64 to DSD512.
- DSD64 becomes 88.2 kHz and DSD128 and up 176.4 kHz (96 or 192 kHz for
  the 48 kHz family); **DSD becomes** on Convert and `--dsd-rate` pick
  either. The conversion's filters keep everything to a third of the new
  rate, remove DSD's ultrasonic noise before it can fold back, and line
  the PCM up exactly with the DSD.
- DSD can't be edited or processed: the Files tab says so, and convert
  the files first. `taper test` and Test files check DSD files are
  complete; `taper len` and `info` show their length.

### Wave64, CAF and AU files
- TaperTools now reads and writes **Wave64** (`.w64`, Sony's WAV for
  files past 4 GB, from Sound Forge and Vegas), **CAF** (Apple's Core
  Audio Format, from Logic and GarageBand; read as PCM or Apple Lossless,
  written as PCM) and **AU** (`.au`/`.snd`, Sun/NeXT). They can be added on
  the Files tab, opened in the Editor (with smooth scrubbing), converted
  on the Tools tab and with `taper convert -f w64|caf|au`, and rendered to.
- All three hold 8- to 32-bit and floating-point audio; AU's 8-bit µ-law
  and A-law telephone encodings are refused with a message saying so.
- They hold no tags TaperTools writes, so tags and album art are left
  out, as for SHN and TTA.
- Upload names them (and DSD) as formats neither the Live Music Archive nor
  the Taper's Section takes, and asks for FLAC, as it does for ALAC.

## 0.1.18

TaperTools now hosts VST2 effect plugins, written without Steinberg's SDK
or any other project's code, and finds plugins in folders you add, with a
search box and grouping in the plugin list. The Editor sets up tracks per
source (shared FX groups, stereo join and split, mono), cuts out set breaks
and splits an all-day recording into a show for each band, and zooms and
moves around without a mouse wheel. Setlist lookup asks every site in one
search and reads pasted setlists, and the etree tracker opens in your
browser. Render no longer reports a finished render as an error.

### Editor: zoom and move around with or without a mouse wheel
- **Right-drag or middle-drag** the waveform to slide the view earlier or
  later, for a mouse without a wheel. It never moves the playhead or a
  split, and a right-click that doesn't move is left for menus.
- Moving the view by hand while playing leaves it where you put it, until
  the playhead comes back into view; it used to jump straight back.
- **Page Up / Page Down** move the view nine tenths of a screen, and **F**
  fits the whole show.
- **Zoom in / Zoom out** and the + and - keys zoom around the playhead
  when it's in view, rather than the middle of the window.
- The overview strip has a tooltip listing the ways to move the view, and
  F1 (Cmd+? on a Mac) over the waveform opens the guide's new table of
  every way to zoom and move, by mouse, trackpad and keyboard.
- A recording opened before the Editor was first shown now fits the
  waveform's real width, rather than showing only its first part.

### Setlists: one search, and the sites that keep programs out
- **Look up the setlist** now asks every site that covers the band in one
  search, and **Also found at** lists the other sites that have the show,
  with their song counts, to use instead.
- **Search in your browser** is one menu, beside the lookup, of the sites
  TaperTools doesn't read itself, each opened at the show: the etree
  BitTorrent tracker (bt.etree.org), your own link sources, and any site
  the lookup couldn't read. It replaces the row of Open at buttons.
- **bt.etree.org**: its robots.txt asks every program to stay off the site
  and it's behind a Cloudflare bot check, so TaperTools never reads it.
  The menu opens the tracker's search for the show's date
  (`94-05-04`), its band (the tracker's own band list) and torrents with
  no seeders. The starter list's tracker entry is gone; the built-in one
  picks the band too.
- **Read pasted setlist** reads a torrent's description, an info file or a
  forum post pasted into the songs box: songs under their set headings,
  segues, footnote marks, and the footnotes and notes added to Notes.
- Every API call now honors the site's robots.txt, as pages already did.
  El Goose, KGLW.net, Neighbortunes, Stoopidheads and Melt Base now ask
  programs not to use their APIs, so they open in your browser instead
  (All Things Umphrey's still allows it). A Songfish source of your own
  follows its robots.txt setting.
- A site that answers with a bot check is no longer read, nor its Wayback
  Machine copy; the etree tracker and database are never read, not even
  through a redirect or with `robots.txt = ignore`.
- `taper setlist` lists the sites to look at in your browser when it finds
  nothing.

### Editor: tracks for each source
For a matrix of several stereo sources (a soundboard, a pair of cardioids,
a pair of omnis), the Editor's tracks can now be set up per source. Click a
track's lane header, mixer strip name or processing-panel row to pick it
(Ctrl/Cmd-click adds one, Shift-click a run), then right-click:
- **Group: share one FX chain** puts the picked tracks in an FX group: one
  plugin chain, set once, runs on each of them (one EQ for both cardioids,
  one compressor for both omnis). Their FX buttons say G1, G2... in the
  group's colour; **Ungroup** gives each its own chain back.
- **Join into one stereo track** makes two one-channel tracks one stereo
  track: one header across both lanes, one strip, one EQ, and plugins that
  hear left and right together; its pan is a balance. **Split into L and R
  tracks** does the opposite.
- **Make mono** hears tracks as mono in the centre (a stereo track's two
  sides averaged); **Undo mono** puts them back.

A stereo file now opens as one stereo track (it mixes exactly as its hard
left and hard right tracks did). Projects keep their groups, stereo tracks
and mono switches, and `taper render` uses them. `taper process -t 3+4`
makes a stereo track from the command line, and `,mono` makes it mono.

### Editor: set breaks and a show for each band
- **Cut set break** (B key, or **Cut out as a set break** in a track's
  **…** menu): the track between two splits becomes a set break that Render
  leaves out, as it does a trimmed head or tail. It is darkened behind a
  bracket you can drag, gets a **cut** row in the split list, and gets no
  file or track number. It isn't measured for normalizing. Double-click the
  bracket (or press B in it, or **Put back**) to make it a track again.
  Projects save it, and the info file's seed notes mention it.
- `taper render --cut FROM-TO` cuts out a set break from the command line.
- **Split into shows…**: put a split between the opener and the headliner,
  or between every act of a festival stage recorded all day (**Every
  split** ticks them all; a set break cut out there is left out), give each show its
  band and date, and each part is copied sample for sample into a new
  Broadcast WAV in a folder named the way Render names show folders
  (`goose2026-11-04`), with a project beside it carrying its splits,
  processing, render settings and show details. Open one right away or
  later; Render then makes its show folder inside it.

### Finding plugins
- The Editor's plugin list has a search box: type part of a plugin's name,
  its maker or a kind of effect, and only the plugins that match stay in
  the list, fewer with each letter; Enter picks the first. The list is
  grouped by the kind of effect each plugin reports itself (its VST3
  sub-categories or CLAP features: EQ, Dynamics, Reverb, Restoration,
  Mastering and so on), by maker, or not at all.
- **Plugin folders** (under the plugin list in the Editor) adds folders of
  your own to look in for VST3 and CLAP plugins, for plugins installed
  outside the standard folders. They're saved with your settings, trusted
  like the standard folders, and searched by the command line too: `taper
  plugins add-folder`, `remove-folder` and `folders`.
- The standard folders now follow the VST3 and CLAP documentation in full:
  `/Network/Library/Audio/Plug-Ins/VST3` on a Mac, and `/usr/lib64/vst3`
  and `/usr/local/lib64/vst3` on Linux (where Fedora installs them).
  Folders are searched six levels deep (was three), for installers that
  nest plugins under vendor, product and version folders.
- The guide says which plugins TaperTools can't use and why: effects
  built into a recording program, VST2 instruments and shell plugins, and
  32-bit plugins.

### VST2 plugins
- TaperTools now loads **VST2** effect plugins too (REAPER's free ReaPlugs
  among them), in the Editor's FX chains and with `taper process
  --plugin`, with their own windows, settings saved in projects, and
  latency compensated (also for plugins that report their delay only once
  they've processed some audio).
- They're found in the usual VST2 folders: the folder installers record in
  the Windows registry, `VSTPlugins` and `VST2` folders under Program
  Files, `Plug-Ins/VST` on a Mac and `~/.vst`, `~/.lxvst` and the
  `vst`/`lxvst` system folders on Linux, plus your own plugin folders,
  `VST_PATH` and `LXVST_PATH`.
- Plugins reached through a link inside a plugin folder (as Linux packages
  install them) are now trusted like the rest of that folder.
- No code from Steinberg's VST2 SDK or any other project is in it; the
  guide's new page "How TaperTools' VST2 support was written" says how
  that was checked, and the interface file is offered under MIT and
  Apache-2.0 as well, for the test plugin.

### Fixes
- **Render** no longer shows a finished render as an error. Once the tracks
  were written, the check for files already in the output folder found
  them and said so in red above the button, under the log that reported
  the render done. Tracks the render just wrote now get a plain note
  ("Rendered: … To render again, tick Replace files already there or
  choose another folder"); files TaperTools didn't write are still flagged
  in red, and Render still never writes over anything unless asked.

## 0.1.17

TaperTools' credits are complete: the third-party notices now credit
Apple's Lossless encoder and libebur128, a new Acknowledgments section
thanks the programs that inspired it, and the copyright names Michael B
Lindsey. The app icon's cassette reads TM-KSMO. Upload's cloud folders are
listed once each and include any sync app's folder (Proton Drive among
them) on Mac and Windows. The Editor sets a plugin with a window in its
window, and Show info's ↺ shows only where it would change a set.

### Third-party notices
A licensing review of TaperTools' own code and files found two credits
missing, now added to the third-party notices, the README and the guide:
- The Apple Lossless encoder is derived from Apple's encoder: its copy now
  keeps Apple's copyright and license notice (© 2011 Apple Inc.,
  Apache-2.0), and each changed file says so, as the Apache License asks.
- The loudness meter's K-weighting filter constants come from libebur128
  (© 2011 Jan Kokemüller, MIT); its license text is in the licenses folder.

THIRD_PARTY_LICENSES.html is regenerated (it still named version 0.1.14),
and each license in it now has its own link target (several shared one).
The contributing guide says how to credit code, pictures and text taken
from elsewhere.

The notices also cite the LGPL sections that allow LAME's static linking
(3 and 6(a)) and the VST 3 SDK version and license file the plugin
bindings come from. `repair.rs` names Audacity's copyright at its top. The
README and guide say, next to each byte-for-byte match with shntool or
`shorten`, that TaperTools does it with its own code. The license checks
no longer accept the Unlicense: every crate that offers it also offers MIT.

The third-party notices, the README and the guide have a new
Acknowledgments section. It thanks the programs that inspired TaperTools
(xACT, Trader's Little Helper, CD Wave, Exact Audio Copy, X Lossless Decoder
and, for the Editor, REAPER) and says what TaperTools is compatible with
(shntool's `len`, `hash` and `fix`, and the checksum, cue and info files
traders share). It also says that TaperTools
includes none of their code and isn't affiliated with them.

### Copyright and credit
The copyright line now names the program's author: Copyright © 2026
Michael B Lindsey. The About window, the macOS About panel, the README and
the guide carry the slogan "TEAM KANSASOURI - ARCHIVING SINCE 1997".

### App icon
The DAT cassette's label now reads TM-KSMO instead of DT-60.

### Editor: a plugin with a window is set in its window
The FX chain no longer lists **Settings** sliders under a plugin that has
its own window: they were the same controls as the window, without its
layout, and hard to match up with it. **Open plugin window** is the way
to set it. Plugins without a window of their own still get the sliders,
and so does a plugin whose window won't open.

### Upload: cloud folders found once each, Proton Drive added
**Cloud folders found** no longer lists the same folder twice when it can
be reached two ways (on a Mac, `~/OneDrive` is usually a link to
`~/Library/CloudStorage/OneDrive-Personal`), leaves out empty folders
that an app installed but never signed in leaves behind, and finds Proton
Drive's folder. Every sync app's folder now shows, whatever the
service: on a Mac every folder in `~/Library/CloudStorage`, on Windows
every sync folder apps have registered with Windows. When one service
has two accounts, each button names its account, for example "OneDrive
(Personal)" and "OneDrive (Contoso)".

### Show info and Editor: ↺ only where it changes a set
A set you picked by hand that is the same as the one the setlist gives
(for example, the rest of Set 1 after picking Soundcheck for the first
track) now looks like the setlist's own: grey, with no ↺ beside it. A
white set with a ↺ is one where giving it back to the setlist would change
something, and the ↺'s tooltip names the set it gives back ("Back to the
setlist: Set 1").

## 0.1.16

Uploads to archive.org's Taper's Section follow the archive's own guide:
long descriptions are written after the files go in, so archive.org no
longer refuses the upload, and the upload goes where the band's Live
Music Archive look-up says. Checking files against checksum files shows
every file's result in Tools › Checksums and checks, and can start from a
show folder or a dropped checksum file. Render's folder presets show this
show's own name, and the guide explains when dither matters.

### Fixed: uploads to the Taper's Section
Checked step by step against the archive's guide, "Uploading to Taper's
Section" (`tsupload.pdf` in archive.org's `lmaupload` item).
- The description is the whole info file, which is too long to send in
  the headers that go with each file: archive.org could refuse the
  upload outright. Long details (the description, and long notes) are now
  written to the item with archive.org's Metadata Write API once the
  files are in, trying again for about ten minutes while archive.org
  makes the item. If it still can't, the upload stands and the log says
  to click **Update details on archive.org** later.
- The info file used as the description is the one named after the show
  folder, as Render writes it, not just the first `.txt` (which could be
  a checksum or fingerprint list).
- The guide calls tagging essential: tracks missing the artist, title,
  date or venue tag get a reminder, for the LMA too.
- An item that went up without the `taperssection` subject can't be moved
  by the LMA's admins: **Update details on archive.org** now adds it,
  keeping the item's other subjects.
- Matched against an item uploaded by hand through archive.org's own
  uploader: the Taper's Section's only subject is now `taperssection`
  (no `Live concert`), and its identifier must be etree style, the band's
  abbreviation then the show date (`wgb2026-12-09`), as the guide asks:
  it can't change later.
- **Upload to** is no longer a choice: TaperTools looks the band up on
  the LMA by itself once Show info has it, and a band with an LMA
  collection goes there (under its policy notes) while one without goes
  to the Taper's Section. An uploader who didn't know the band has an LMA
  collection can't send its show to Community Audio by mistake, and a
  show the band keeps off the LMA doesn't fall back to the Taper's
  Section. Only the collection's existence counts for the Taper's
  Section, not the notes in it, and its taping policy link is now
  optional (the uploader still confirms the band is taper-friendly).
- Other recordings of the show are now also looked for anywhere in
  Community Audio under the band's name, so one uploaded without the
  `taperssection` subject isn't uploaded again.
- New: **More subjects** on the Upload tab adds your own subjects
  (topics), separated by semicolons as on archive.org's form (`Team
  Kansasouri; bluegrass`), to LMA and Taper's Section uploads alike, and
  is kept for the next show.
- New: **Open archive.org's uploader** (Taper's Section only) opens
  archive.org's own web uploader, the way the guide uploads, with the
  identifier, title, creator, date, subjects and details filled in, so a
  show can go up without S3 keys. A long info file is copied to the
  clipboard to paste into Description.
- The log and the user guide say where to write (`LMA@archive.org`) to
  have earlier Community Audio uploads moved, or with questions.

### Checking checksum files
- **Tools › Checksums and checks** now shows a check's results in the
  section itself, not only in the log: a summary line (how many files were
  checked, and how many failed), then a list for each checksum file with
  every file marked **OK** or **FAILED** and why (doesn't match, missing).
- Making and checking checksum files are now separate rows. The ffp, md5,
  st5 and sfv choice is under **Make checksum files**, beside **Create, one
  per folder**, since it only applies there.
- New ways to start a check: **Choose a show folder…** finds every
  checksum file in a folder and its disc folders, **These files' folders**
  checks the ones beside the Files tab's files, and checksum files dropped
  on the window are checked at once. The right-click menus' Verify
  checksums shows its results in the same list.
- The log names each checksum file as it's checked and ends each with a
  summary line.

### Render: folder presets show this show's name
- Render's folder name **Presets** list showed `goose2026-11-04` and
  `goose2026-11-04.flac24 (etree)` for every show: fixed examples, not a
  show remembered from before. It now shows what each preset names this
  show's folder (`wgb2026-12-09`, `wgb2026-12-09.flac24 (etree)`), and
  the pattern itself (`{abbr}{date}{extra}`) until Show info has the band
  and the date. Hover over a preset to see its pattern.
- Where each wildcard's value comes from is now in its hover text under
  the boxes, the Folder name and File names tooltips and the guide's
  wildcard table: `{extra}` is Show info's **Name extra**, `{abbr}` its
  **Abbreviation**, `{date}` its **Date**, and so on.

### Dither explained for 24-bit renders
- The Render tab's Dither tooltip and hint, the guide's
  [Dither](docs/src/render.md#dither) section, the glossary, the Resample
  tool's page and the README now say when dither matters: going to
  16-bit (CDs), keep it on. Going to 24-bit (a 32-bit float recording to
  24-bit FLAC, say) it's optional: the rounding is about 140 dB down, far
  under the hiss every real recording already has, so tpdf and none sound
  the same. tpdf stays the default, since it's harmless at 24-bit. The
  guide also notes that a 32-bit float recording peaking above 0 dBFS
  clips in a 16- or 24-bit file, with or without dither.

## 0.1.15

Print case inserts and J-cards for CDs, DVDs, cassettes and DATs as a
PDF, and add your photos from the show to the upload, with phone HEIC
photos turned into JPEG and their GPS position removed. In the Editor,
Space stops and goes back to where you started, dragging the playhead
scrubs like a reel to reel, new keys go from split to split, a split is
named by clicking its name and then a song, and names stay in order after
deleting splits. The mixer and toolbars no longer draw over each other in
a small window. Render shows only the settings that apply to the format
and can render just the tracks you pick. The info file's Recorded @ and
Seeded @ lines are right, and Show info keeps the spaces you type.

### Print case inserts and J-cards
- New: **Tools › Print case inserts** (and `taper insert`) makes
  inserts for a show's cases: a CD jewel case's front insert and tray
  card, a DVD case's wrap, and cassette and DAT J-cards. Each has the
  band, date, venue and setlist (from Show info, the Editor's tracks or a
  finished show's info file) and up to two pictures, at their real sizes
  on plain Letter or A4 paper with cut and fold lines, as a PDF. Long
  setlists are set smaller and in columns to fit.

### Upload: photos from the show
- **Show photos**, a new section at the top of the Upload tab, adds a
  taper's pictures from the show (the stage, the band, the ticket) to the
  show folder, so the archive.org upload, a copy and a torrent carry them.
  Pick them with **Add photos…** or drop them on the window.
- Phones' HEIC photos become JPEGs (archive.org shows only JPEG, PNG and
  GIF), decoded by TaperTools itself; photos are turned upright, and
  shrunk to 1000 pixels as the Live Music Archive asks unless you untick
  it. Your originals aren't changed.
- **Remove where each photo was taken** (on by default) takes the GPS
  position out of each photo and changes nothing else.
- archive.org shows the first picture by name next to its player and
  makes the item's thumbnail from it: the photo you pick for the player
  is named `…_cover.jpg` so it comes first, the others `…_photo01.jpg`
  and on. The tab names the picture archive.org will show.
- Upload checks the folder's pictures: a `.jpg` that is really HEIC (which
  stops archive.org making the MP3s) stops the upload; HEIC, WebP or TIFF
  pictures, pictures over 500 kB and pictures with a GPS position get a
  warning.

### Editor: Space goes back to where you started
- The Space bar is now play / stop, as in most recording programs: stopping
  puts the playhead back where you started playing, so the next Space plays
  the same passage again. Before, Space paused, and the next Space carried
  on from there.
- A new **Return on stop** checkbox beside the transport turns that off,
  for the playhead to stay where the audio stopped; it is on to begin with
  and kept between sessions. The Stop button follows it too, and the
  **Play / Pause** button still pauses where you are.

### Editor: scrub like a reel to reel
- Dragging the playhead now plays the audio under it, the way rocking a
  tape machine's reels by hand does: slow drags sound slow and low, fast
  ones fast and high, and dragging back plays it backwards. Hold still and
  it coasts to a stop and goes quiet. The sound eases between speeds so a
  jerky hand doesn't crackle, and a long jump fades out and back in.
- If it was playing when you grabbed the playhead, it plays on from where
  you let go.
- A new **Scrub** checkbox beside the transport turns it off, for the
  playhead to move silently; it is on to begin with and kept between
  sessions.

### Editor: keys to go from split to split
- **Option+Left / Right** on a Mac (**Alt+Left / Right** on Windows and
  Linux) go to the previous / next split and select it, also while
  playing, which keeps on from there: play, then press it again and again
  to hear the first few seconds of each track. Back goes to the start of
  the track you're hearing, or within its first second to the split
  before, as on a CD player.
- **Home / End** and the **Start** button now go to the trims when the
  show is trimmed; pressed again, to the recording's own start or end.
  **Cmd+Left / Right** (Ctrl+Left / Right off a Mac) do the same, for
  keyboards without Home and End.

### Editor: putting the names right after deleting splits
- Clicking a split's name and then a song under **Not on a split yet** now
  names that split. Before, it did nothing unless you had clicked the
  split's number first. The song replaces any name the split had (that
  name goes back under **Not on a split yet**), the next split is
  selected so you can click the songs in order, and Undo takes each one
  back.
- Deleting a split takes its name with it, so the names after it end up
  one split early. A **Keep names in order** button now appears above the
  split list, with the name that went, and puts that name back on the
  next split and moves the later names down. Deleting several splits in a
  row adds them to the same button, so two false splits are put right
  with one click; Undo takes it back.

### Nothing drawn over anything else in a small window
- Mixer strips keep their buttons and names in place however short the
  dock is: pan and FX stay at the top, the level readout, M/S/Ø and the
  track's name stay at the foot, and only the fader and meter get shorter,
  as on a mixing desk. Before, a shorter dock pushed M/S/Ø over the names.
  The dock can no longer be dragged shorter than the shortest strip; in a
  window too small for that, the strips scroll. A name too long for its
  strip is shortened with "…" (point at it for all of it) instead of
  spilling into the next strip. The master strip works the same way.
- In a narrow window, **Open project…**, **Save project**, **Theme** and
  **Help** move to a row of their own under the tabs instead of covering
  the Upload and Tools tabs.
- The Editor's "4 tracks" label is no longer drawn under the ruler when the
  lanes are squeezed, and a lane too short for its buttons shows its colour
  stripe rather than buttons cut in half.
- Mixer buttons (M, S, Ø, Mono, FX) now have names for screen readers.

### Render: only the settings that apply to the format
- The Render tab shows only what applies to the format being rendered.
  Rendering a show to FLAC and then to MP3 left **.ffp** greyed out but
  still ticked; now it's shown only for FLAC. Bit depth and dither are
  shown only for the lossless formats, and each format lists only the
  depths it can hold (SHN 16-bit, APE and TTA 16 or 24, FLAC and ALAC no
  float). Sample rate isn't shown for Opus, which always runs at 48 kHz,
  and **Write tags from Show info** isn't shown for SHN and TTA. A hidden
  setting keeps its value for when you switch back.
- Hidden settings take no effect: MP3, Ogg and Opus now get the processed
  audio at full precision, with nothing rounded off or dithered before
  the encoder (before, a 16-bit choice left over from a FLAC render added
  dither noise to the MP3s), and the info file no longer mentions a bit
  depth for them. `taper render` does the same, and warns when it's given
  an option that doesn't apply (`-b` with `-f mp3`, say).
- A bit depth the format can't hold (a 24-bit recording as SHN) is caught
  before anything is written, with a line saying which depths fit.
- Tools › Convert shows **.ffp** only for FLAC too.

### Render: only the tracks you pick
- **Render** now offers **All tracks** or **Only the tracks I pick**. The
  second lists the show's tracks (number, title, length, set, file name)
  to tick, with **All** and **None**: render one fixed song again
  without rendering the whole show.
- A picked track comes out exactly as from a whole render, with the same
  name, number, tags, level, processing and dither. The checksum files,
  cue sheet and info file list every track of the show in the folder.
- `taper render --tracks 3,7` does the same.

### Info file: Recorded @, Seeded @ and seed notes say what happened
- **Recorded @** names the recorder's file properly. A pair of ISO tracks
  from a Sound Devices MixPre-6 II poly WAV reads `WAV (BWF), 32-bit float
  / 48 kHz, 4-track poly WAV, ISO tracks 3 (Ch1) and 4 (Ch2) as L/R`
  instead of `WAV, 32-bit float / 48 kHz, 1 channel`, both when the
  channels were picked from the poly WAV and when ISO files exported from
  it were opened (the poly WAV beside them is matched by name, channels,
  rate and length). Channels read `mono` and `stereo`, and `(BWF)` says
  the recorder wrote Broadcast WAV metadata.
- **Seeded @** gives the encoder settings, following the Render tab:
  `MP3 (LAME V0 VBR, ~245 kbps), 48 kHz, stereo`, `FLAC (level 8), 16-bit
  / 44.1 kHz, stereo`, `Ogg Vorbis (q6, ~192 kbps)`.
- **Seed notes** are on by default (a profile saved with them off keeps
  them off) and also list EQ, track levels and polarity in the mixer,
  recentering, stereo width, gain, external plugins named only by their
  kind (`External VST3 plugin processing`) and the format change
  (`Converted from WAV to FLAC (level 8)`), besides fades, normalizing,
  dither, resampling and sector boundaries.
- In a hand-edited info file, Recorded @, Seeded @ and the seed notes
  keep following the settings, at Render too, until you change them; a
  line you changed stays as you typed it.

### Show info: fixes
- Spaces typed in **Edit profiles** (Taper, Source, Lineage, Transfer by,
  Notes and the rest) no longer vanish: each box trimmed its text after
  every key, so "Sam Okafor" came out "SamOkafor". The same went for a
  profile's folder tags and the Artists of your own setlist sources. The
  text is now kept as typed, and tidied when the profile is saved.
- **City** follows archive.org's Live Music Archive form: `City, ST` in
  the US and Canada (`Ithaca, NY`, `Toronto, ON`), `City, Country`
  elsewhere (`London, England`). Typed another way (`Ithaca, New York`,
  `Toronto, Ontario, Canada`), a button under the box offers that form,
  and a city with no state or country gets a reminder.
- The album art picker (Show info and Edit tags) takes `.jpeg` pictures
  on macOS, and every file picker now finds files whose extension is in
  capitals (`COVER.JPG`, `SHOW.CUE`) on Linux.

## 0.1.14

Fixes from a code review of what 0.1.13 added. Large downloads from
archive.org no longer fail after two minutes, and a file archive.org
doesn't have isn't asked for again. Upload no longer refuses an audience
tape recorded near the board, or a lineage that only mentions iTunes or
MP3; it asks you to confirm instead. Your own setlist sources no longer
take over sites TaperTools reads itself, sources files saved by any
editor are read, and Live Music Archive setlists keep their order.
Progress windows draw ten times a second instead of thousands.

### Download from archive.org: large files finish
- A file that took more than two minutes to download failed, all three
  tries: the two-minute limit was on the whole file, not on a stalled
  connection. Over a home connection that was every large FLAC or WAV.
  Now only two minutes without a byte counts as a stall; a long download
  that keeps moving takes as long as it needs.
- A file archive.org no longer has (404) or won't give out (403) isn't
  asked for again, with half a minute's pause between; **Stop** now works
  at once while archive.org has asked TaperTools to wait; and a download
  that runs longer than the size archive.org lists stops there.

### Upload: checks that stopped legitimate shows
- An audience tape whose source says where the microphones were near the
  board ("front of board", "behind the soundboard") was read as a
  soundboard, and the upload was refused for every band with `NoSBD`.
  "FOB" and "front of board" now count as an audience tape, and Radio
  Shack microphones no longer count as a radio broadcast.
- A pre-FM tape for a `NoSBD` band went up without a question; you now
  confirm it isn't a soundboard, as pre-FM feeds come off the broadcast's
  board.
- A lineage that mentions iTunes or Apple Music (which also rip CDs
  without loss, to AIFF or Apple Lossless) or a lossy format that isn't a
  step of the chain ("FLAC, no MP3 anywhere") no longer stops the upload:
  it adds a statement to confirm. MP3, AAC, Ogg or Opus as a step of the
  chain (`mp3 > Audacity > flac`) still stops it.
- When archive.org stayed busy through every retry, the error left out
  archive.org's own message.

### Setlists: your own sources
- With the starter sources file, a pasted setlist.fm link was read by the
  general page reader instead of through setlist.fm's API (and saved for
  good rather than for setlist.fm's 7 days). A link source of yours no
  longer takes over a site TaperTools reads itself; a Songfish source of
  yours still does.
- Setlists from the Live Music Archive came out of order when the track
  numbers in the file names have no leading zeros (`t1`, `t2` ... `t10`).
- A band with a comma in its name (Earth, Wind & Fire) is matched whole in
  a source's artists.
- A sources file saved as Windows "ANSI" or "Unicode" read as empty, and
  saving then replaced it; one saved with a byte-order mark lost its
  first source. Both are now read, and saved back as UTF-8. The file (and
  the choice of its folder) is now written to a temporary file first, so a
  crash can't leave it half written.
- Show info read TaperTools' settings from disk on every frame to find the
  sources file; it now looks once a second.
- Windows: **Open in text editor** and **Show folder** run Windows'
  Notepad and Explorer by their full path, so a program with the same name
  in TaperTools' own folder (often Downloads) can't run instead. On the
  Mac, `open` is run by its full path too.

### Progress
- Fast copies, downloads and uploads sent the progress window thousands
  of updates a second, each waking the app to draw; it now gets ten.
- Command line: the progress line no longer shows `←[K` at its end in
  Windows consoles that don't read escape codes.

### CI
- `retry-no-runner.yml`'s scan every 15 minutes also looks at runs that
  timed out, as its run-by-run check already did.

## 0.1.13

This release works with archive.org the way its own tools do. Uploads now
go up with each file's MD5, so archive.org refuses a damaged copy, and an
upload that stopped can be finished, sending only what's missing. The
band's policy notes are read fresh before every upload, and recordings of
the same show already on archive.org are listed. **Check on archive.org**
compares an item with the folder and shows its MP3s and views, **Update
details** fixes an item after uploading, and **Tools › Download from
archive.org** brings a show down with every file checked. Long jobs now
open a progress window with percent, sizes, speed and time left.

### CI: jobs that got no runner are re-run by themselves
- When GitHub cancels a job because no runner took it (this keeps
  happening to the macOS Apple Silicon runners, and 0.1.12 took five
  tries to publish), the new `retry-no-runner.yml` workflow re-runs the
  failed jobs, on pull requests, `main` and releases. It re-runs only
  when every failed job got no runner, never after a real failure, and
  stops after 6 attempts.
- The Mac command-line program and desktop app now build in one job, so a
  full build needs one fewer Mac runner.

### Upload: verified files, and finishing an upload that stopped
Ideas from archive.org's own `ia` tool and developer documentation:

- Every file goes up with its MD5, and archive.org refuses a file that
  arrives different from the one on disk.
- **Finish my earlier upload with this identifier** picks up an upload
  that stopped or failed: TaperTools compares the folder with the item's
  files and MD5s on archive.org and sends only what is missing or
  different (keeping the old copy of a replaced file in the item's
  history). Before, the "identifier already taken" check refused it.
- Uploads use archive.org's express queue, ask before sending a file
  (`Expect: 100-continue`) so a redirect doesn't send a large file twice,
  and stop instead of retrying when archive.org's spam filter refuses.
- The deprecated `year` field is no longer sent: archive.org reads the
  year from `date`.

### Upload: the band's latest policy notes, and recordings already there
- **Find the band** reads the band's policy notes from its collection's
  live record (archive.org's search can be days behind), and the upload
  reads them again first: if they changed, it stops and asks you to read
  them again.
- The Upload tab lists recordings of the same show already on
  archive.org (in the band's LMA collection, or in the Taper's Section),
  and asks you to confirm yours isn't a copy of one: the LMA removes
  duplicates.
- When archive.org asks TaperTools to slow down (429 or 503 with
  `Retry-After`), lookups wait as long as it asks (up to two minutes) and
  try again, as archive.org's guidelines for automated tools ask.

### Upload: check an item on archive.org
**Check on archive.org** compares an uploaded item with the show folder,
file by file and MD5 by MD5, and shows archive.org's tasks on it (taking
files in, making the MP3s, anything that failed), with a link to the
item's progress page, and how often the show has been viewed or
downloaded (archive.org's Views API).

### Upload: fix an item's details after uploading
**Update details on archive.org** brings an uploaded item's title, date,
venue, source, lineage, taper, setlist and notes up to date with Show
info, changing only what differs (archive.org's Metadata Write API, with
each old value checked first so nobody else's change is lost). The
identifier and collection never change, and the upload's checks and
confirmations apply.

### Progress windows with time left
Every long job now opens a progress window: the step it's on, a percent
bar, how much is done and left (gigabytes for uploads, downloads, copies,
imports and torrents; audio time for renders, rips and burns; files for
batches), the speed (MB/s, "42× real time", "8.0× speed"), the time so
far and the time left, worked out from the last 20 seconds. **Hide**
keeps it in the bar above the log while you work; **Stop** asks first
while a burn is writing, since stopping then ruins the disc. The log gets
a progress line about every tenth of the way and a summary at the end
(how long, how much, average speed), and `taper render`, `rip`, `burn`,
`import` and `download` show the same progress line on the terminal.

### Download a show from archive.org
**Tools › Download from archive.org** (and `taper download`) brings an
archive.org item down as a show folder: the uploader's files (or every
file with `--all`), each checked against archive.org's MD5 and size before
it gets its name, damaged files fetched again, and files already there
kept, so a stopped download can be run again. Handy for old SHN shows
that live on only at archive.org.

## 0.1.12

Setlists and uploads. Show info can now open your own setlist sources:
TaperTools ships a starter list of 32 sites (fan databases, trading
trackers, Usenet and more) in a plain text file you can edit in the app
or in any text editor. When a date isn't found, it offers nearby shows
for bands that repeat their sets, and it fills the band's abbreviation
from the Live Music Archive. The Upload tab now helps uploaders follow
the Live Music Archive's, Taper's Section's and each band's rules.

### Upload: keep uploads within the bands' and the archive's rules
archive.org doesn't screen Live Music Archive or Taper's Section uploads,
so the Upload tab now helps uploaders follow the rules:

- The archive.org section opens with the LMA's and the Taper's Section's
  rules; nothing can be uploaded until you've ticked that you've read
  them (again whenever they change).
- **Find the band** brings the band's policy notes from its LMA
  collection and shows them, with their "Limited Flag" shorthand spelled
  out. A soundboard for a `NoSBD` band (likewise `NoMatrix`, `NoAUD`,
  `NoFM`, `NoFOB`) stops the upload; flags such as `LimShows`, `LimUp` or
  `ApproReq`, and notes that mention the show's date, must be confirmed.
- A source or lineage that mentions nugs, livedownloads, Bandcamp,
  YouTube, a webcast, SiriusXM or MP3 stops the upload.
- The single "the band allows it" box is now a list to tick for every
  upload: not commercial, not a stream rip, the policy notes read (or,
  for the Taper's Section, not studio material and the band
  taper-friendly).
- Taper's Section uploads need a link to the band's taping policy, which
  goes in the item's notes for the LMA's admins.
- Fixed: when no LMA collection was named exactly like the band, **Find
  the band** still filled in the closest one, so a show could go to
  another band's collection. Now only a match fills it in, or the closest
  when you click **Use it: it's the same band**; the collection can no
  longer be typed in.

### Your own setlist sources
- **Show info › Setlist › My setlist sources** keeps setlist sites of
  your own in `setlist-sources.txt`, a plain text file (`[Site name]`
  then `key = value` lines, `#` for comments) in a folder you choose.
  Edit it as a list or as text in the app, or in any text editor; the
  app reads it again when it changes, and keeps your comments.
- It starts with 32 sites: fan archives (Everyday Companion, Deadlists,
  Brucebase, DMB Almanac, Brownbase, U2gigs ...), the official live
  stores (LivePhish, nugs.net), Relisten, the trading sites The Traders'
  Den, Dimeadozen, bt.etree.org and SHNFLAC, the etree database, the
  Taper's Section forum (sign in in your
  browser), a Google search for shared Google Drive show folders, and
  Usenet's old
  rec.music.gdead and rec.music.phish posts on Google Groups. Lines that would have
  TaperTools read a site whose robots.txt asks programs not to are
  commented out, with a note on what turning them on means.
- A source is usually a **link**: an **Open at** button beside **Look up
  the setlist** opens the show's page (its link with the date filled in,
  such as `{yyyy}-{mm}-{dd}`) or a search page in your browser, and you
  copy the songs in or paste the link. TaperTools has no per-site reader
  for these, so nothing breaks when a site changes. A site with the
  Songfish API is looked up for you, like El Goose.
- Built-in sites can be turned off in the same file.
- A source can ignore the site's robots.txt for pasted links; following
  the site's terms is then up to you.
- `taper setlist --sources` lists your sources too, and `--source` takes
  their names.

### Nearby shows
- When a show isn't found, **Try nearby shows** (`taper setlist ...
  --nearby 3`) finds the band's nearest show up to 3 days either side and
  puts its songs in the box as a guide to what to listen for, without
  filling in or crediting anything else. Most bands outside the jam world
  play much the same set night after night.

### More setlists
- The **Live Music Archive** is asked last, after setlist.fm: the track
  titles of the show's most-downloaded recording in the band's
  collection, with its venue and city. Useful when you taped a band whose
  songs you don't know. It needs no key.
- A setlist from a Live Music Archive recording also fills in the band's
  abbreviation for file and folder names (`gd` from `gd1977-05-08...`)
  when all TaperTools had was the band's initials.
- **Melt Base** (meltbase.com, Melt) joins the Songfish sites.
- A setlist with no set names (the Live Music Archive's) is written to
  the info file as its songs alone, without an empty "`: `" label.

## 0.1.11

Fixes from a full code review and security review of 0.1.10. Most are
for crafted or damaged files; normal recordings process exactly as before.
Three changes you may notice:

- `taper profile set` no longer saves archive.org keys, and keys saved
  in `profiles.toml` by earlier versions are removed (see "Security: keys
  and setlist lookups"). Uploads keep using the system keychain.
- A project opened from a different folder than the one it was saved in
  no longer keeps Render's output folder or **Replace files already
  there**; choose the folder again.
- MP3 from a float source holds samples to +24 dBFS and turns NaN or
  infinite samples into silence.

Still to test by hand on real hardware: the burn capacity check on macOS
(left conservative), drives that report short reads, and case-only
renames (`taper name`, Render) on Mac volumes.

### Security: crafted files that crash or hang
- MP3 output from a float file holding NaN, infinite or absurdly loud
  samples no longer stops the whole program (LAME's own checks aborted
  it). Such samples become silence or are held to +24 dBFS; files from
  integer sources and normal float recordings encode exactly as before.
- Opening a crafted ALAC (.m4a) file, a WAV with a huge number of markers
  or a long iXML chunk, or a torrent listing a huge number of files, no
  longer takes minutes or hours: these are now read in one pass.
- A crafted Shorten file can no longer make TaperTools hold gigabytes of
  samples while decoding: the limit on samples waiting for the other
  channels now counts all channels together.
- TTA output refuses a source whose sample rate is above what TTA can
  store (8,388,607 Hz), instead of holding all of the audio in memory.

### Security: temporary files, cue sheets and Fix SBEs
- Burn's read-back check, CD ripping, burning on Windows and the Windows
  right-click menu installer make their temporary files exclusively,
  under names no one can guess, readable only by you on macOS and Linux.
  Before, the check's file in the shared temporary folder had a
  predictable name and would follow a link another user left there.
- Burning from a cue sheet uses only files in the cue sheet's folder (or
  below it), like checksum files: a cue sheet from someone else can't
  name a file elsewhere on the computer and have it burned.
- On Windows, the right-click menus use Windows' own `reg.exe` by its full
  path, never one in TaperTools' folder.
- Tools › Fix SBEs refuses an output folder that would replace the
  originals, as the guide promised. `taper fix` in place still needs
  `--force`, and the fix now refuses to replace any existing file,
  originals included, without it.

### Security: dependency advisories
- serde_json updated to 1.0.157 (and serde to 1.0.230, replacing a yanked
  release). serde_json 1.0.154 could run out of stack on crafted JSON
  (RUSTSEC-2026-0650), which a web page read by `taper setlist --url`
  could trigger.
- A new workflow (`.github/workflows/advisories.yml`) checks `Cargo.lock`
  against the RustSec advisory database whenever dependencies change and
  every Monday.

### Security: project files and plugins from someone else
- A project opened from a different folder than the one it was saved in
  (moved, copied, or someone else's) no longer keeps Render's output
  folder, the folder to make the show folder in, or **Replace files
  already there**. Render puts the tracks next to the recording until you
  choose a folder, and the status line says so. A project opened where it
  was saved (including the one Render saves with the tracks) keeps them.
- Looking for a project's files that moved never leaves the project's
  folder: a relative path or one with `..` is taken inside it, never from
  the current folder or above it.
- `taper process --plugin NAME` and `taper plugins params NAME` take NAME
  as a bundle path only when it ends in `.vst3` or `.clap`; a plain name
  is only looked up among the installed plugins, never as a folder where
  the command runs.
- A plugin is loaded from the same resolved path that was checked against
  the plugin folders.
- A project's saved plugin parameters are applied once each (the last
  value wins), and a project listing an implausible number is refused
  instead of keeping the app busy.

### Fixed
- Apple Lossless: encoding no longer stops with a crash when the last
  packet of hard-to-compress audio (noise, or very loud material) is 4095
  frames long in a mono file or a 3-, 5- or 7-channel one. The packet
  buffer now has room for everything an ALAC packet can hold.
- Shorten: files made with LPC (`shorten -p`) now decode correctly. The
  decoder read an LPC block's fields in the wrong order and left out
  shorten's rounding offset, so such files played as noise or were called
  damaged. Files made without `-p` (the default) were never affected.
- Ripping: a sector the drive couldn't read on one pass no longer counts
  the silence put in its place as a read. A sector that read well once and
  then failed kept silence and was called suspicious; it now keeps the good
  read. A sector that failed on the first pass but then read well every
  time was still listed as unreadable, so Repair from the log would have
  replaced good audio; it is now listed as corrected. A re-read where some
  sectors of the stretch fail still counts for the others.
- Ripping: a drive answer whose table of contents or CD-Text says it is
  shorter than its own header, or that puts track 1 before 00:02:00, is
  refused with a message instead of crashing (or reading wrapped-around
  positions).
- CD images (BIN/CUE) with one `.bin` per track: the pregap at the start
  of each file (before its track's INDEX 01) was dropped, losing that audio
  and the gapless join. It now goes on the end of the track before, as it
  already did for single-file images.
- FLAC files whose header gives no length (0 samples, as encoders writing
  to a pipe leave it) are measured by decoding them once. They were taken
  as 0 seconds long, so Render refused them and converting one wrote a WAV
  whose header said it was empty.
- Burning a show that is one file with a cue sheet no longer decodes the
  file from the start again at every track. The burner waits on that
  stream, so long shows could stall at track changes and risk a buffer
  underrun; the file is now read through once.
- Checking a burn when the reading drive's read offset isn't set no
  longer suggests a write offset (the desktop app's **Use it**): the shift
  it found could be the read offset, and using it would have shifted
  every later burn. The log says the audio is shifted and asks for the
  read offset instead.
- Burning on Linux and Windows: a show that fits the disc by its own
  count (up to 79:57.74 on an 80-minute CD-R, as Show info plans discs)
  is no longer refused for being 2 seconds too long.
- Burning on Linux: after a burn, **Look again** listed only the burner
  just used (libburn kept it as the only drive to scan); every drive is
  listed again. **Look again** is off while a burn runs, when it emptied
  the list. A drive that never gets ready stops the burn after a minute
  with a message instead of waiting for ever.
- Tags: a field that appears more than once, such as two ARTIST lines for
  a band and a guest, or two SOURCE lines, now keeps every value. Convert
  kept only the last ARTIST (or other standard field), and writing any tag
  kept only the last value of a repeated custom field.
- ReplayGain: `taper replaygain --no-album` now removes album gain left by
  an earlier run instead of keeping it next to the new track gain.
- WavPack: testing a hybrid file without its `.wvc` correction file
  reported it as damaged (its MD5 didn't match). It's now reported as
  lossy: it decoded cleanly, but only the lossy part is there.
- Import from disc: stopping while the copies were being checked could
  leave a partial check that the report counted as passed; the import is
  now reported as stopped. Looking for missing files by checksum reads
  each checksum file once (with the usual 16 MiB cap) instead of once per
  missing line, and stops as soon as you press Stop.
- `taper name`: an abbreviation with a digit now gets a hyphen before the
  date (`sts9-2026-11-04`), as Render's names and the suggested archive.org
  identifier do; such names are read back too, so their dates are found.
  Dates written `1977/05/08` are read. Renames that only change letter
  case (on macOS and Windows, where those are the same file) no longer stop
  with "already exists", for files or the folder.
- Info file: when tracks with no set (tuning, say) sat between two sets on
  a disc layout, the later set heading showed the wrong time (often the
  tuning's). Each set heading now shows its own time, with the tracks
  listed under it.
- `taper split --every` with 0, `NaN`, infinity or a step shorter than one
  CD sector (or sample) is refused; it used to run until it ran out of
  memory.
- `taper process -o show.WAV` (an upper-case WAV or AIFF name) no longer
  copies tags into the file; WAV and AIFF stay untagged for trading, as
  with a lower-case name.
- A cue sheet with a huge time no longer wraps around to a wrong split
  point (the split is refused as past the end), and tagging split tracks
  from a cue sheet that starts at TRACK 00 no longer overflows.
- Remove DC offset: 32-bit integer and 64-bit float files kept only
  32-bit float precision (about 24 bits), so more than the offset
  changed. The offset now comes off the samples as stored, and the rest
  of the audio is bit for bit at every depth.
- Repair from a rip log: a log naming a file outside its own folder
  (`../`, or an absolute name) is refused before anything is read or
  written, so a log from someone else can't reach other files.
- Polyphonic WAV: ISO tracks, and channels picked for Render or Process,
  no longer carry the recording's other chunks (`axml`, `chna`, `_PMX`,
  `LIST` and so on), which describe all its channels. As the guide says,
  those stay only on a whole, unchanged copy.
- The default profile's info file style and file and folder names are now
  used when the app starts, and choosing a profile in Tools › Info file
  for a finished folder brings them too, as choosing it on Show info does.
- Show info: the Abbreviation box can be emptied and retyped; it used to
  fill itself in again the moment it was empty. An abbreviation the app
  filled in stays "filled in" when a project is saved and opened, so it
  still follows the artist.
- Editor: importing a cue sheet whose tracks all start after the end of
  the recording left no splits, and Show info then crashed. The splits
  now stay as they were, with a message.
- Render: file name problems are shown in the theme's error and warning
  colours, readable in light themes too.
- Windows: Import from disc from a drive's right-click menu got the drive
  as `D:"` and found nothing; it gets `D:\` again.

### Security: keys and setlist lookups
- `taper profile set` no longer takes `--archive-access-key` and
  `--archive-secret-key`. They saved the archive.org S3 keys in plain text
  in `profiles.toml`, though nothing used them there: uploads keep the
  keys in the system keychain. Keys saved that way are removed from the
  file the next time it is read. If you used these options, consider
  making new keys at archive.org/account/s3.php.
- The setlist.fm and phish.net API keys are only ever sent to those
  sites: a redirect elsewhere is reported as an error instead of being
  followed with the key.
- Setlists read from the web have control characters removed, so a page
  can't send terminal escape sequences through `taper setlist`.

## 0.1.10

### Added: light and dark themes
- **Theme** (top right, next to Help): Match system, Light or Dark. Match
  system, the default, follows the computer's light or dark setting on
  macOS, Windows and Linux (through the desktop portal on GNOME, KDE and
  others) and switches with it while the app is open. Before, the app was
  dark on Linux whatever the desktop said.
- In the light theme the Editor's lanes and mixer stay dark, like a mixing
  desk, and warnings and errors use darker colours so they stay readable.

### Added: retro themes
- Five more looks in the Theme menu, each an original design after an era
  of gear or screens: **Brushed Silver Deck**, **Studio Console**,
  **Digital Deck LCD**, **Late-90s Media Player** and **Phosphor Green**.
  They colour the window and the Editor's waveform, markers, meters and
  mixer; clip red stays the same red in every theme.

### Changed: a simpler split list
- The Editor's split list is number, **Set**, start, length and title, with
  a trash can to delete a split. The Title box takes the rest of the width.
- The **Set** column (also on Show info's Tracks table) picks Set 1, Set 2,
  Set 3, Encore, Encore 2, Soundcheck or a name you type, and the rest of
  the track's old set moves with it; **↺** gives it back to the setlist.
- The Performer column is gone: every track's ARTIST tag is the show's
  artist. Cue sheets opened in the Editor (or given to `taper render
  --cue`) still fill in the artist from their album PERFORMER and leave
  out per-track ones, and cue sheets TaperTools writes have only the
  album's. `taper split` with a cue sheet still tags each track's own
  performer, as shntool does.
- Delete and remove buttons are icons, the same everywhere: a trash can
  deletes (a split, an EQ band, a plugin, a profile, which now asks
  first), and an ✕ takes album art off a show (the picture stays on
  disk). The icons are drawn, not taken from a font, so they look the same
  on every platform.

### Added: About TaperTools
- **Help › About TaperTools** on every platform: the version and build
  (commit and platform), with **Copy version info** for bug reports;
  links to the source code, release notes, issue list and guide; the
  copyright and GPL notices, with the license and third-party notices
  readable in the window; and plain-language privacy and no-warranty
  notes. The **Help** button is now a menu with these, the guide and the
  keyboard shortcuts.
- **An app icon**: a DAT cassette labelled TaperTools, on a rounded tile
  on macOS (the app bundle and the Dock), in the Windows .exe and taskbar,
  on Linux windows, and in the About window. The 16 to 32 pixel sizes are
  a simplified version so the cassette still reads. Linux releases come
  with `tapertools.desktop` and `tapertools.png` for a launcher.
- The macOS About panel showed "main" instead of the version. It now shows
  the version, the build, the copyright and links.

### Added: more of EAC's ripping and repair tools
- **Peak level and track quality** for each track in the rip log, as EAC
  gives them. Track quality is the reads a perfect disc needs as a
  percentage of the reads made.
- **Slow down on errors** (on by default; `--no-slow-down`): where a
  stretch keeps reading differently, the drive is slowed a step at a time
  (16x to 1x) until it settles, then sped up again 30 seconds later. The
  log says where.
- **Whole disc as one file** (`taper rip --image`): the disc ripped to a
  single file with a cue sheet marking every track, gaps, hidden audio,
  flags and CD-Text, like EAC's Copy Image and Create CUE Sheet. Burning
  the cue sheet gives back the same disc.
- **Repair problem spots** (Tools › Rip a CD, `taper repair --log`): the
  suspicious and unreadable sectors a rip log lists are filled in from the
  audio around them, into a `Repaired` folder; the rip is kept as it is.
  **Repair clicks** (Tools, `taper repair --at`) does the same at times
  you give. Both use Audacity's Repair method (least squares
  autoregression, ported from Audacity's GPL code), up to 53 ms.
- **DC offset** (Tools, `taper dc`): measure each channel's DC offset, or
  write copies without it, changing nothing else.
- The golden checksums gain `hires-dc.wav` and `cd-repaired.wav`: new
  processes, so new outputs to keep identical on every platform.

### Changed: Upload warns about WAV files
- Upload now reminds you when the folder holds WAV files: archive.org's
  MP3 and Ogg copies of WAV files come out without track titles or other
  tags, while FLAC's tags carry over. The reminder doesn't stop the
  upload; convert to FLAC first in Tools › Convert to keep the titles.

### Added: etree file and folder names
- Render names tracks and the show folder the etree way out of the box:
  `goose2026-11-04t01.flac` in `goose2026-11-04`, with `d1t01` when the
  show is on discs and `s1t01` with **Set numbers in file names** (track
  numbers start again on each disc and set; an encore stays in the set
  before it). The info file, ffp and md5 take the folder's name.
- File and folder names are wildcard patterns (`{abbr}`, `{date}`,
  `{extra}`, `{disc}`, `{set}`, `{track}`, `{title}`, `{artist}`,
  `{format}`), with an etree preset that adds `.flac16` / `.flac24` to the
  folder, a preview of the names, and checks for duplicate names. Song
  titles now stay out of file names unless the pattern has `{title}`,
  lowercase unless **Title case** says as typed. A profile can keep these
  settings. `taper render` takes them as `-n`, `--folder`, `--abbr`,
  `--extra` and `--set-numbers`; the old `%n %t %p` render names are
  gone (shntool-style `split` and `rename` keep theirs).
- Show info has the band's **Abbreviation**, filled in from your list,
  the built-in list or the band's initials, with **Look up online**
  asking the etree wiki's Band Abbreviations page (fetched when needed and
  kept 30 days) and the Live Music Archive; one you type is saved for the
  band. And a **Name extra** (`early`, `late`, a mic name) with a choice of
  separator before and after it.
- Fixed: the built-in abbreviation for the Derek Trucks Band is `dt`, as
  etree lists it (`dtb` is Donna the Buffalo). archive.org identifiers
  shorter than 5 characters are now flagged.

### Added: burn a CD
- **Burn a CD** (Tools › Burn a CD, `taper burn`): a show to an audio CD
  in one pass (disc-at-once), exactly as its cue sheet lays it out: gaps
  with their audio, hidden audio before track 1, `PREGAP`/`POSTGAP`,
  index points, pre-emphasis and copy flags, and CD-Text. Or audio files
  in order, gapless; tracks that don't end on a CD sector stay seamless.
- **Checks the disc** after burning: reads it back securely and compares
  the table of contents and every track's CRC with the show. The burn log
  ends with a checksum, like rip logs.
- **Write offset**: the check finds a burner's write offset (with its
  read offset set) and suggests it; it's remembered per burner.
- Test write (laser off), write speed, and blanking a used CD-RW first.
- Burns through libburn on Linux (built in), Disc Recording on macOS and
  IMAPI2 on Windows. On Windows gaps aren't marked as index 00 (their
  audio ends the track before), and there is no CD-Text or test write.

### Added: a fuller info file, laid out on Show info
- New details on Show info: **Location** (where the mics were),
  **Recorded @** and **Seeded @** (filled in from the recording and
  Render's format when left empty), **Extra lines** under the header (a
  team name, or `Key: value` lines) and **Band site**, which a lookup on a
  band's own site fills in and which can be remembered per band. Profiles
  can carry extra lines too, and their email is optional.
- A **Tracks** list shows one line per Editor split with its set and
  length; a track can hold several songs (`Loose Ends > Butter Rum`), and
  setlists can have `Set 1:` / `Encore:` headings. Tracks can be **laid
  out on discs** for CD-R trading: tick where each disc starts or let
  **Suggest discs** break at set ends and never mid-segue; disc times turn
  red when a disc won't fit an 80- or 74-minute CD-R, and Render won't
  write an over-full disc unless allowed.
- **Info file style** sets the labels, how times are shown (`[5:01]`,
  `(5:01)`, a column or none, in seconds or CD frames), track numbering,
  the header layout, and whether seed notes (fades, normalizing,
  resampling and dithering, sector boundaries), checksums and an shntool
  len table go in. Checksums now stay in their own files unless ticked. A
  style can be saved with a profile.
- **Edit by hand** in the info file preview, for footnotes and anything
  else: the edits are kept with the project, and when the splits change,
  a bar offers to keep them, update only the track lines (keeping the
  footnote marks) or start over. **Use these titles** copies edited titles
  back to the splits. Footnote marks never reach the tags or file names,
  and a **Plain ASCII tags** option folds accents for old players.
- The tags gain TRANSFERRED_BY, and the credits read "Recorded by" and
  "Transferred by".

### Added: CD ripping to EAC's standard
- **Error recovery** levels (Normal, High, Highest; `--recovery`): how many
  identical reads settle a sector whose reads disagree, from 3 up to 8 of
  as many as 82 reads, like EAC's error recovery quality.
- **Test and copy CRCs** for every track in the rip log, as in EAC logs.
- **Overread into the lead-out** on drives that can, so a positive read
  offset no longer leaves the disc's last samples silent; the log says what
  happened at the disc's edges.
- **Test drive** (`--test-drive`): C2 error pointers, accurate stream,
  caching and overread. Rip logs also say whether the drive read with
  accurate stream.
- **Find a drive's read offset from a reference rip** (`--find-offset`): a
  track of the disc already ripped bit for bit with the right offset. No
  online database is used.
- Rip logs end with a **checksum** of their text; **Check a rip log…**
  (`--check-log`) shows a log edited or damaged after the rip.

### Added: resize the Editor's track controls, overview strip and lanes
- Drag the line between the track controls and the waveform to make the
  controls wider or narrower, the line under the overview strip to make it
  taller or shorter, and the line between two lanes to share their height
  differently. They light up and show a resize pointer like the panes'
  edges, double-click puts them back, **Reset layout** resets them too, and
  the sizes are remembered in `layout.toml`.
- Every pane and divider follows the same splitter convention on macOS,
  Windows and Linux (described in the guide's Panes section).

### Fixed: Show info paste, tooltips and segue marks
- Pasting text copied in another app (a text editor, a browser) into any
  box works again, and copying out of TaperTools reaches other apps. The
  app was built without the system clipboard, so copy and paste only
  worked inside TaperTools.
- Tooltips no longer pop up while another app is in front of TaperTools.
  The mouse is ignored over a window in the background, except that the
  scroll wheel still scrolls it.
- A segue marked in Show info's setlist (by **mark segues >** or typed)
  now reaches the info file preview and the rendered info file, also
  when the Editor's split names were filled in before the mark was there.

### Changed: CI does less repeated work
- A pull request runs CI once instead of twice (pushes to its branch no
  longer start a second run), and one that changes only documentation runs
  only the Linux tests and the guide build, not the other platforms and
  the builds. Code changes and releases still run everything.
- Pull requests run a fast lane: the tests on Linux, macOS and Windows,
  the license check and the Linux x86_64 build. Every download is still
  built on each push to `main`, on releases, on pull requests that change
  build or CI files, and on demand (`gh workflow run ci.yml --ref
  <branch>`). Rust build caches are saved only from `main`, and a run on
  `main` is no longer cancelled by the next merge, so it finishes and
  saves them.
- Both Mac architectures now build on one Apple Silicon runner, which
  also makes the universal downloads, so no Intel Mac runner is needed.

## 0.1.9

### Changed: Mac downloads build on Intel runners
- The Intel Mac builds and the step that joins both Mac builds into the
  universal downloads now run on GitHub's Intel Mac runners. The Apple
  Silicon runners were too busy to take that step three times, which kept
  0.1.8 from being published; 0.1.9 carries everything 0.1.8 had.

### Fixed: faster checks on big shows and batches
- Checking a large batch before converting it (no two outputs on one file,
  no output over another job's input) looks each folder up once. A
  2,000-file batch that took over a minute to check now takes a moment.
- Tools › Import from disc looks for missing files by checksum without
  going over the whole show folder again for every missing line.

### Fixed: disc import and CD ripping
- Import from disc no longer stops if every `NAME (2)` to `NAME (9999)`
  beside a file is taken: that file is reported as FAILED instead.
- The rip log counts the reads meant to clear the drive's cache that
  failed, since sectors corrected by re-reading are less certain then.

### Fixed: `taper len` matches shntool exactly
- Lengths of audio that isn't CD quality are lined up and rounded as
  shntool does (1.0005 s is `0:01.000`), its `cdr` column reads `cxx`, and
  a compressed file's `problems` column shows `x` where truncation and
  junk can't be told.
- The total of a set that isn't all CD audio is a length (`m:ss.nnn`)
  instead of a byte count, and one file gets a totals line too.
- The same applies to Tools › shntool functions › len and the right-click
  **Show lengths and problems**.

### Fixed: importing FLACs with shortened names
- **Import from disc** now finds FLACs whose names an ISO 9660 disc cut to
  8.3 (`TRACK~1.FLA`) with an `.ffp` alone, and a show with both an `.ffp`
  and an `.md5` no longer reports such files MISSING in one list after the
  other renamed them back.

### Added: automated tests on every platform
- End-to-end tests of whole workflows (field recording to FLAC release, CD
  sector boundary fixes, Shorten seek tables, ripping, BIN/CUE and data
  disc import, resampling, render) on generated recordings; a check that
  every encoder and audio process makes identical files on Linux, macOS
  and Windows; parity checks against `flac`, `shntool`, WavPack and
  `ffmpeg`; and an import from an ISO image mounted as a real disc on each
  system. See TESTING.md.
- Headless tests of the desktop app: every tab drawn and compared with a
  saved screenshot, every Tools section opened, and Convert, Fix SBEs,
  Checksums and Test run from real clicks, with their files checked.

### Fixed: sturdier ALAC and CD image reading
- A BIN/CUE whose cue sheet puts a track past the end of the image, or
  out of order, is now refused with the track named, instead of writing
  empty track files.
- Audio hidden before track 1 of a CD image is now kept however long the
  pregap is; before, only its first 64 MB was checked for silence.
- A damaged or hostile `.m4a` whose sample table claims more packets than
  it can hold is refused before any memory is set aside for them.
- Writing ALAC copies the audio less.

### Changed: build actions on Node 24
- The GitHub Actions the CI, release and docs workflows use are updated to
  their latest major versions, which run on Node 24 (Node 20 is
  deprecated on GitHub's runners). Every action, GitHub's own and the one
  that installs mdBook for the guide included, is pinned to an exact
  commit, so a moved version tag can't change what a workflow runs.
- Dependabot now opens weekly PRs for updated actions and Rust crates.

## 0.1.8

Tagged but never published: its Mac downloads couldn't get a build runner.
Everything below ships in 0.1.9.

### Changed: simpler tabs
- The tabs no longer carry numbers: **Files**, **Show info**, **Editor**,
  **Render**, **Upload** and **Tools**. **Show info** moved up to second,
  next to Files, since a show's details are usually filled in right after
  the recording is added.

### Changed: Editor pane buttons at the top left
- The buttons that show and hide the Editor's panes (**Processing**,
  **Mixer**, **Split list**) moved from the end of the toolbar to a
  **Show:** row at the top left of the tab, where they stay put whichever
  panes are open.
- A new **Log** button there shows and hides the log at the bottom of the
  window. Right-click any of them for **Reset layout**, as before.

### Changed: clearer bit depths
- The bit depth lists on Render and Tools › Resample read **16-bit**,
  **24-bit**, **32-bit integer** and **32-bit float** in place of 16, 24,
  32 and 32f. Projects and settings are unchanged, and `taper` still takes
  `-b 32` and `-b 32f`.

### Changed: releases are automatic
- Merging a version bump to main tags `v<version>` and publishes the
  downloads (see **Making a release** in the README). Existing tags are
  never moved or replaced.
- The CI workflow's third-party actions are pinned to exact commits.

## 0.1.7

### Scope: processing tapes already recorded
- TaperTools works on shows already recorded in the field, and doesn't
  record. A Record tab (live recording from an audio interface) and a
  lookup of commercial CDs (MusicBrainz, GnuDB, AccurateRip) were on the
  development branch for a while after 0.1.6; both were taken out before
  this release and are not in it.

### Added: import shows from data discs
- **Tools › Import from disc** and **`taper import`** copy the shows on
  aging data discs (CD-R/RW, DVD±R/RW, BD-R of `.shn`, `.flac`, `.ape`, ...
  files) to a folder. A disc of several shows gives a folder per show.
- Spots that don't read are read again, then sector by sector, so all that
  can be saved is. A file with unreadable parts is saved only as
  `NAME.damaged`, with the byte positions of the bad parts in the log.
- Every copy is then checked against the show's `.md5`, `.ffp`, `.st5` and
  `.sfv` files (OK, MISMATCH, MISSING, DAMAGED), and audio no checksum file
  lists is decoded to check its stored MD5.
- Old burns' names are handled: case is ignored, ISO 9660 / Joliet names
  shortened by the disc are found by their checksum and renamed back, and
  `;1` versions and characters the system can't use are fixed.
- The discs of a multi-disc set merge into one show folder; nothing there
  is replaced (identical files are skipped, different ones kept beside).
- Audio CD images (`.bin` + `.cue`) are written out as tracks, cut
  gaplessly at the cue sheet's marks, with the byte order checked.
- **Import from disc** is in the right-click menus, on folders and discs.
- Verifying checksum files now matches names regardless of case.

### Fixed: resizing panes
- The Editor's **Processing** panel, **Mixer** and **Split list**, the
  Files tab's **Recording** section and the log now share one pane
  helper and behave alike. A pane stays the size you drag it to: what's
  inside wraps or scrolls instead of pushing it wider (the Processing
  panel used to grow to about 650 points and couldn't be made narrower).
- Panes leave room for the rest of the window, so in a small window the
  waveform no longer shrinks to a sliver, the split list no longer
  disappears, and the track lanes no longer run under the mixer. The
  Editor's toolbar rows wrap instead of running off the right edge.
- Double-click a divider to reset that pane; drag a pane past its
  smallest size to close it; panes slide open and closed. Right-click
  **Processing**, **Mixer** or **Split list** for **Reset layout**.
- Pane sizes, closed panes and the window's size are remembered between
  sessions (`layout.toml` in the settings folder).
- A plugin chain window keeps its note in view however long the chain is.

### Added: recorder metadata and timecode (Broadcast WAV, iXML, RF64)
- TaperTools reads what field recorders write besides the audio: the
  Broadcast WAV `bext` chunk (recorder, start date and time, time
  reference, UMID, loudness, coding history, EBU Tech 3285 v0-2), iXML
  (project, scene, take, tape, notes, input names, timecode rate and
  drop-frame flag) and marks (`cue` with `LIST`/`adtl` labels), from WAV,
  RF64/BW64 and FLAC. `taper info` prints it, with the start timecode
  (drop-frame counted per SMPTE 12M).
- FLAC output keeps it the way `flac --keep-foreign-metadata` does, so
  `flac -d --keep-foreign-metadata` gives back a Broadcast WAV; WAV output
  keeps it with `--keep-meta all` or Render's **Keep recorder metadata
  (BWF)**. Plain WAV output stays the canonical 44-byte header.
- Each split track, trimmed, padded or joined file gets its own time
  reference (where it starts, to the sample) and the marks inside it;
  resampling rescales it; processing adds a coding history line and drops
  the loudness and UMID; picked channels keep their iXML names. Render,
  the Editor, Process, polywav ISO export, `convert`, `split`, `join`,
  `trim`, `pad`, `resample` and `deemph` all carry it. `strip` and `fix`
  drop it.
- WAV output past 4 GB is written as RF64 instead of failing.
- **Show info** shows it under **From the recorder**, fills the date from
  it, and **Add to notes** puts the recorder and start time in the info
  file. The **Editor** offers the recorder's marks as suggested splits.

### Added: secure CD ripping for live recordings on CD-R and CD-RW
- **Tools › Rip a CD** and **`taper rip`** rip CDs of live music (traded
  and home-burned CD-Rs and CD-RWs) as exactly as the disc allows: every
  sector is read twice, and where the reads differ that stretch is read
  again (up to 20 times, configurable, with the drive's cache flushed in
  between) until three reads agree. Each track is marked **verified by
  re-read**, **unverified** (one quick read) or with its problem spots.
- **C2 error pointers**, where the drive has them: sectors the drive flags
  as uncorrectable (fading CD-R dye) are re-read even when two reads agree.
  Suspicious and unreadable sectors are listed in the log with their times.
- **Gapless discs stay gapless**: the disc is read as one stretch, with no
  silence added. Pregaps are found from the subchannel and kept in the cue
  sheet (`INDEX 00`), discs burned track-at-once (2-second gaps) are
  recognised, and **hidden audio before track 1** is ripped as track 00.
- **CD-Text** names the folder and tracks and goes into the tags (so the
  info file starts with it). **Pre-emphasis** is flagged (cue sheet
  `FLAGS PRE`), or removed on request (`--deemphasize`).
- **CD-RW** is recognised and read more slowly (4x) with more re-reads;
  `--speed` sets the speed for any disc.
- The drive's **read offset** is corrected and remembered per drive.
- Linux (SCSI generic), macOS (the CD media calls) and Windows (the CD-ROM
  driver's raw reads, no administrator rights), with no extra libraries.
- Ripping is for archiving live music: TaperTools doesn't look discs up in
  databases of commercial CDs.

### Added: Apple Lossless (ALAC)
- TaperTools reads and writes **Apple Lossless** in `.m4a` files: Convert,
  Render and `taper convert -f alac` write it (16-, 24- and 32-bit, up to 8
  channels), and every tool reads it, including the Editor. FFmpeg decodes
  our files and we decode FFmpeg's, bit for bit.
- Tags and album art are written to and copied into ALAC files (the `covr`
  atom), as for AAC `.m4a`.
- An AAC `.m4a` is still refused as lossy. Upload's checks now tell the two
  apart: ALAC is lossless but not a format the Live Music Archive or the
  Taper's Section takes, so it's reported with a "convert to FLAC" note.

### Added: Shorten seek tables
- SHN files get the **seek table** players use to jump around a long
  `.shn`, appended as `shorten` 3.x does by default. The tables are
  byte-identical to those of `shorten` 3.6.1. `--no-seek-table` leaves it
  out.
- **`taper skt add|check|remove FILES`** makes tables (appended, or a `.skt`
  file with `--skt`), checks them against the audio, and removes them, like
  `shorten -k`, `-s` and `-e`.
- `taper info` shows a SHN's table; **Test files** and `taper test` fail a
  SHN whose table doesn't match its audio.

### Fixed: some Shorten files would not open
- Shorten files made by `shorten` itself could fail with "header uvar
  prefix exceeded safety cap": the decoder TaperTools used refused large
  jumps in the audio that real files have. Shorten is now read with
  TaperTools' own decoder, checked against FFmpeg.

### Added: trims and fades on the waveform
- **Trim** the tape that ran before and after the show: drag the brackets
  at the ends of the Editor's waveform, or press **Trim start** ([) and
  **Trim end** (]) at the playhead. The trimmed parts are darkened, and
  Render leaves them out; the first and last tracks start and end there.
- **Fades by dragging**: squares just inside the trims set the show's fade
  in and out (the processing panel's, which follow along), and squares
  beside each split fade the track before it out and the track after it
  in. Fades are drawn as curves over the lanes; hover to see a fade's
  length, double-click to clear it.
- Undo takes back trims and fades as well as splits, and projects save
  them. Renders with only trims still copy the samples bit for bit.
- **`taper render --start TIME --end TIME`** trims from the command line.

### Added: right-click menus in Finder, Explorer and Linux file managers
- **Tools › Right-click menus** adds a TaperTools menu for audio files,
  checksum files and folders: Open in TaperTools, Show lengths and
  problems, Test audio files, Verify checksums, Encode to FLAC (with .ffp)
  and Make .ffp and .md5. Each opens the app and runs the job, with the
  results in the log; many files chosen at once give one window.
- macOS: Finder Quick Actions. Windows: a TaperTools submenu (under Show
  more options on Windows 11). Linux: GNOME Files and Caja scripts, Nemo
  actions and a Dolphin service menu. For your user only; **Remove** takes
  it all out again.
- **`taper integrate install|uninstall|status`** does the same from the
  command line.

### Added: CLAP and Audio Unit plugins
- **CLAP plugins** on every system, beside VST3: found in the standard CLAP
  folders (and `CLAP_PATH`), in the processing chain, every track's FX
  chain and the master's, with their settings saved in projects, their
  latency made up for, and their own windows (embedded, or the plugin's own
  floating one when that's all it has).
- **Audio Units** on macOS, including the effects that come with macOS:
  listed from macOS's own list of installed components and loaded by ID,
  never from a file a project names. Each opens in its own window (its own
  view, or Apple's generic one).
- Both are tried in a separate test copy before first use and listed in
  helper processes, as VST3 plugins are, so a broken one can't crash
  TaperTools. `taper plugins list` shows each plugin's format.

### Added: uploads to the Taper's Section
- **Upload › archive.org** has an **Upload to** choice: the Live Music
  Archive, or the **Taper's Section** for taper-friendly bands that have no
  LMA collection. Following archive.org's instructions, the show goes to
  Community Audio with the subject `taperssection`, the band as creator,
  the show date and the info file as description; the LMA's admins then
  move it into the Taper's Section.
- Checks before uploading there: **Find the band** must show the band has
  no LMA collection, the audio must be FLAC, WAV or AIFF (no SHN, APE,
  WavPack or TTA), and the folder must hold an info file. A folder of FLACs
  without a `.ffp` gets a reminder.

### Added: suggested splits between songs
- **Find gaps** in the Editor now suggests splits instead of adding them:
  dashed lines you hear (P), accept (Enter) or dismiss (X), one at a time
  or all at once. Nothing changes until you accept.
- It finds applause, cheering and talk between songs, not just silence: a
  gap is where the band's bass drops out or everything goes quiet,
  measured against the show's own level. A **sensitivity** slider (1-10)
  adapts it to a rowdy headliner crowd or a polite opening set; the
  shortest gap, the shortest track and the setlist's song count help too.
  These settings are saved with the project.
- The show is read in the background the first time; after that, new
  settings give new suggestions at once.
- **`taper gaps FILE`** prints the same suggestions as split points to
  check and pass to `taper split --points`.

### Faster and lighter with long shows
- **Shorten, TTA and Monkey's Audio use far less memory.** Reading a SHN or
  TTA file and writing SHN, TTA or APE no longer holds the whole show as
  raw samples: converting a 20-minute SHN to FLAC went from 1.1 GB to
  136 MB, and writing APE from 1.5 GB to 166 MB. The files written are byte
  for byte the same as before.
- **The window no longer stalls on file details.** The Files list reads
  lengths and formats in the background (and again after a job only for
  files that changed); the Editor opens a recording, and the player its
  audio, in the background too. Opening a project is quick even on a
  network share.

## 0.1.6

### Fixed: findings from independent code reviews
0.1.5 was tagged before these landed; 0.1.6 has them all.
- **Safer writing**: temporary files get unique names and are created
  exclusively; without "Replace files already there" (`--force`) an output
  is never replaced, even one that appears while writing, including on
  FAT/exFAT drives. Files are flushed to disk before being moved into
  place, and a crash or Stop leaves no half file or temporary file.
- **Batches check their outputs first**: no two jobs may write the same
  file, and no job may write over another's input.
- **Render** checks its checksum file, cue sheet and info file before
  writing anything; projects, cue sheets, info and checksum files are saved
  through a temporary file.
- **Upload › Copy** copies to a temporary file, checks it, then moves it
  into place; links in the destination are refused.
- **Exact splits**: a render with no processing copies the samples, so
  32-bit integer and 64-bit float recordings split bit for bit.
- **Album gain** is measured across the whole show in one pass, so moving
  splits doesn't change it.
- **MP3 56 kbps** is refused instead of being written at 320 kbps.
- **Torrents** must hash exactly their data; malformed or non-canonical
  torrents, duplicate keys and duplicate paths are refused. Verifying is
  faster.
- **WAV/RF64**: damaged chunk sizes and short ds64 chunks are reported.
- **Plugins**: helper processes end with everything they started, their
  output is bounded, and a plugin crash in one thread no longer takes the
  scan down. Plugin settings redraw faster. The docs describe how channels
  are mapped through plugins.
- **Playback** plays the very end of the recording through plugins with
  latency.
- Cue sheets, torrents, projects, checksum lists and pictures over a size
  limit are refused; huge times and multibyte text can't crash parsing.
- `--wv-mode` refuses an unknown mode.

### Licenses and notices
- Releases now include LICENSE, THIRD_PARTY_NOTICES.md, every Rust crate's
  license (THIRD_PARTY_LICENSES.html) and the license texts of the bundled
  C libraries and fonts. `taper licenses` prints the notices.
- setlist.fm answers saved on your computer are used for 7 days and then
  looked up again, as setlist.fm's API terms ask. Other sites' saved
  setlists are kept as before.

## 0.1.5

### Added: the Upload tab (step 4)
Share the finished show folder after rendering:
- **Live Music Archive**: upload the folder to archive.org as a new LMA item,
  with the band's collection (found online), an etree-style identifier and
  the details from Show info (venue, city, source, lineage, taper, setlist,
  notes, running time). TaperTools checks the identifier is free, refuses
  lossy files, waits and retries when archive.org is busy, and lets archive.org
  make the MP3s after the last file. Your archive.org S3 keys can be kept in
  the system keychain; they're never saved in a file or shown in the log.
- **Copy** the folder to a NAS, a drive, or the Dropbox, Google Drive, Box,
  OneDrive or iCloud Drive folder their apps keep in sync (found
  automatically), checking every file afterwards.
- **Torrent**: make a .torrent of the folder, as on Tools.

### Added: shntool functions in Tools
**Tools › shntool functions** runs the classic shntool jobs one at a time on
the Files tab's files, as xACT's shntool tab did: len, info, join, split,
cmp, cue, trim, pad and strip. `len` has xACT's three reports: normal, the
whole set's total only, and a subtotal per disc from `d1t01`-style names.
`taper len` gets the same as `--totals` and `--by-disc`.

### Changed: the app follows the taping workflow
The tabs are now **1 Files → 2 Editor → 3 Render**, plus **Show info** and
**Tools**.
- **Files**: add the recording (one WAV, the parts a recorder split at the
  2 GB limit, or a polywav) and choose how the files make up the recording:
  2 GB parts joined automatically, everything on one track end to end, or
  each file on its own track. The polywav tools moved here.
- **Editor**: fades, the track mixer, EQ, plugins and level moved here from
  the old Process tab, in a panel beside the waveform. Files split at 2 GB
  play as one seamless recording (joins are marked with dashed lines). Drag
  a file onto another track to join it on the end, or onto "new track" to
  separate it. Nothing is written here any more.
- **Render** (was Process): pick the format (usually FLAC), bit depth,
  sample rate and dither, and tick tags, .ffp, .md5, info file and cue
  sheet, then **Render to output files**. One pass joins the parts, applies
  the processing, cuts the tracks at the splits and writes them, sample for
  sample. Your original files are never changed.
- **Show info** (was Info file and Profiles): artist, date, venue and the
  rest, your taper profile (keep as many as you like) and the setlist. The
  lookup fills in what it finds online and leaves the rest for you. Render
  writes the tags and the info file from here.
- **Tools**: Convert, checksums and checks, Fix SBEs, Edit tags, an info
  file for a finished folder, ReplayGain, resample, rename and torrents, for
  one-off jobs on files you already have (say MP3s from your FLACs).

### Security
- **Projects only load installed plugins.** A plugin is a program, and a
  project names the plugins it uses, so a `.ttproj` from someone else (in a
  traded show folder, say) could have named one sitting in the show folder
  or on a network share. TaperTools now loads only plugins in the usual
  plugin folders (or folders you name with `-p` or
  `TAPERTOOLS_PLUGIN_PATH`), and reports any other.
- **Torrents leave out projects and outside links.** A `.ttproj` holds this
  computer's folder paths (and so your account name), so torrents no longer
  include it, as LMA uploads already didn't. A link to a file outside the
  show folder is left out too, so a link in a downloaded folder can't share
  a file from elsewhere on the computer.

### Fixed
- **Meters in plugins built with DPF** (Dragonfly, the Zam plugins and
  others) stayed still, and the plugins logged an error on every block:
  TaperTools gave them nowhere to report their meters. It now does, and
  passes the values on to the plugin's window.

### New
- **Plugins' own windows on Windows and Linux**, as on a Mac: each VST3
  plugin opens in a window of its own showing its real interface, which can
  go anywhere on the screen, and is attached to the instance that plays so
  its meters follow the sound. On Windows the window stays above
  TaperTools'; on Linux it's an X11 window (through XWayland under
  Wayland), with the run loop Linux plugins need for their drawing and
  timers.
- **More setlist sites**: JerryBase (Grateful Dead, Jerry Garcia Band and
  Jerry's other bands), setlists.net (Grateful Dead), Dead & Company DB,
  davematthewsband.com, LiveFootsteps (Pearl Jam, Eddie Vedder),
  cure-concerts.de and BillyBase (Billy Strings, by pasted link). Each has a
  reader that knows its pages, so their song notes, guests, segues and
  tours come through, not a best guess. As with any page, each site's
  robots.txt is honored.
- **Projects**: **Save project** keeps the recording, splits, processing
  (plugin settings included), show details and render settings in a
  .ttproj file, and Render saves one with the tracks. Open it later to fix
  a split, the EQ or a misspelled tag and render again. Projects follow
  their files when the show folder is moved.
- **`taper render`**: the Render tab from the command line. `taper render
  show.ttproj` renders a project exactly as the app does (`-f mp3 -d DIR`
  for listening copies, `--dry-run` to see what it would write), and
  `taper render PARTS... --at 4:12 9:30 --titles songs.txt` joins a
  recorder's parts, cuts the tracks and saves a project the app can open.
  The app and the command share one implementation.

## 0.1.4

### New
- **Plugins' own windows** (macOS): a VST3 plugin opens in its own window,
  with its own interface, when added; **Open plugin window** shows it again.
  Changes made there are heard while playing and saved with the plugin.
  The generic sliders stay as a fallback (and on Windows and Linux for now).
- A plugin's meters and visualizations follow what is playing.
- The **FX chain window** is now a window of its own that can be moved
  outside TaperTools' main window.

### Fixed
- Quitting TaperTools after playing through a plugin (Ozone 11, for one)
  could crash it.

## 0.1.3

### New
- **S adds a split** at the playhead in the Editor (M still works).
- **Song names for splits**: each split's name is written into its track's
  tags (title, track number, band, show and date) when you split. **Get
  setlist** looks the show up (or reads a pasted link) and **Fill names**
  puts the songs on the splits from the split you choose, so an Intro or
  Banter track can come first. Each name's menu inserts or removes a name
  and shifts the rest (for a story that isn't on the setlist), or picks
  Intro, Crowd, Banter, Tuning, Story, Encore Break, Outro or any setlist
  song. Songs not on a split yet are listed to click onto one.

### Fixed
- **Crash when adding some VST3 plugins** (iZotope Ozone 10, RX 11 and
  others whose two halves talk to each other): TaperTools now gives plugins
  the message objects and edit handler the VST3 standard says a host
  provides, instead of none.
- **Black, flickering window on macOS** after adding some plugins (Native
  Instruments' and others that draw with OpenGL): TaperTools now puts its
  own drawing context back after a plugin changes it.
- **A plugin that crashes can't take TaperTools down any more**: the first
  time each plugin is loaded, it is tried in a separate copy of the program
  (loaded, switched on, given some silence, settings saved and restored).
  One that crashes or hangs there is refused with a message instead.

## 0.1.2

### New
- **More setlist sources** for info files: band and fan sites are asked
  before setlist.fm: phish.net (with your free phish.net key), elgoose.net,
  allthings.umphreys.com, kglw.net, neighbortunes.net and stoopidheads.com.
  Their show notes and song notes fill in the info file's notes.
- **Setlist link**: paste the show's page from any site (GUI info tab,
  `taper setlist --url`, `taper infofile --setlist-url`). Unknown sites get a
  best-guess read to check; dead pages are fetched from the Wayback Machine.
- Setlists found are **saved on this computer** and reused, so they outlive
  the sites. `taper setlist --sources` lists the sites, `--source` picks one,
  `--refresh` asks again.
- **Hear FX live** in the Editor: track and master plugins now run during
  playback (in real-time mode), so you hear a plugin as you add it and as
  you change its settings. Plugins stay loaded while you play, so moving a
  slider, switching a plugin or a whole chain on and off, or reordering
  takes effect within a fraction of a second without reloading. The
  playhead and meters allow for plugin latency, and the track meters now
  show each track after its plugins.
- **Recenter stereo** in the Editor tab: automatically pulls a lopsided
  stereo image back to the middle and keeps following it, with an on/off
  switch, amount, response time, optional four-band mode and mono bass, and
  a gauge showing the lean while playing. Separate from the mixer's pan.
  Also applied by the Process tab when on, and by `taper process
  --recenter` on the command line.
- **New Editor layout**, like a recording program's main window: one
  horizontal **lane per track** (channel) with mute, solo, polarity, pan,
  level and FX at its left end; a **mixer dock** along the bottom with a
  strip per track (pan knob, fader, meter, mute/solo) plus the **master**
  (level, mono, FX, stereo meter with clip lights); and the split list in a
  side panel. The dock and the list can be hidden. The tracks are the
  Process tab's mixer, so changes are used when you process or split.
- **FX chains on every track** as well as the master: add several VST3
  plugins, reorder them, switch each one on or off, or switch the whole
  chain off. Track plugins are latency-compensated across tracks.

## 0.1.1

New features, plus fixes found by the first testers and a full review of
the code.

### New
- **Editor tab**: a waveform view of a recording with playback, split
  points and cue sheet export. Undo and redo, find split points from silent
  gaps, listen around a split, and a warning for very short tracks.
- **Level meters and clipping detection**: left and right peak meters
  while playing, CLIP lights for full-scale runs and overs, and every clip
  in a file marked on the waveform with Previous/Next clip buttons.
- **Tooltips on every control** and a beginner-friendly **user guide**.
  Press F1 (Cmd+? on macOS) to open the guide at the control under the
  mouse.
- Sample rates are picked from a list of common rates on the Tools and
  Process tabs.

### Plugins
- **Find plugins no longer crashes or shows crash windows** on macOS with
  Native Instruments plugins (Bite and others). They crashed in their own
  clean-up code after being listed; the scanner now skips that clean-up and
  keeps the result.
- A plugin bundle whose folder was renamed is still found.
- Mono audio through a stereo-only plugin keeps both of the plugin's
  output channels (mixed back to mono) instead of only the left.
- If a plugin fails while loading or processing, the job reports it
  instead of closing the app or leaving it stuck as busy.

### Files and safety
- Damaged files of every format are reported as damaged instead of
  crashing or hanging (tested with thousands of deliberately damaged files).
- Torrents and checksum files can no longer point at files outside their
  own folder (`../..` names), and torrents with impossible sizes are refused.
- File names made from tags, cue sheets and polywav track names are safe on
  Windows too: reserved names like `CON` or `AUX`, trailing dots and
  over-long names are handled.
- Renaming files rolls back cleanly if one file can't be renamed (for
  example, open in a player on Windows).
- WavPack files with Latin-1 names (macOS/Linux) and very long paths
  (Windows) open.
- The settings file, which can hold API keys, is private to your user from
  the moment it is created.

### Audio
- Polywav files with up to 64 channels open (was 8); FLAC output explains
  that it holds at most 8.
- Cue sheets can split high-resolution audio (48, 88.2, 96, 192 kHz), not
  only CD audio.
- Unusual sample-rate pairs that would need gigabytes of memory to convert
  are refused with a message.

## 0.1.0

First test release.
