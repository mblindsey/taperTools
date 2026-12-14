#!/usr/bin/env python3
"""Builds a TaperBench demo video from its script, start to finish.

    python3 docs/video/make_video.py                      # every video
    python3 docs/video/make_video.py docs/video/scripts/g1-overview.toml

1. Runs the video_frames test (crates/taper-gui/src/gui_tests/video.rs),
   which follows the script's capture steps: it drives the real app
   headlessly on a generated, made-up show and saves the frames.
2. Builds the user guide with mdBook and photographs the README and guide
   pages the script names, with Chromium through Playwright.
3. Speaks each beat's narration with Kokoro (the Lewis voice), after
   lexicon.py's pronunciations.
4. Lays the pictures under the narration, with a pointer gliding to what
   the test pointed at, and encodes the video with ffmpeg.

Everything is written under target/video/<name>/: <name>.mp4, captions
(<name>.srt for YouTube and <name>.vtt for the guide, from the script's
words and the narration's timing) and <name>.chapters.txt for the
YouTube description.

Steps 3 and 4 take most of the time, so with --reuse DIR (a folder holding
the last release's videos and its video-inputs.txt) a video whose inputs
are all as they were is copied from DIR instead of being made again. Its
inputs are the pictures of steps 1 and 2 (their pixels, and where the
pointer goes), its script, and this file, lexicon.py and
requirements.txt; target/video/video-inputs.txt lists their hash for each
video made or copied. Nothing comes from a real show
or a real person's files, so the video can be made again on any computer
whenever the app changes. See docs/video/README.md.
"""

import argparse
import glob
import hashlib
import os
import re
import shutil
import subprocess
import sys
import tomllib
import urllib.request
from pathlib import Path

import numpy as np
import soundfile as sf
from PIL import Image, ImageDraw, ImageFont

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
sys.path.insert(0, str(HERE))
from lexicon import speak  # noqa: E402

W, H, FPS = 1920, 1080, 30
VOICE, SPEED = "bm_lewis", 0.9
# Pause after each sentence, and after each beat.
SENTENCE_GAP, BEAT_GAP = 0.35, 0.45
# How long the pointer takes to reach what it points at.
GLIDE = 0.7

KOKORO = "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/"
MODEL_FILES = ["kokoro-v1.0.onnx", "voices-v1.0.bin"]


INPUTS = "video-inputs.txt"


def run(cmd, **kw):
    print("+", " ".join(str(c) for c in cmd), flush=True)
    subprocess.run(cmd, check=True, **kw)


# ---------------------------------------------------------------- pictures


def capture_app(script: Path, frames: Path):
    """The app's frames: the video_frames test, following the script's
    capture steps."""
    if frames.exists():
        shutil.rmtree(frames)
    env = dict(os.environ, TAPERBENCH_VIDEO_OUT=str(frames), TAPERBENCH_VIDEO_SCRIPT=str(script.resolve()))
    run(["cargo", "test", "-p", "taper-gui", "--", "--ignored", "--exact", "gui_tests::video::video_frames"],
        cwd=ROOT, env=env)


def read_shots(frames: Path) -> dict:
    """Where the pointer rests in each frame: (x, y, already drawn) or None."""
    shots = {}
    for line in (frames / "shots.txt").read_text().splitlines():
        parts = line.split()
        if parts[1] == "-":
            shots[parts[0]] = None
        else:
            shots[parts[0]] = (float(parts[1]), float(parts[2]), len(parts) > 3)
    return shots


README_CSS = """
body { background:#0d1117; color:#e6edf3; font:16px/1.5 -apple-system,'Segoe UI',Ubuntu,sans-serif;
       max-width:1012px; margin:0 auto; padding:32px; }
a { color:#4493f8; text-decoration:none; } h1,h2 { border-bottom:1px solid #30363d; padding-bottom:.3em; }
code { background:#262c36; padding:.15em .4em; border-radius:6px; font-size:85%; }
pre { background:#161b22; padding:16px; border-radius:6px; } pre code { background:none; }
table { border-collapse:collapse; } td,th { border:1px solid #30363d; padding:6px 13px; }
img { max-width:100%; }
"""


