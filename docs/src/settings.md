# Settings {#settings}

**Settings**, beside **Theme** at the top right, or **Cmd+,** (**Ctrl+,**
off a Mac), opens one window with two parts: **App**, for how TaperBench
looks and behaves for you, and **New projects**, for what a new project
starts with. Press **Escape** or the window's **×** to close it. Every
change is kept at once, in `settings.toml` in TaperBench's settings folder
(`~/Library/Application Support/TaperBench` on macOS,
`%APPDATA%\TaperBench` on Windows, `~/.config/TaperBench` on Linux).

TaperBench was called TaperTools up to version 0.1.21. The first time it
runs, it copies the old `TaperTools` settings folder to its new one, so your
profiles, settings and setlist sources come with you, and it picks up
archive.org keys saved in the keychain under the old name. The old folder
is left as it was.

![The Settings window](images/settings-window.png)

## App {#app}

- **Text size** makes all of TaperBench's text and controls larger, from
  100% to 200% (see [below](#text-size)).
- **Theme** is the same choice as the **Theme** menu: Match system, Light,
  Dark, High contrast, or one of the retro themes.
- **Reduce motion** turns off the short slide and fade when menus,
  sections and windows open and close.
- **Ask before rendering when the check finds something** shows the
  [pre-render check](render.md#pre-render-check)'s window when it found
  anything. Turn it off (or tick **Don't show this again** in that window)
  to render straight away; the findings still go to the log.

## Text size {#text-size}

Drag the **Text size** slider, or anywhere in the app press:

| Key | Does |
| --- | --- |
| Cmd + (Ctrl + off a Mac; also Cmd =) | Larger, by 10% |
| Cmd − (Ctrl − off a Mac) | Smaller, by 10% |
| Cmd 0 (Ctrl 0 off a Mac) | Back to 100% |

The size stays between 100% and 200%, the range WCAG 2.2 asks an app to
support, and TaperBench remembers it. At large sizes some tabs need more
room than the window has: make the window bigger, scroll, or in the
Editor hide the panes you aren't using with its **Show** buttons.

## New projects {#new-projects}

What the **Render** tab's settings (format, bit depth, sample rate,
dither, folder and file names, where to save, and which extra files to
write) and the **Files** tab's **Recording** choice start with each time
TaperBench opens. The window lists them.

- **Use this project's settings** keeps the Render tab and Recording
  choice as they are now for every new project. **Save in** is kept; an
  **Output folder** picked for one show isn't.
- **TaperBench's own** puts back the values TaperBench comes with.

A project you [open](projects.md) keeps the settings it was saved with: a
change here never changes a saved project. A
[taper profile](profiles.md)'s folder and file names still win over the
names here when you pick it, as before.
