# Settings {#settings}

**Settings**, beside **Theme** at the top right, or **Cmd+,** (**Ctrl+,**
off a Mac), opens one window with two parts: **App**, for how TaperTools
looks and behaves for you, and **New projects**, for what a new project
starts with. Press **Escape** or the window's **×** to close it. Every
change is kept at once, in `settings.toml` in TaperTools' settings folder.

![The Settings window](images/settings-window.png)

## App {#app}

- **Text size** makes all of TaperTools' text and controls larger, from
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
support, and TaperTools remembers it. At large sizes some tabs need more
room than the window has: make the window bigger, scroll, or in the
Editor hide the panes you aren't using with its **Show** buttons.

## New projects {#new-projects}

What the **Render** tab's settings (format, bit depth, sample rate,
dither, folder and file names, where to save, and which extra files to
write) and the **Files** tab's **Recording** choice start with each time
TaperTools opens. The window lists them.

- **Use this project's settings** keeps the Render tab and Recording
  choice as they are now for every new project. **Save in** is kept; an
  **Output folder** picked for one show isn't.
- **TaperTools' own** puts back the values TaperTools comes with.

A project you [open](projects.md) keeps the settings it was saved with: a
change here never changes a saved project. A
[taper profile](profiles.md)'s folder and file names still win over the
names here when you pick it, as before.
