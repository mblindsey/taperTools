# Taper profiles {#profiles-tab}

A profile stores the details that stay the same from show to show, so you
type them once. Choose one on the [Show info](show-info.md#profile) tab,
and Render puts its details in the tags and info file. Make one profile per
rig if you have more than one setup.

Profiles are edited under **Edit profiles** on the Show info tab. Click a
profile's name to edit it, or **New** to start one. **Save profile** stores
it on this computer (nothing is uploaded). **Make default** picks the profile
used when you don't choose one, and **Delete** removes it.

## The fields {#the-fields}

- **Profile name**: just for you, for example "Schoeps rig".
- **Taper**: your name or handle, as it should appear in info files.
- **Email**: optional contact address.
- **Source**: your usual recording chain, for example
  `Schoeps CMC6/MK4 (ORTF, FOB) > Sound Devices MixPre-6`.
- **Lineage**: your usual transfer steps, for example
  `MixPre-6 > SD card > TaperTools (FLAC 8)`.
- **Transfer by**: who did the transfer, when it's not the taper.
- **Notes**: lines added to every info file made with this profile.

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

## Email for GnuDB CD lookups {#gnudb-email}

[CD lookups](cd-lookup.md) ask MusicBrainz first, which needs no account.
GnuDB, the successor to freedb, also knows many traded and self-released
CDs, but it only answers programs that send their user's own email address
with each lookup (its rule against abuse). Enter yours here to include
GnuDB; it is sent to GnuDB with CD lookups and nowhere else. Leave it empty
to use MusicBrainz only.
