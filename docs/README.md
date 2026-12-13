# TaperBench guide (sources)

This folder is the user guide, written with [mdBook](https://rust-lang.github.io/mdBook/).
Pages are in `src/`, and the table of contents is `src/SUMMARY.md`.

To preview it locally:

```sh
cargo install mdbook   # once
mdbook serve docs --open
```

Pushes to `main` publish it to <https://mblindsey.github.io/taperbench/>
(see `.github/workflows/docs.yml`). The app's tooltips link here: see
[src/contributing.md](src/contributing.md) for how the two fit together.

`theme/head.hbs` adds link-preview tags (Open Graph and Twitter cards) to
every page, using `src/images/social-preview.png`; see
[src/contributing.md](src/contributing.md#screenshots) for how to remake it.
