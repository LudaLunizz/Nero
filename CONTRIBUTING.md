# Contributing

Issues and pull requests are welcome. This file is the setup and the exact
commands; the [README](README.md) says what Nero does.

## Setup

| Path | What |
|---|---|
| `core/` | the Rust core: all placement logic, built to WebAssembly (`core/build.sh`); `core/js/nero.js` loads it in GNOME Shell |
| `keep-onscreen/` | standalone GNOME Shell extension (JS shell around the core's `fitToWorkArea`) |
| `nero-tiling/` | standalone GNOME Shell extension: tile layouts per monitor (`logic.js` + the core) |
| `tests/` | GJS tests: Nero Tiling's logic, the loader, the Registry |

Needs: `glib-compile-schemas`, `gjs`, `node` (syntax check only) and Rust
with `rustup target add wasm32-unknown-unknown`. Placement logic goes in `core/src/` (with a test
in `core/tests/`); the JS files only wire GNOME Shell to it.

## Before you open a pull request

These are what CI runs (`.github/workflows/`):

```sh
(cd core && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked)
./core/build.sh
./tests/run.sh
node --check keep-onscreen/nero-keep-onscreen@LudaLunizz/extension.js
```

## Conventions

- **GitHub Actions are pinned to a full commit SHA** with the version in a
  comment; Dependabot proposes updates.

## Issues and pull requests

Open an issue first for anything beyond a typo, saying what you want and why.
Work on a branch named `<issue number>-short-name`, and start the pull request
description with `Closes #<number>`. Wait for CI to be green; the maintainer
merges with a rebase (linear history).
