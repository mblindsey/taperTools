# Projects: saving your work {#projects}

A **project** remembers everything you set up for a show, so you can close
TaperTools, come back, fix something and render again without starting over:

- the files on the Files tab, and how the recording is put together (which
  files are joined end to end, which play side by side, which polywav
  channels);
- the splits, with every track's name and performer;
- the processing: fades, the track mixer, EQ, plugins (with all their
  settings), recentering, stereo width and level;
- the Show info details and setlist, and which profile is used;
- the Render settings: format, bit depth, sample rate, dither, folder, file
  names and the tick boxes.

The audio itself isn't in the project, only where the files are. A project
is a small text file ending in `.ttproj`.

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

## Fixing a mistake {#fixing-a-mistake}

Say you render a show, then notice a split in the wrong place, an EQ
setting you don't like, and a misspelled song title:

1. **Open project…** and pick the `.ttproj` (in the rendered folder, if
   Render saved it there).
2. Move the split in the Editor, change the EQ, and fix the title in the
   split list.
3. On Render, tick **Replace files already there** (or choose a new folder)
   and press **Render to output files**.

The new tracks, tags, checksums and info file replace the old ones. Your
recording is never touched, so you can do this as often as you like.

## Moved folders {#moved-folders}

If the show's folder has moved (to another disk, or another computer),
TaperTools looks for the files in the same place relative to the project
file, then next to it. If a file still can't be found, the status line at
the bottom says which; put it back, or add it again on the Files tab.