def render_readme(out: Path) -> Path:
    """The README as GitHub shows it, near enough, as a local page."""
    import markdown

    # Markdown inside the README's centred <div> is read as Markdown, as
    # GitHub does.
    text = (ROOT / "README.md").read_text().replace('<div align="center">', '<div align="center" markdown="1">')
    body = markdown.markdown(text, extensions=["tables", "fenced_code", "toc", "md_in_html"])
    page = (f"<!DOCTYPE html><html><head><meta charset='utf-8'><base href='{ROOT.as_uri()}/'>"
            f"<style>{README_CSS}</style><title>README</title></head><body>{body}</body></html>")
    path = out / "README.html"
    path.write_text(page)
    return path


def photograph_pages(pages: list, out: Path, work: Path):
    """Each [[page]] of the script, at 1920 × 1080, scrolled to its `at`.

    Pages are laid out in a 1280 × 720 window at 1.5 pixels a point, as on
    a laptop's screen, so their text is big enough to read in the video.
    """
    from playwright.sync_api import sync_playwright

    book = work / "book"
    if any(p["source"].endswith(".html") for p in pages):
        run(["mdbook", "build", "docs", "-d", str(book)], cwd=ROOT)
    readme = render_readme(work) if any(p["source"] == "README.md" for p in pages) else None
    chromium = os.environ.get("TAPERBENCH_CHROMIUM")
    with sync_playwright() as pw:
        browser = pw.chromium.launch(executable_path=chromium) if chromium else pw.chromium.launch()
        tab = browser.new_page(viewport={"width": W * 2 // 3, "height": H * 2 // 3}, device_scale_factor=1.5)
        # The guide in its dark theme, to sit with the app's.
        tab.add_init_script("localStorage.setItem('mdbook-theme', 'coal');"
                            "localStorage.setItem('mdbook-sidebar', 'hidden');")
        for p in pages:
            src = readme if p["source"] == "README.md" else book / p["source"]
            tab.goto(src.as_uri())
            tab.wait_for_load_state("networkidle")
            # Status badges are left out (they show the build's state on the
            # day, not the app), and so is any picture that couldn't be
            # fetched, rather than shown broken.
            tab.evaluate("document.querySelectorAll('img').forEach(i => {"
                         " if (!i.naturalWidth || /shields\\.io|badge/.test(i.src)) i.remove() })")
            if "at" in p:
                tab.eval_on_selector(p["at"], "e => e.scrollIntoView({block: 'start'})")
                tab.evaluate("window.scrollBy(0, -16)")
            tab.screenshot(path=str(out / f"{p['name']}.png"))
        browser.close()


def font(size: int):
    """The app's own font (Ubuntu Light, from egui), else a common one."""
    cargo = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))
    for f in sorted(glob.glob(f"{cargo}/registry/src/*/epaint_default_fonts-*/fonts/Ubuntu-Light.ttf")):
        return ImageFont.truetype(f, size)
    for f in ["/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/System/Library/Fonts/Helvetica.ttc",
              "C:/Windows/Fonts/segoeui.ttf"]:
        if Path(f).exists():
            return ImageFont.truetype(f, size)
    return ImageFont.load_default(size)


