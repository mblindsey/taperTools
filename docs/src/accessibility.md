# Accessibility {#accessibility}

TaperBench aims to meet **WCAG 2.2 level AA**, the standard that
Section 508 (in the US) and EN 301 549 (in the EU) apply to desktop
software. The **Light** and **Dark** themes are built to it; the
[retro themes](getting-started.md#retro-themes) are for fun and don't
promise the same contrast.

## Screen readers {#screen-readers}

TaperBench describes its window to screen readers through each system's
own accessibility interface, for VoiceOver on macOS, Narrator and NVDA on
Windows, and Orca on Linux. Every button, tick box, menu, slider and text box has
a name a screen reader reads out: the label beside it ("Artist", "FLAC
level", "Dither"), or, where nothing beside it says, a name of its own
(each file's tick box on the Files tab is "Select" and the file's name;
the mixer's M, S and Ø buttons are "Mute", "Solo" and "Invert
polarity"). The app's own tests fail if a control has no name, so a new
one can't slip in without one.

The Editor's drawn controls read out too:

- **The waveform** reads as the playhead: where it is, in which track and
  that track's name ("playhead at 1:23.45 of 2:01:10.00, in track 03 of
  14, Tennessee Jed"). Tab to it and the Editor's
  [keyboard shortcuts](keyboard.md#editor) work there, as they do with
  nothing focused; a screen reader's increase and decrease go to the next
  and previous split. The **overview** strip above it reads the stretch
  the waveform shows.
- **The split list** names each row's controls by its track: "Track 03,
  starts at 12:40.00, 5:02.33 long", "Track 03 set", "Track 03 name" and
  "Track 03 name menu".
- **The mixer**: each track's lane header and strip is a group named
  after the track ("Strip 3 Soundboard L"), so its Mute, Solo, Gain,
  **Fader** and **Pan** (**Balance** for a stereo track) say which track
  they're on. Faders and pan knobs read their value ("+2.0 dB",
  "left 30") and move with the arrow keys (see
  [Mixer keys](keyboard.md#mixer)).
- **The meters** read their peaks: a track's meter its latest peak and
  whether it reached full scale; the playback and master meters the
  highest peak on each side since the last reset, and which clip lights
  are on. **Reset peaks** clears them.

New lines in the [log](#status-line) are read out as they arrive, and so
is a running job's progress.

## The status line {#status-line}

The bottom bar has a status line that screen readers read on their own,
without the keyboard focus moving (a polite live region, WCAG's Status
Messages): each new line in the log (a burst of more than three is summed
up as how many came and the last of them), and a running job's progress at
each tenth done ("Render 40%"). The log's own progress lines, indented,
aren't read, so it doesn't talk over you.

## Keyboard {#keyboard}

- **Tab** and **Shift+Tab** move from control to control in reading order.
  The control you're on has a ring around it, in the theme's highlight
  colour, so you can always see where you are.
- **Space** or **Enter** presses the button or ticks the box you're on.
- **Cmd+1** to **Cmd+6** (**Ctrl+1** to **Ctrl+6** off a Mac) go straight
  to Files, Show info, Editor, Render, Upload and Tools.
- **Cmd+,** (**Ctrl+,** off a Mac) opens [Settings](settings.md).

![The keyboard focus ring on the Show info tab](images/keyboard-focus.png)

All of TaperBench's shortcuts are on the
[Keyboard shortcuts](keyboard.md) page.

## Text size and motion {#text-size}

**Cmd +** and **Cmd −** (**Ctrl** off a Mac) make all of TaperBench's text
and controls larger or smaller, from 100% to 200%, and **Cmd 0** puts it
back; the slider is in [Settings](settings.md#text-size), which also has
**Reduce motion** to turn off the slide and fade of opening menus and
sections. TaperBench remembers both.

## Reading the window {#reading}

- Text is 14 pixels (at 100%), code and paths 13. Each tab's title is
  18 pixels and bold, and each section's title 15 pixels and bold, so the
  parts of a tab stand out from each other.
- Buttons, tick boxes and menus are at least 24 pixels tall (WCAG 2.2's
  Target Size (Minimum)), the mixer's strips and the Editor's track
  headers included: their M, S, Ø, FX and power buttons, pan knobs and
  level boxes are 24 pixels, packed close as on a mixing desk, with
  smaller text.
- The tabs are numbered steps (1 Files to 5 Upload), and each has one
  main button, filled and bold, at the bottom right (see
  [Moving through the steps](getting-started.md#steps)). Tab reaches it
  like any other button.

## Contrast {#contrast}

In the Light and Dark themes:

- text, including the grey hints and help under the controls, links,
  warnings and errors, stands out from what's behind it by at least
  4.5 to 1, WCAG's minimum for text;
- the edges of buttons, tick boxes and text boxes, and the focus ring,
  stand out by at least 3 to 1, so each control can be told apart from
  the window behind it.

A test measures every one of those colour pairs in both themes, so a
change that makes text too faint fails before it reaches you.

## High contrast {#high-contrast}

**Theme › High contrast** goes beyond AA, for low vision or bright rooms:

- white text and yellow highlights on black; every text colour (text,
  hints, links, warnings, errors, the tab you're on and the main buttons)
  stands out by at least 7 to 1, WCAG's AAA level for text;
- every button, tick box and text box has a 2-pixel light grey edge,
  yellow under the pointer;
- the keyboard focus ring is 3 pixels wide, in yellow.

A test measures those pairs too. The Editor's lanes and mixer stay as in
Dark.

![The Editor in High contrast, with the keyboard focus on Play](images/high-contrast.png)
