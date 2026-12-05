# Getting started {#getting-started}

TaperTools works the same way on every tab:

1. **Add your files** on the [Files](files.md) tab. Drag files or whole
   folders onto the window, or use **Add files…** / **Add folder…**.
2. **Pick what to work on.** Tick files in the list to work on just those.
   With nothing ticked, every tab works on *all* the files in the list.
3. **Go to a tab**, choose your settings and press its button (for example
   **Convert 12 files**).
4. **Watch the log** at the bottom of the window for the result.

TaperTools never changes your original recordings unless a button says so
(Tags, Rename and ReplayGain write to the files themselves; everything else
makes new copies).

## A typical show {#a-typical-show}

Here is one common path from recorder to trade:

1. Copy the WAV files off your recorder and drop the folder on the
   **Files** tab.
2. If you recorded one long file, open it on the **Editor** tab, add a split
   at the start of each song and press **Split into tracks**.
3. On **Process**, add a short fade in and fade out, and if you like,
   normalize the loudness. Press **Process**.
4. On **Convert**, choose **FLAC**, tick **.ffp** and **.md5**, and convert.
5. Make a [taper profile](profiles.md) once, then build the
   [info file](info-file.md) with the set list from the band's fan site or setlist.fm.
6. On **Tools**, make a torrent of the show folder.

## The log {#the-log}

The panel at the bottom shows what each job did, one line per file.
Lines starting with **OK** worked; lines starting with **FAILED** (in red)
didn't, and say why. While a job runs you'll see a progress bar and a
**Stop** button. **Clear log** empties the panel; it doesn't touch any files.
You can drag the top edge of the log to make it bigger.

## Getting help {#getting-help}

- **Hover** over anything for a short explanation.
- Click **Learn more** in that explanation, or press **F1** (Windows and
  Linux) or **Cmd+?** (macOS) while hovering, to open this guide at the
  matching section.
- Press **F1** with the pointer over nothing in particular, or click the
  **Help** button at the top right, to open the page for the tab you're on.
- The **?** buttons next to headings open their section too.

Found something confusing or wrong? Please
[open an issue](https://github.com/mblindsey/tapertools/issues).