def card(lines: list, out: Path):
    """A title or end card: the icon and a few lines, on the app's dark grey."""
    img = Image.new("RGB", (W, H), (27, 27, 27))
    icon = Image.open(ROOT / "crates/taper-gui/assets/icon/taperbench-256.png").convert("RGBA")
    img.paste(icon, ((W - 256) // 2, 230), icon)
    d = ImageDraw.Draw(img)
    y = 540
    for text, size, colour in lines:
        f = font(size)
        w = d.textlength(text, font=f)
        d.text(((W - w) / 2, y), text, font=f, fill=colour)
        y += int(size * 1.6)
    img.save(out)


# ---------------------------------------------------------------- narration


def kokoro():
    from kokoro_onnx import Kokoro

    cache = Path(os.environ.get("TAPERBENCH_VIDEO_CACHE", Path.home() / ".cache/taperbench-video"))
    cache.mkdir(parents=True, exist_ok=True)
    for f in MODEL_FILES:
        if not (cache / f).exists():
            print(f"Downloading {f} (once)…", flush=True)
            urllib.request.urlretrieve(KOKORO + f, cache / f)
    return Kokoro(str(cache / MODEL_FILES[0]), str(cache / MODEL_FILES[1])), cache


def sentences(text: str) -> list:
    return [s for s in re.split(r"(?<=[.!?])\s+", " ".join(text.split())) if s]


def narrate(beats: list):
    """Each beat's narration, and when each of its sentences is said.

    Returns the samples, the sample rate, each beat's (start, length) in
    seconds and the captions as (start, end, text). A sentence already
    spoken is taken from the cache, so changing one line doesn't
    regenerate the rest.
    """
    k, cache = kokoro()
    rate = 24000
    audio, spans, captions = [], [], []
    t = 0.0
    for beat in beats:
        start = t
        for s in sentences(beat["say"]):
            said = speak(s)
            key = hashlib.sha256(f"{VOICE}|{SPEED}|{said}".encode()).hexdigest()[:20]
            clip = cache / f"{key}.wav"
            if not clip.exists():
                a, sr = k.create(said, voice=VOICE, speed=SPEED, lang="en-gb")
                sf.write(clip, a, sr)
            a, sr = sf.read(clip, dtype="float32")
            rate = sr
            captions.append((t, t + len(a) / sr, s))
            audio += [a, np.zeros(int(sr * SENTENCE_GAP), dtype=np.float32)]
            t += len(a) / sr + SENTENCE_GAP
        audio.append(np.zeros(int(rate * BEAT_GAP), dtype=np.float32))
        t += BEAT_GAP
        spans.append((start, t - start))
    return np.concatenate(audio), rate, spans, captions


def srt_time(t: float) -> str:
    ms = int(round(t * 1000))
    return f"{ms // 3600000:02}:{ms // 60000 % 60:02}:{ms // 1000 % 60:02},{ms % 1000:03}"


# ---------------------------------------------------------------- the edit


def pointer_sprite(scale: float = 1.2) -> Image.Image:
    """An arrow pointer like the systems' own, white with a black edge."""
    pts = [(0, 0), (0, 17), (4, 13), (7, 20), (10, 19), (7, 12), (12, 12)]
    big = 8
    img = Image.new("RGBA", (int(16 * scale * big), int(24 * scale * big)))
    d = ImageDraw.Draw(img)
    poly = [((x + 1) * scale * big, (y + 1) * scale * big) for x, y in pts]
    d.polygon(poly, fill="white", outline="black", width=int(1.2 * scale * big))
    return img.resize((int(16 * scale), int(24 * scale)), Image.LANCZOS)


def ease(u: float) -> float:
    u = min(max(u, 0.0), 1.0)
    return u * u * (3 - 2 * u)


def timeline(beats, spans, shots):
    """Each picture's slot: (start, end, picture, pointer target, clicked)."""
    slots = []
    for beat, (start, length) in zip(beats, spans):
        names = beat["show"]
        for i, raw in enumerate(names):
            clicked = raw.endswith("!")
            name = raw.rstrip("!")
            a = start + length * i / len(names)
            b = start + length * (i + 1) / len(names)
            slots.append((a, b, name, shots.get(name), clicked))
    return slots


def compose(slots, pictures: dict, duration: float, audio: Path, out: Path):
    sprite = pointer_sprite()
    ffmpeg = subprocess.Popen(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}",
         "-r", str(FPS), "-i", "-", "-i", str(audio), "-c:v", "libx264", "-preset", "medium", "-crf", "18",
         "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-shortest", "-movflags", "+faststart",
         str(out)],
        stdin=subprocess.PIPE,
    )
    cache = {}

    def picture(name):
        if name not in cache:
            cache.clear()
            cache[name] = Image.open(pictures[name]).convert("RGB").resize((W, H))
        return cache[name]

    pointer = (W * 0.6, H * 0.6)
    frames = int(duration * FPS) + 1
    slot = 0
    glide_from = pointer
    for n in range(frames):
        t = n / FPS
        while slot + 1 < len(slots) and t >= slots[slot + 1][0]:
            slot += 1
            glide_from = pointer
            target = slots[slot][3]
            if slots[slot - 1][3] is None and target is not None:
                # After a page or a card, the pointer comes in from nearby.
                glide_from = (min(target[0] + 260, W - 40), min(target[1] + 200, H - 40))
        a, b, name, target, clicked = slots[slot]
        into = t - a
        shown = name
        if target is None:
            # A page or a card: a slow push in instead of a pointer.
            img = picture(name)
            z = 1 + 0.03 * min(max((t - a) / max(b - a, 0.1), 0), 1)
            if name not in ("title", "end"):
                cw, ch = W / z, H / z
                img = img.crop((0, 0, cw, ch)).resize((W, H), Image.BILINEAR)
            frame = img.copy()
            draw_pointer = False
        else:
            x, y, drawn = target
            u = ease(into / GLIDE)
            pointer = (glide_from[0] + (x - glide_from[0]) * u, glide_from[1] + (y - glide_from[1]) * u)
            arrived = into >= GLIDE
            # Clicked, or showing a tooltip: the picture before stays up
            # until the pointer gets there.
            if (clicked or drawn) and not arrived and slot > 0:
                shown = slots[slot - 1][2]
            frame = picture(shown).copy()
            draw_pointer = not (drawn and arrived)
            if clicked and GLIDE <= into < GLIDE + 0.35:
                r = 10 + 40 * (into - GLIDE)
                ring = Image.new("RGBA", (W, H))
                ImageDraw.Draw(ring).ellipse((x - r, y - r, x + r, y + r), outline=(255, 214, 10, 200), width=4)
                frame.paste(ring, (0, 0), ring)
        if draw_pointer:
            frame.paste(sprite, (int(pointer[0]), int(pointer[1])), sprite)
        ffmpeg.stdin.write(frame.tobytes())
    ffmpeg.stdin.close()
    if ffmpeg.wait() != 0:
        sys.exit("ffmpeg failed")


