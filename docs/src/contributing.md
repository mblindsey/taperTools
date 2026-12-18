# Editing this guide and the tooltips {#contributing}

This page is for anyone improving TaperBench's help. For reporting
problems, building, testing and sending changes to the code, see
[CONTRIBUTING.md](https://github.com/mblindsey/taperbench/blob/main/CONTRIBUTING.md)
in the repository.

## Where things live {#where-things-live}

| What | Where |
| --- | --- |
| This guide | `docs/src/*.md`, table of contents in `docs/src/SUMMARY.md` |
| Every tooltip in the app | `crates/taper-gui/help/tooltips.toml` |
| Where the guide is published | `docs_url` at the top of `tooltips.toml` |

## How a tooltip links here {#how-links-work}

Each entry in `tooltips.toml` looks like this:

```toml
[convert.flac_level]
tip = "How hard FLAC works to make the file small. ..."
doc = "convert.md#flac-level"
```

`tip` is the text shown when hovering. `doc` names a page in `docs/src/` and
an anchor on it. Anchors are written at the end of a heading, so they don't
change if the heading's wording does:

```markdown
## FLAC level {#flac-level}
```

The tooltip's **Learn more** link, F1 and the **?** buttons all open
`docs_url` + `convert.html#flac-level`.

## Rules of thumb {#rules-of-thumb}

- Write for someone who knows taping but not audio engineering. Explain a
  term the first time it appears, or link to the [Glossary](glossary.md).
- Keep tooltips to one to three sentences: what it does, and when you'd use
  it. Put the details in the guide.
- Say what happens to the user's files (copies or changes in place).
- Never rename an anchor that a tooltip uses; add a new one instead.

## Checking your changes {#checking-changes}

`cargo test -p taper-gui` fails if a tooltip links to a page or anchor that
doesn't exist, or if the code uses a tooltip name missing from
`tooltips.toml`. To preview the guide, install
[mdBook](https://rust-lang.github.io/mdBook/) and run
`mdbook serve docs --open`.

## Code and pictures from elsewhere {#provenance}

Write the guide and tooltips in your own words, even when an archive.org,
etree or band page says it well: link to it instead of copying it. The same
goes for code, pictures and test files: anything taken or translated from
another project needs its source, version and license named in a comment
and in `THIRD_PARTY_NOTICES.md`, with its copyright notice kept, and its
license must fit TaperBench's GPL-3.0-or-later. This applies whether a person
or an AI assistant wrote the change.

## Making screenshots {#screenshots}

The guide's pictures are screenshots of the real app. A few environment
variables set it up without the real world's moving parts:

| Variable | What it does |
| --- | --- |
| `TAPERBENCH_TAB` | Opens on a tab: `editor`, `render`, `upload`, `show` or `tools` |
| `TAPERBENCH_CONFIG_DIR` | Keeps settings and profiles in this folder instead of your own (`TAPERTOOLS_CONFIG_DIR`, the old name, works too) |
| `TAPERBENCH_DEMO_DRIVE` | Adds a "demo" CD drive that plays a folder of CD-quality WAV files (one per track) as a disc. A file named `00…` is hidden audio before track 1; an optional `disc.cue` gives CD-Text (`TITLE`, `PERFORMER`), `MEDIUM CD-R` or `CD-RW`, and per track `FLAGS PRE` and `PREGAP mm:ss:ff` |

Use made-up bands and shows in screenshots, never real people's details.

Some pictures are made by tests that drive the app with generated audio,
so they can be made again after a change. Run them on Linux, then look at
every picture before committing it:

```sh
cargo test -p taper-gui docs_show_info_pictures -- --ignored
cargo test -p taper-gui docs_editor_pictures -- --ignored
cargo test -p taper-gui docs_theme_pictures -- --ignored
cargo test -p taper-gui docs_upload_pictures -- --ignored
cargo test -p taper-gui docs_upload_photos_picture -- --ignored
cargo test -p taper-gui docs_verify_picture -- --ignored
cargo test -p taper-gui docs_shntool_picture -- --ignored
cargo test -p taper-gui docs_accessibility_pictures -- --ignored
```

The first makes the Show info and Render pictures; the second the Editor
pictures that show the split list, the lanes and mixer, suggested splits,
recorder marks and an FX chain (it builds the test plugin first); the
third the picture of the retro themes; the fourth the Upload tab's
archive.org pictures (the rules, a band's policy notes and the Taper's
Section); the fifth the Upload tab's Show photos picture; the sixth the
picture of a checksum check (Tools › Checksums and checks); the seventh
Tools › shntool functions running len by disc (also in the README); the
eighth the Files tab (also in the README), the Editor in the light theme
and the keyboard focus ring.

The social preview picture (`images/social-preview.png`, 1280×640), which
link previews show for the guide and which is uploaded by hand as the
GitHub repository's Settings › Social preview, is put together from the
icon, the name and the Editor picture above. After changing any of them, run
`python3 ci/social/make_social_preview.py`, look at the result, commit it
and upload it to GitHub again.

## Making the demo videos {#videos}

The [videos](videos.md) are made the same way, from one script per video
in [`docs/video/scripts/`](https://github.com/mblindsey/taperbench/tree/main/docs/video/scripts):
a test drives the app on a generated, made-up show and saves its frames, a
free voice that runs on your computer reads the script, and ffmpeg puts
them together, with captions and YouTube chapters. Each release makes
them in CI (`videos.yml`), and the guide plays that release's videos. Only
a video whose pictures, script or video tools changed since the last
release is made again; the others are copied from it. To build them yourself after a change to the app:

```sh
python3 docs/video/make_video.py                                      # every video
python3 docs/video/make_video.py docs/video/scripts/t01-convert.toml  # one
```

[`docs/video/README.md`](https://github.com/mblindsey/taperbench/blob/main/docs/video/README.md)
says what it needs and how to write a script.
