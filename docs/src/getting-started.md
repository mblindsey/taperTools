# Getting started {#getting-started}

*Videos: [G1. TaperBench in 3 minutes](videos.md#g1-overview), [G2. Install and first launch](videos.md#g2-install)*

TaperBench follows the path a show takes from your recorder to a finished
set of tracks. The tabs are numbered steps, 1 to 5, left to right in that
order:

1. **[Files](files.md)**: add what came off the recorder. Usually that's one
   WAV for the whole show, several WAVs because the recorder started a new
   file at its size limit (often 2 GB or 4 GB), or a multitrack **polywav**. Drag files or whole
   folders onto the window, or use **Add files…** / **Add folder…**, then
   press **Open in the Editor**.
2. **[Show info](show-info.md)**: the show's details (artist, date, venue,
   source, lineage...), your saved taper profiles and the setlist. Render
   writes them into the tags and the info file.
3. **[Editor](editor.md)**: make it sound right and cut it into tracks. Add
   fades, balance the mics, EQ, plugins and normalization, listen as you
   go, add a split at the start of each song, and trim off the tape that
   ran before and after the show.
4. **[Render](render.md)**: write the finished tracks, usually as FLAC, with
   the bit depth and sample rate you want, their tags, checksums and the
   info file.
5. **[Upload](upload.md)**: share the finished folder. Upload it to the
   Live Music Archive or its Taper's Section, copy it to a NAS or your
   Dropbox / Google Drive / Box / OneDrive / iCloud Drive / Proton Drive
   folder, or make a .torrent.

Last, apart from the numbered steps, comes **[Tools](tools.md)**, with quick one-off jobs that aren't part
of a show's path, such as making MP3s from FLACs you made earlier, checking
a download's checksums or fixing SBEs.

**Nothing you do in the Editor changes a file.** Splits, joins, EQ,
plugins, level and every other setting are only instructions until you
render, and Render always writes *new* files. Your recordings stay exactly
as they came off the recorder. (A few Tools jobs, such as Edit tags, Rename
and ReplayGain, change files in place, and say so.)

Save your work as a [project](projects.md) to come back to it, fix a
mistake and render again.

## Moving through the steps {#steps}