# ---------------------------------------------------------------- reuse


def fingerprint(path: Path, pictures: dict, frames: Path) -> str:
    """A hash of everything the finished video is made from: the script,
    the tools that make it (how it's narrated, timed and drawn), each
    picture's pixels and where the pointer goes. Pixels rather than the
    PNG files, so a picture saved differently but looking the same still
    counts as the same."""
    h = hashlib.sha256()
    for f in [path, HERE / "make_video.py", HERE / "lexicon.py", HERE / "requirements.txt",
              frames / "shots.txt"]:
        h.update(f.name.encode() + b"\0" + f.read_bytes() + b"\0")
    for name in sorted(pictures):
        with Image.open(pictures[name]) as img:
            img = img.convert("RGB")
            h.update(f"{name}\0{img.size}\0".encode() + img.tobytes())
    return h.hexdigest()


def read_inputs(folder: Path) -> dict:
    """A video-inputs.txt: each video's name and its inputs' hash."""
    f = folder / INPUTS
    if not f.exists():
        return {}
    return {name: digest for digest, name in (line.split() for line in f.read_text().splitlines() if line)}


def outputs(name: str) -> list:
    return [f"{name}.mp4", f"{name}.srt", f"{name}.vtt", f"{name}.chapters.txt"]


# ---------------------------------------------------------------- main


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("scripts", type=Path, nargs="*",
                    help="the videos' scripts (default: every script in docs/video/scripts)")
    ap.add_argument("--no-capture", action="store_true", help="reuse the app frames from the last run")
    ap.add_argument("--reuse", type=Path, metavar="DIR",
                    help="copy each video whose inputs are unchanged from DIR (the last release's videos "
                         f"and its {INPUTS}) instead of making it again")
    args = ap.parse_args()
    previous = read_inputs(args.reuse) if args.reuse else {}
    if args.reuse:
        print(f"{len(previous)} video(s) listed in {args.reuse / INPUTS}", flush=True)
    failed, made, reused = [], {}, []
    for path in args.scripts or sorted((HERE / "scripts").glob("*.toml")):
        # One video that won't build doesn't stop the others.
        try:
            made[path.stem], copied = make(path, args.no_capture, previous, args.reuse)
            if copied:
                reused.append(path.stem)
        except (Exception, SystemExit) as e:
            print(f"FAILED {path.name}: {e}", file=sys.stderr)
            failed.append(path.name)
    # Each video made or copied, and its inputs' hash, for the next release
    # to compare with.
    (ROOT / "target/video").mkdir(parents=True, exist_ok=True)
    (ROOT / "target/video" / INPUTS).write_text("".join(f"{d} {n}\n" for n, d in sorted(made.items())))
    print(f"\n{len(made) - len(reused)} video(s) made, {len(reused)} unchanged and copied"
          + (f" ({', '.join(reused)})" if reused else ""))
    if failed:
        sys.exit(f"{len(failed)} video(s) didn't build: {', '.join(failed)}")


