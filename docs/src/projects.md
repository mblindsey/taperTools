# Projects: saving your work {#projects}

*Video: [W16. Projects](videos.md#w16-projects)*

A **project** remembers everything you set up for a show, so you can close
TaperBench, come back, fix something and render again without starting over:

- the files on the Files tab, and how the recording is put together (which
  files are joined end to end, which play side by side, which polywav
  channels);
- the splits, with every track's name, performer and fades, the
  trimmed head and tail, and the [set breaks cut out](editor.md#set-breaks);
- the processing: fades, the track mixer, EQ, plugins (with all their
  settings), recentering, stereo width and level;
- the Show info details and setlist, and which profile is used (a
  project saved without one uses your default profile; if its profile
  isn't on this computer, the status line says so and your default is
  used, never the profile of the show you had open before);
- the Render settings: format, bit depth, sample rate, dither, folder, file
  names and the tick boxes.

The audio itself isn't in the project, only where the files are. A project
is a small text file ending in `.ttproj`.

When one recording holds more than one band, the Editor's
[Split into shows](editor.md#split-into-shows) saves a project for each
band, in its own folder beside its part of the audio; open each one as
below.

## Saving and opening {#saving-and-opening}

The buttons at the top right of the window:

- **Save project** saves to the project file you opened or last saved, or
  asks where the first time.
- **Save project as…** saves a copy under a new name or in a new place.
- **Open project…** opens one. Everything set up now is replaced by what's
  in the project, and the Editor opens with the recording. The project's
  name shows beside the buttons.

[Render](render.md#save-project) can also save the project into the output
folder with the tracks, so a show's folder always has what made it.

A project only loads plugins installed in the usual plugin folders (the
ones TaperBench lists in the Editor). Opening a project from someone else
can't make TaperBench run a plugin from the show folder or anywhere else:
a plugin there is reported instead of loaded. Install it in a plugin
folder, or remove it from the FX chain.

## Fixing a mistake {#fixing-a-mistake}

Say you render a show, then notice a split in the wrong place, an EQ
setting you don't like, and a misspelled song title:

1. **Open project…** and pick the `.ttproj` (in the rendered folder, if
   Render saved it there).
2. Move the split in the Editor, change the EQ, and fix the title in the
   split list.
3. On Render, tick **Replace files already there** (or choose a new folder)
   and press **Render**.

The new tracks, tags, checksums and info file replace the old ones. Your
recording is never touched, so you can do this as often as you like.

## Moved folders {#moved-folders}

If the show's folder has moved (to another disk, or another computer),
TaperBench looks for the files in the same place relative to the project
file, then next to it. That works between systems too: a project saved on
Windows finds its `C:\...` files on a Mac or Linux computer this way. A copy found there comes first even when the file
is still at its old place, so a show folder copied with its project uses
its own recording, not the one it was copied from. If the recording comes
from outside the project's folder all the same, `taper render` names the
files it uses. If a file still can't be found, the status line at
the bottom says which; put it back, or add it again on the Files tab.
It never looks outside the project's folder for a file that moved, so a
project from someone else can't pull a file from elsewhere on your
computer into the tracks.

A project opened from a different folder than the one it was saved in
(moved, copied, or from someone else) doesn't keep Render's output folder,
the folder to make the show folder in, or **Replace files already there**:
those belong to the computer it was saved on. Render puts the tracks next
to the recording until you choose a folder, and replaces nothing. The
status line says so when the project had them. Its cover and show photos
come only from the project's own folder (by name, next to the project
file), never from elsewhere on your computer, because Render copies them
into the show folder you share: add them again on Show info if they were
somewhere else. A project you open from the
folder it was saved in (including the one Render saves with the tracks)
keeps them all, as long as this computer's TaperBench saved it: every
saved project carries a seal made with a random key kept in TaperBench's
settings folder, so a project from someone else that names your folder
still counts as from somewhere else. A project saved by a version before
0.1.28, or on another computer, gets the seal the next time you save it.
A file on a network server (`\\server\share\...` on Windows) named in a
project from somewhere else isn't looked at, only its name next to the
project: on Windows, looking at a file on a server sends that server your
sign-in.

## Rendering from the command line {#command-line}

The `taper` command-line tool renders a project exactly as the Render tab
does, which is handy for rendering again in another format, or for many
shows at once:

```sh
taper render "1977-05-08 Grateful Dead.ttproj"
taper render show.ttproj -f mp3 -d ~/Music/mp3s --no-project
taper render show.ttproj --dry-run     # list what it would write
```

Options change only what they name: `-f` the format, `-d` the exact
folder, `-n` and `--folder` the [file and folder name
patterns](render.md#file-names), `--abbr` and `--extra` the abbreviation
and [Name extra](show-info.md#name-extra), `--set-numbers` set numbers in
track names, `-b` and `-r` the bit depth and sample rate, `--start` and
`--end` the trims, `--cut` adds a set break to cut out, `--force` replaces tracks already there. `--force` counts for that one
run only: a project saved with it (or with **Replace files already
there** ticked in the app) replaces nothing on the command line without
`--force` again. `-d` is saved as a full path, so rendering the project
again from another folder writes to the same place. `--dry-run` writes
nothing, and fails where the render would (a `--tracks` number the show
doesn't have, file names that clash). Everything else (the splits and
their fades, the processing, the show details) comes from the project;
change those in the app.

`taper render` can also start from the recording's files, without a
project: `taper render ZOOM0001.WAV ZOOM0001_002.WAV --at 4:12 9:30
--titles songs.txt --artist "The Band" --date 2024-05-04` joins the parts,
cuts the tracks and saves a project with them that the app can open. Run
`taper render --help` for every option.