Each step's tab has one main button, filled with the highlight colour and
in bold, at the bottom right of the window: **Next: Show info** on Files,
**Next: Editor** on Show info, **Next: Render** on the Editor, **Render**
on Render and **Upload** on Upload. Beside it, the bar says what the
button will do or what it still needs (Render's says where the tracks go,
or what's in the way, in red).

The numbers are the usual order, not a rule: go to any tab whenever you
like, as often as you like. Tapers often render, listen on headphones, in
the car or on the home stereo, then come back to the Editor and render
again. TaperBench never marks a step as done; you decide when the show is
finished.

![The status bar along the bottom of the Files tab, with Next: Show info at the right](images/next-step.png)

## A typical show {#a-typical-show}

1. Copy the files off your recorder and drop the folder on **Files**. Files
   the recorder split at its size limit (2 GB, 4 GB and the other sizes
   recorders use) are recognised and joined back into one recording. Press **Open in the Editor**.
2. On **Show info**, pick your [taper profile](profiles.md) (make one the
   first time), check the artist and date, and press **Look up the
   setlist**. Fix or type any songs it didn't find.
3. In the **Editor**, add a short fade in and fade out, normalize the
   loudness if you like, and add a split at the start of each song
   (press **S** while it plays, or let **Find gaps** suggest them). **Fill names** names the
   splits from the setlist.
4. On **Render**, choose **FLAC**, 16-bit / 44.1 kHz if it's for CD, tick
   **.ffp**, **.md5** and **Info file**, and press **Render** at the bottom
   right.
5. On **Upload**, pick where to send the new folder under **Send to** (a
   torrent, a folder, or the Live Music Archive or the Taper's Section, for
   a taper-friendly band without an LMA collection) and press **Upload**.

## The log {#the-log}

The panel near the bottom shows what each job did, one line per file.
Lines starting with **OK** worked; lines starting with **FAILED** (in red)
didn't, and say why. The [pre-render check](render.md#pre-render-check)
adds **ERROR:** (red), **WARNING:** (amber) and **TIP:** (blue) lines. Below it, the status bar along the bottom of the
window shows the last thing that happened, and while a job runs, a short
progress bar with the percent and the time left and a **Stop** button
(see [Progress](#progress)). **Clear log**, in the status bar, empties the
log; it doesn't touch any files.
You can drag the top edge of the log to make it bigger, and hide or show it
with **Log** at the top left of the Editor (see [Panes](#panes)).

## Progress {#progress}

When a job runs for more than a second or two (a render, an upload, a
download from archive.org, a rip or burn, a copy from a data disc, a
torrent, a batch of conversions or checks), a progress window opens in the middle of the app:

![The progress window during a render: the step, a percent bar, how much is done and left, the speed, the time so far and the time left](images/progress-window.png)

- **The step** it's on, such as *Writing track 9 of 21*, *Reading (pass 1
  of 2)* or *Copying 1977-05-08*.
- **Done**: how much is done, of how much, and what's left, in what the
  job works through: gigabytes for uploads, downloads, copies, imports and torrents,
  audio time for renders, rips and burns, and files for batches. A job
  that can't tell its total (Find plugins, Read disc) shows a moving bar
  and the time so far.
- **Speed**: MB/s, or for audio how many times faster than real time
  (*42× real time*; for a CD drive, *8.0× speed*).
- **Elapsed** and **Time left**. The time left is worked out from the speed
  over the last 20 seconds, so it follows a connection or drive that speeds
  up or slows down; it says *estimating…* for the first few seconds, and
  starts over when a job begins a second pass (a render that measures the
  show first, a secure rip's checking pass).

**Hide** puts the window away so you can keep working; the job carries on,
and its percent and time left stay in the bar at the top of the log. Click
that bar, or **Show progress**, to bring the window back.

**Stop** stops the job where that's safe; what was finished stays. While a
burn is writing or blanking a disc, Stop asks first, because stopping then
leaves the disc unusable (a CD-R can't be written again; a CD-RW has to be
blanked).

The log gets the same numbers: a progress line about every tenth of the
way (at least once a minute), and when the job ends, how long it took, how
much it did and its average speed, for example `Took 12:41, 2.90 GB, 3.8 MB/s
on average.` Quick jobs, under five seconds, skip the progress lines. The
command line (`taper render`, `taper rip`, `taper burn`, `taper import`,
`taper download`)
shows the same progress line on the terminal, rewritten in place.

## Panes {#panes}

The log, the Files tab's **Recording** section and the Editor's
**Processing** panel, **Mixer** and **Split list** are panes you can size
to suit you, and so are the parts of the Editor's track lanes. They all work the same way:

- **Drag the divider** between a pane and the rest of the window. The
  divider lights up and the pointer changes when you're over it.
- **Double-click the divider** to put that pane back to its starting size.
- **Drag a pane past its smallest size** to close it; drag the edge it
  closed to (or use its button in the **Show:** row at the top left of the
  Editor) to open it again.
- A pane never takes the room the rest of the window needs. In a small
  window the panes give up room first, and what's inside them wraps or
  scrolls instead of being cut off. Nothing is ever drawn over anything
  else: in a narrow window **Open project…**, **Save project**, **Settings**,
  **Theme** and **Help** move to a row of their own under the tabs, and long names
  are shortened with "…" (point at one to see all of it).
- **Right-click Processing, Mixer, Split list or Log** in the Editor's
  **Show:** row and choose **Reset layout** to put every pane, divider and
  track lane back to its starting size, every pane open, and the window back
  to its starting size.

Inside the Editor's track lanes, the lines between the parts work the same
way (see [Resizing the lanes](editor.md#resize-lanes)): drag the line
between the track controls and the waveform to make the controls wider or
narrower, the line under the overview strip to make it taller or shorter,
and the line between two lanes to give one of them more height. Double-click
a line to put it back.

This is the "splitter" that macOS, Windows and Linux desktops all use (a
split view, splitter or paned window): a thin line between two parts, a
two-headed arrow pointer over it, drag to move it, each part with a
smallest and largest size, and the sizes remembered. TaperBench draws its
own window, so it looks and works the same on all three. Any pane or
divider added later works this way too.

TaperBench remembers each pane's and divider's size, which panes you
closed and the window's size between sessions, in `layout.toml` in its
settings folder.

## Settings and text size {#settings}

**Settings**, next to **Theme** (or Cmd+, / Ctrl+,), sets the text size
(100% to 200%; also Cmd/Ctrl + and −, and Cmd/Ctrl 0 to reset), the theme,
Reduce motion, and what every new project starts with. See
[Settings](settings.md).

## Light and dark {#theme}

Click **Theme**, next to **Help** at the top right (or use the same choice in [Settings](settings.md)), to pick how TaperBench
looks:

- **Match system** (the default): light when your computer is set to
  light, dark when it's set to dark, and it switches as soon as your
  computer does, without restarting. On macOS that's System Settings ›
  Appearance, on Windows Settings › Personalization › Colors, and on Linux
  your desktop's own light/dark setting (GNOME, KDE Plasma and most others
  share it through the desktop portal). Where the desktop doesn't say,
  TaperBench is dark.
- **Light** or **Dark**: always that, whatever the computer is set to.
- **High contrast**: white and yellow on black, with heavy edges and a
  thick focus ring, for low vision or bright rooms (see
  [Accessibility](accessibility.md#high-contrast)).

![The Editor in the light theme](images/editor-light.png)

In either theme the Editor's track lanes, waveform and mixer stay dark,
like a mixing desk, so the waveform and meters read the same way in both.

Light and Dark meet WCAG 2.2 AA for contrast, and High contrast AAA for
text: see [Accessibility](accessibility.md).

### Retro themes {#retro-themes}

Below those, the Theme menu has five retro looks, each after an era of
taping gear or screens. They're original designs, not copies of any
product:

- **Brushed Silver Deck**: a late-70s cassette deck. Light aluminium
  panels, black legends and amber meters.
- **Studio Console**: a 60s and 70s broadcast desk and reel-to-reel. Cream
  panels, dark green controls and a light-blue accent.
- **Digital Deck LCD**: a DAT or MiniDisc recorder. A charcoal body,
  grey-green display text and orange LEDs.
- **Late-90s Media Player**: gunmetal panels, square buttons and bright
  green readouts.
- **Phosphor Green**: a green-screen terminal. Green on black throughout.

![The Editor's lanes and mixer in each retro theme, from left to right as listed above](images/themes-retro.png)

A retro theme colours the whole window, the Editor's waveform, overview,
markers and meters, and the mixer. Two things stay the same in every
theme: **clip red** (the clip lights and the red ticks for clipped
samples) is always the same red, so a clip always looks like a clip, and
the text keeps the usual font, with times and lists in monospace as
always. A retro theme doesn't follow the computer's light or dark
setting; pick Match system to go back to that. The retro themes are for fun: unlike Light
and Dark, they aren't checked against the WCAG contrast minimums.

TaperBench remembers your choice in `appearance.toml` in its settings
folder.

## Delete and remove buttons {#delete-and-remove}

Two small icons do the same job everywhere, as on macOS, Windows and
Linux desktops:

- **🗑 (trash can)** deletes something you made in TaperBench: a split, an
  EQ band, a plugin with its settings, a profile. Undo brings back a split
  or a band; a profile asks first.
- **✕** takes something off a list and leaves it where it is: the album
  art picture stays on your disk.

Hover either one to see exactly what it does. Buttons in a toolbar that
name a whole action, such as **Delete split (Del)** or **Clear trims**,
keep their words.

## Getting help {#getting-help}

- **Hover** over anything for a short explanation.
- Click **Learn more** in that explanation, or press **F1** (Windows and
  Linux) or **Cmd+?** (macOS) while hovering, to open this guide at the
  matching section.
- Press **F1** with the pointer over nothing in particular, or choose
  **Help › TaperBench guide** at the top right, to open the page for the
  tab you're on.
- The **?** buttons next to headings open their section too.

The **Help** menu also has **Keyboard shortcuts**, **Report a problem** and
**About TaperBench**, which shows your version, the license and the
[privacy note](licenses.md#privacy).

Found something confusing or wrong? Please
[open an issue](https://github.com/mblindsey/taperbench/issues), and paste
in the version info from **Help › About TaperBench › Copy version info**.
