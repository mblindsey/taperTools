# Demo videos

The demo videos are built from this folder, the way the guide's
screenshots are built from tests: nothing is recorded by hand, so when the
app changes, run the script again and the video follows.

| File | What it is |
| --- | --- |
| `scripts/` | One script per video (34): the app steps to film, each beat's narration and what's on screen while it's said, and the YouTube chapters. `g` is getting started, `w` working on a show, `t` the tools |
| `make_video.py` | Builds a video from a script (below) |
| `lexicon.py` | How the narrator says tapers' jargon (WAV is "wave", FLAC "flack", shntool "shin tool") |
| `requirements.txt` | The Python packages `make_video.py` needs |

The app's frames come from one test, `video_frames` in
`crates/taper-gui/src/gui_tests/video.rs`, which follows the script's
`capture` steps (its comments list them, with the generated file sets and
the set-ups it offers). It drives the real app headlessly, with
egui_kittest, on a made-up show it
generates (the Cedar Hollow Band, 2026-06-14, Grange Hall): no real band,
recording or person appears in a video, and no keys are ever on screen.

## Making a video

You need Rust, Python 3.11 or newer, ffmpeg, mdBook and Chromium (on Linux
the same packages CI installs for the GUI tests: `libasound2-dev` and
`mesa-vulkan-drivers`). Then:

```sh
pip install -r docs/video/requirements.txt
python3 -m playwright install chromium      # or set TAPERBENCH_CHROMIUM to a Chromium you have
python3 docs/video/make_video.py                                      # every video
python3 docs/video/make_video.py docs/video/scripts/g1-overview.toml  # one
```

Each takes about three minutes. For each script it writes, under
`target/video/<name>/`:

- `<name>.mp4`: 1920 × 1080, 30 fps, H.264 and AAC, for YouTube.
- `<name>.srt` and `<name>.vtt`: captions, word for word from the script
  (SubRip for YouTube, WebVTT for the guide).
- `<name>.chapters.txt`: the chapter list to paste into the YouTube
  description.

It also writes `target/video/video-inputs.txt`: for each video made, a
hash of everything it's made from (below).

A video that won't build (say a label it clicks was renamed) is reported
and the others still build.

## Publishing

Each release makes its videos: `release.yml` calls `videos.yml`, which
attaches the videos, their captions, chapters and `video-inputs.txt` to
the release, then starts `docs.yml`. That publishes the guide with the newest release's videos in
`videos/`, where the guide's Videos page (`docs/src/videos.md`) plays
them, with captions; each matching guide page links to its video. Nothing
is committed: the videos live in the releases. `videos.yml` can also be run
by hand for an existing release's tag (tick `everything` to make every
video again).

### Only what changed

Narrating and encoding take most of the three minutes a video takes, so a
release makes again only the videos that changed. `videos.yml` downloads
the last release that has a `video-inputs.txt`, with its videos, and runs
`make_video.py --reuse` on that folder. Every video's pictures are still
taken (the app frames and guide pages: about 20 minutes for all 34), then
hashed with:

- the pictures' pixels, the title and end cards, and where the pointer
  goes in each frame;
- the video's script;
- `make_video.py`, `lexicon.py` and `requirements.txt`.

If the hash matches the one the last release listed, its `.mp4`, `.srt`,
`.vtt` and `.chapters.txt` are copied instead of being made again. So a
change to the app's look, a guide page a video shows, or a script's words
makes only the videos it touches again, while a change to the narrator's
pronunciations or to how videos are drawn makes them all. A video whose
pictures show the version number is made again each release. The first release with this has no `video-inputs.txt` to
compare with, and makes them all.

The first run downloads the voice model (about 340 MB, from the kokoro-onnx
releases on GitHub) into `~/.cache/taperbench-video`, and spoken sentences
are kept there too: changing one line of a script speaks only that line
again. `--no-capture` reuses the last run's app frames, for a change that
touches only the narration.

## The voice

Narration is [Kokoro](https://github.com/hexgrad/kokoro) (Apache-2.0),
run through [kokoro-onnx](https://github.com/thewh1teagle/kokoro-onnx)
(MIT), in its "Lewis" voice (`bm_lewis`, British English) at 90% speed. It
runs on your computer; nothing is sent anywhere. None of this ships with
TaperBench: it's only used to make the videos.

## After a UI change

1. Run `make_video.py` again (the next release does this by itself, for
   the videos that changed).
2. If a label a script clicks or points at was renamed, its capture fails
   and says which: update the script.
3. Watch the videos whose pictures changed, and fix any narration that no
   longer matches the screen.
4. Upload the new videos in place of the old ones (same playlist position),
   with the new captions and chapters.

## Writing a script

See the comments at the top of `scripts/g1-overview.toml`, and the step
table in `video.rs`. Check a new script's pictures without building the
whole video:

```sh
TAPERBENCH_VIDEO_SCRIPT=$PWD/docs/video/scripts/t01-convert.toml \
TAPERBENCH_VIDEO_OUT=/tmp/frames \
cargo test -p taper-gui -- --ignored --exact gui_tests::video::video_frames
```

Every name in a beat's `show` must be a `shot`, a `[[page]]` (a README
or guide page, photographed) or `title` / `end`. Keep each beat to one or
two sentences and one idea, and put the words a viewer sees on screen in
the narration as they're written there (the captions keep them; the
lexicon fixes how they're said).
