# Notes for sw8shop

Reads and edits the Markdown notes in a project's `notes` folder, and shows their images, videos, audio files and PDFs.

It is an official addon of [sw8shop](https://github.com/sw8shop/sw8shop), which runs a team of AI agents in a project folder, and it belongs to that project.
[Its page in the docs](https://sw8shop.com/docs/addons/notes/) says how to use it.

## Build and test

You need a Mac with Apple silicon or Windows on x64, and Rust.

```sh
cargo build
cargo test
```

The page has no automatic test.

To make the package that sw8shop installs, clone sw8shop with `--recurse-submodules`. This repository is its submodule
`addons/notes`, and "Build from source" in the README there says how to pack one addon.

[`package/`](package/) holds the manifest and the page, [`src/`](src/) the program.

## Licence

[MITNC-1.0](LICENSE), also called MIT + NO CLAUDE
