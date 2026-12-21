# Contributing

Issues and pull requests are welcome. This file is the setup and the exact
commands; the [README](README.md) says what Nero does.

## Setup

| Path | What |
|---|---|
| `core/` | the Rust core: all placement logic, built to WebAssembly (`core/build.sh`); `core/js/nero.js` loads it in GNOME Shell |
| `keep-onscreen/` | standalone GNOME Shell extension (JS shell around the core's `fitToWorkArea`) |
| `nero-tiling/` | standalone GNOME Shell extension: tile layouts per monitor (`logic.js` + the core) |
| `nero-layout/` | GNOME Shell extension: saves and restores window positions, window standby, the window API on D-Bus |
| `nero-workspaces/` | GNOME Shell extension: workspaces per monitor |
| `cli/` | the `nero` command: `nero sysmon` and `nero taskbar` |
| `taskbar/` | the Argos-split extension that `nero taskbar setup` installs |
| `mcp/` | `nero-mcp`, an MCP server for the window API |
| `notes/` | Nero Notes, the notes and the board (Rust, egui) |
| `nero-notes/` | the eye extension, the user service and `install.sh` for Nero Notes |
| `kde/` | Nero for KDE Plasma: the KWin script, `nero-session`, `install.sh` and its tests |
| `packaging/` | `build-packages.sh` (the .deb and .rpm) and the licences of the built-in crates |
| `docs/` | the README pictures; their sources are in `docs/src` |
| `tests/` | GJS tests: Nero Tiling's logic, the loader, the Registry, Nero Notes' `run.js` |

Needs: `glib-compile-schemas`, `gjs`, `node` (syntax check only), `python3`
(`core/build.sh` uses it) and Rust with `rustup target add wasm32-unknown-unknown`. Placement logic goes in `core/src/` (with a test
in `core/tests/`); the JS files only wire GNOME Shell to it.

## Before you open a pull request

These are what CI runs (`.github/workflows/test.yml`); run the lines for the
parts you changed:

```sh
# each Rust crate: core, cli, mcp, notes, kde/session
(cd core && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked)
./core/build.sh
./tests/run.sh   # also checks the syntax of every .js file
lua5.4 tests/test-scroll-plugin.lua
glib-compile-schemas --strict --dry-run <extension>/schemas   # every extension with schemas
packaging/build-packages.sh   # needs dpkg-deb and rpmbuild
kde/tests/run.sh              # the KDE core against the wasm (CI runs it on Fedora)
```

## Conventions

- **GitHub Actions are pinned to a full commit SHA** with the version in a
  comment; Dependabot proposes updates.

## Issues and pull requests

Open an issue first for anything beyond a typo, saying what you want and why.
Work on a branch named `<issue number>-short-name`, and start the pull request
description with `Closes #<number>`. Wait for CI to be green; the maintainer
merges with a rebase (linear history).
