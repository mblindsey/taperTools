# Right-click menus {#right-click-menus}

*Video: [T14. Right-click menus](videos.md#t14-right-click)*

TaperBench can add a menu to your file manager, so the everyday checks work
straight from a folder window: right-click a show's folder, choose
**Verify checksums**, and TaperBench opens with the results. Nothing is added
until you ask for it.

![Tools › Right-click menus, with the menu's items and the Add right-click menus button](images/tools-right-click-menus.png)

## What's in the menu {#menu-items}

| Item | Shows on | What it does |
| --- | --- | --- |
| **Open in TaperBench** | audio files, folders | Adds the files (or the audio files in the folders) to the [Files](files.md) tab |
| **Show lengths and problems** | audio files, folders | Lengths, [SBEs](glossary.md#sbe) and other problems, like `shntool len` |
| **Test audio files** | audio files, folders | Decodes every file in full and checks the MD5 stored in it ([more](verify.md)) |
| **Verify checksums** | `.md5`, `.ffp`, `.st5`, `.sfv` files, folders | Checks every file the checksum files list. On a folder, every checksum file in it. The results show in [Tools › Checksums and checks](verify.md#verify-checksum-files), a line for each file |
| **Encode to FLAC (with .ffp)** | audio files, folders | Writes a FLAC copy next to each file that isn't FLAC already, and an `.ffp` per folder. Existing files are never replaced |
| **Make .ffp and .md5** | audio files, folders | Writes `FOLDER.ffp` (FLAC files only) and `FOLDER.md5` in each folder, replacing ones of the same name |
| **Import from disc** | folders, discs | Opens [Import from disc](import.md) with the disc or folder chosen, ready to copy its shows (it doesn't start copying until you click Import) |

Each item opens a TaperBench window, adds the files to the Files tab and
runs the job; the results appear in the log at the bottom, with problems in
red. Choosing many files at once gives one window and one job. Folders are
read one level deep (the files directly inside them), like dropping a folder
on the window.

## Adding the menus {#adding-the-menus}

Open **Tools › Right-click menus** and click **Add right-click menus**. The
line beside the button then says they are installed, and which copy of
TaperBench they start. Only your own user account changes; no administrator
password is needed.

If you move TaperBench to another folder (for example from Downloads to
Applications), open it from the new place and click **Reinstall**: the menus
point at the copy that added them.

From the command line, `taper integrate install` does the same, starting the
desktop app found next to `taper` (or `TaperBench.app` in Applications on a
Mac); name another with `--app PATH`. `taper integrate status` lists the
items and says whether they are installed.

### Where to find them {#where-to-find-them}

- **macOS**: right-click (or Control-click) in Finder, then **Quick
  Actions** (or **Services** on older systems), then **TaperBench - ...**.
  The first time, macOS may ask whether Finder may run the Quick Action.
  They can be switched on and off in **System Settings › Privacy & Security
  › Extensions › Finder** (Quick Actions are stored in your
  `Library/Services` folder).
- **Windows**: right-click, then **TaperBench**. On Windows 11 the item is
  under **Show more options** (or Shift+right-click), where Windows puts all
  programs' classic menu items.
- **Linux**:
  - GNOME Files (Nautilus) and Caja: right-click, then **Scripts ›
    TaperBench**.
  - Nemo (Cinnamon): the items appear in the right-click menu as
    **TaperBench: ...**.
  - Dolphin (KDE): right-click, then **TaperBench**.
  - Other file managers, such as Thunar, can run the same commands as a
    custom action: `taperbench --action ID -- %F`, where ID is `open`,
    `len`, `test`, `verify`, `flac`, `checksums` or `import`.

## Removing the menus {#removing-the-menus}

Click **Remove** in **Tools › Right-click menus**, or run
`taper integrate uninstall`. Everything TaperBench added is taken out again:

| System | What is added, and removed again |
| --- | --- |
| macOS | `~/Library/Services/TaperBench - *.workflow` |
| Windows | Registry keys under `HKEY_CURRENT_USER\Software\Classes`: the TaperBench verb on audio files, checksum files, folders and drives, and the `TaperBench.*Menu` keys holding its items |
| Linux | `~/.local/share/nautilus/scripts/TaperBench`, `~/.config/caja/scripts/TaperBench`, `~/.local/share/nemo/actions/taperbench-*.nemo_action`, `~/.local/share/kio/servicemenus/taperbench-*.desktop` |
