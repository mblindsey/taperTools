# Taper profiles {#profiles-tab}

*Video: [G3. Make your taper profile](videos.md#g3-profile)*

A profile stores the details that stay the same from show to show, so you
type them once. Choose one on the [Show info](show-info.md#profile) tab,
and Render puts its details in the tags and info file. Make one profile per
rig if you have more than one setup.

Profiles are edited under **Edit profiles** on the Show info tab. Click a
profile's name to edit it, or **New** to start one. **Save profile** stores
it on this computer (nothing is uploaded). **Make default** picks the profile
used when you don't choose one, and the trash can deletes it, after asking.

## The fields {#the-fields}

- **Profile name**: just for you, for example "Schoeps rig".
- **Taper**: your name or handle, as it should appear in info files.
- **Email (optional)**: a contact address, shown after your name in info
  files. Leave it empty to show your name only, as the Live Music Archive's
  taper field expects.
- **Source**: your usual recording chain, for example
  `Schoeps CMC6/MK4 (ORTF, FOB) > Sound Devices MixPre-6`.
- **Lineage**: your usual transfer steps, for example
  `MixPre-6 > SD card > TaperBench (FLAC 8)`.
- **Transfer by**: who did the transfer, when it's not the taper.
- **Notes**: lines added to every info file made with this profile.
- **Extra lines**: lines under every info file's header,
  such as a team name, or `Key: value` lines. A show's own extra lines
  follow them.

## Info file style {#info-style}

A profile also keeps how you like your info file laid out: the labels, how
tracks and times are written, and what's added at the end. Set them on Show
info under [Info file style](show-info.md#style) and press **Save as the
profile's style**. Choosing the profile for a show brings its style.

## File and folder names {#naming}

A profile can keep how your shows are named too: the
[folder and file name patterns](render.md#file-names), set numbers, title
case, two-digit years and the [Name extra](show-info.md#name-extra)'s
separators. Set them on the Render tab and press **Save as the profile's
names**; choosing the profile for a show brings them.

The default profile's info file style and names are in use when
TaperBench starts, as if you had chosen it. Choosing a profile in
[Info file for a finished folder](info-file.md#profile) on the Tools tab
brings them too. A [project](projects.md) you open keeps its own.

## Folder tags {#folder-tags}

Short words added to show folder names when the command-line
`taper name` command names a show, separated by commas. For example
`aud,schoeps` gives folders like `gd1977-05-08.aud.schoeps.flac16`.

## setlist.fm API key {#setlistfm-key}

setlist.fm lets programs look up set lists with a free personal key. To get
one, sign in at [setlist.fm](https://www.setlist.fm), go to
[api.setlist.fm](https://api.setlist.fm) and apply for a key (it's free and
quick for personal use). Paste it here and save. It's stored only on this
computer, and is used only to look up set lists for your info files.

## phish.net API key {#phishnet-key}

phish.net's set lists, with their detailed show notes, need a free personal
key too. Sign in at [phish.net](https://phish.net), then request a key at
[api.phish.net/keys](https://api.phish.net/keys). Paste it here and save. Like
the setlist.fm key, it stays on this computer. phish.net asks that its data
is credited, which the info file does with a "Setlist from phish.net" line.
