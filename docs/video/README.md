# Demo videos

The demo videos are built from this folder, the way the guide's
screenshots are built from tests: nothing is recorded by hand, so when the
app changes, run the script again and the video follows.

| File | What it is |
| --- | --- |
| `overview.toml` | The overview video's script: each beat's narration, what's on screen while it's said, and the YouTube chapters |
| `make_video.py` | Builds a video from a script (below) |
| `lexicon.py` | How the narrator says tapers' jargon (WAV is "wave", FLAC "flack", shntool "shin tool") |
| `requirements.txt` | The Python packages `make_video.py` needs |

The app's frames come from a test in `crates/taper-gui/src/gui_tests.rs`
named after the script (`video_overview_frames` for `overview.toml`). It
drives the real app headlessly, with egui_kittest, on a made-up show it
generates (the Cedar Hollow Band, 2026-06-14, Grange Hall): no real band,
recording or person appears in a video, and no keys are ever on screen.

## Making a video

You need Rust, Python 3.11 or newer, ffmpeg, mdBook and Chromium (on Linux
the same packages CI installs for the GUI tests: `libasound2-dev` and
`mesa-vulkan-drivers`). Then:

```sh
pip install -r docs/video/requirements.txt
python3 -m playwright install chromium      # or set TAPERBENCH_CHROMIUM to a Chromium you have
python3 docs/video/make_video.py docs/video/overview.toml
```

It writes, under `target/video/overview/`:

- `overview.mp4`: 1920 × 1080, 30 fps, H.264 and AAC, for YouTube.
- `overview.srt`: captions, word for word from the script.
- `chapters.txt`: the chapter list to paste into the YouTube description.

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

1. Run `make_video.py` again for each script.
2. If a label the test clicks or points at was renamed, the test fails and
   says which: update the test.
3. Watch the videos whose pictures changed, and fix any narration that no
   longer matches the screen.
4. Upload the new videos in place of the old ones (same playlist position),
   with the new captions and chapters.

## Writing a script

See the comments at the top of `overview.toml`. Keep each beat to one or
two sentences and one idea, and put the words a viewer sees on screen in
the narration as they're written there (the captions keep them; the
lexicon fixes how they're said).