def make(path: Path, no_capture: bool, previous: dict, reuse: Path | None):
    """Makes one video; returns its inputs' hash and whether it was copied
    unchanged from `reuse`."""
    script = tomllib.loads(path.read_text())
    name = path.stem
    work = ROOT / "target/video" / name
    frames, pages = work / "frames", work / "pages"
    # Fresh pages each time: a page a script no longer names mustn't count
    # among its inputs.
    if pages.exists():
        shutil.rmtree(pages)
    pages.mkdir(parents=True)

    if not no_capture:
        capture_app(path, frames)
    shots = read_shots(frames)
    photograph_pages(script.get("page", []), pages, work)
    card([(script["title"], 72, (240, 240, 240)), (script["subtitle"], 40, (170, 170, 170))], pages / "title.png")
    card([(script["next"], 52, (240, 240, 240)), (f"User guide: {script['guide']}", 40, (110, 170, 255))],
         pages / "end.png")

    pictures = {p.stem: p for p in list(frames.glob("*.png")) + list(pages.glob("*.png"))}
    beats = script["beat"]
    missing = [n.rstrip("!") for b in beats for n in b["show"] if n.rstrip("!") not in pictures]
    if missing:
        sys.exit(f"no picture for {', '.join(missing)}")

    digest = fingerprint(path, pictures, frames)
    if reuse and previous.get(name) == digest and all((reuse / f).exists() for f in outputs(name)):
        for f in outputs(name):
            shutil.copyfile(reuse / f, work / f)
        print(f"\n{work / (name + '.mp4')}: unchanged, copied from {reuse}", flush=True)
        return digest, True

    audio, rate, spans, captions = narrate(beats)
    narration = work / "narration.wav"
    sf.write(narration, audio, rate)
    duration = len(audio) / rate

    with open(work / f"{name}.srt", "w") as f:
        for i, (a, b, text) in enumerate(captions, 1):
            f.write(f"{i}\n{srt_time(a)} --> {srt_time(b)}\n{text}\n\n")
    # The same captions as WebVTT, for the guide's Videos page.
    with open(work / f"{name}.vtt", "w") as f:
        f.write("WEBVTT\n\n")
        for a, b, text in captions:
            f.write(f"{srt_time(a).replace(',', '.')} --> {srt_time(b).replace(',', '.')}\n{text}\n\n")
    with open(work / f"{name}.chapters.txt", "w") as f:
        for beat, (start, _) in zip(beats, spans):
            if "chapter" in beat:
                s = int(start)
                f.write(f"{s // 60}:{s % 60:02} {beat['chapter']}\n")

    compose(timeline(beats, spans, shots), pictures, duration, narration, work / f"{name}.mp4")
    print(f"\n{work / (name + '.mp4')}: {duration:.0f} s")
    print((work / f"{name}.chapters.txt").read_text())
    return digest, False


if __name__ == "__main__":
    main()
