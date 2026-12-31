<p align="center">
  <img src="docs/banner.png" width="860" alt="Nero, a window manager for GNOME: Wayland, GNOME 49 to 50, Rust core">
</p>

<h3 align="center">Your GNOME desktop is broken. You just got used to it.</h3>

<p align="center">
  <a href="https://github.com/LudaLunizz/Nero/releases/latest"><img src="https://img.shields.io/github/v/release/LudaLunizz/Nero?color=ff8a3d&label=release" alt="Latest release"></a>
  <a href="https://github.com/LudaLunizz/Nero/actions/workflows/test.yml"><img src="https://github.com/LudaLunizz/Nero/actions/workflows/test.yml/badge.svg" alt="Tests"></a>
  <img src="https://img.shields.io/badge/GNOME-49%E2%80%9350-6ea8fe" alt="GNOME 49 to 50">
  <img src="https://img.shields.io/badge/core-Rust%20%E2%86%92%20wasm-ff8a3d" alt="Rust core, built to WebAssembly">
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT-5fd08a" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#whats-new-in-0248"><b>What's new</b></a> ·
  <a href="#whats-in-the-box"><b>What's in the box</b></a> ·
  <a href="#the-rust-thing"><b>The Rust thing</b></a> ·
  <a href="#get-started"><b>Get started</b></a> ·
  <a href="#nero-on-kde-plasma"><b>KDE Plasma</b></a> ·
  <a href="#settings"><b>Settings</b></a> ·
  <a href="#license"><b>License</b></a>
</p>

<p align="center">
  <picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/LudaLunizz/Nero/main/docs/tiling-dark.gif"><source media="(prefers-color-scheme: light)" srcset="https://raw.githubusercontent.com/LudaLunizz/Nero/main/docs/tiling-light.gif"><img src="https://raw.githubusercontent.com/LudaLunizz/Nero/main/docs/tiling-dark.gif" width="860" alt="Nero Tiling on GNOME: Calculator, Characters and Clocks are Ctrl+dragged one by one into the three columns of a layout; each drop shows the tile it will fill, and the other windows stay where they are"></picture>
</p>

Windows open half off-screen. You tile something and the rest of your layout
explodes. You reboot and spend two minutes dragging everything back where it was.
Your second monitor doesn't get its own workspaces. Your third monitor is basically
a suggestion.

Nero fixes all of that. Six standalone pieces, use whichever ones annoy you the
most — or use them all and wonder why GNOME didn't ship this way.

Wayland. GNOME 49–50. Multi-monitor. Rust core compiled to WebAssembly, running
inside the shell with zero latency. MIT licensed.

---

## What's new in 0.2.48

**Browser tabs drag across every screen** (#239, PR #240) **and board copy fixes**
(#241, PR #242).

- Tiling: a tab dragged out of a browser stays under the pointer over every
  screen and panel edge. Only Ctrl still shuts the top edge. An ordinary window
  drag snaps at the edges as before.
- Workspaces: a parked workspace gets its screen edges when it becomes active
  (Mutter could crash with a tab in the hand).
- Layout: a window you drag during a restore stays where you put it.
- Board: selecting the same text again copies it again, and copied text now
  pastes into Wayland apps such as Brave.
- kde/session, mcp and notes: zbus 6.9.0 (RUSTSEC-2026-0724).

[Release notes 0.2.48](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.48) · [Older releases](https://github.com/LudaLunizz/Nero/releases)

---

## What's in the box

<p align="center">
  <img src="docs/parts.png" width="860" alt="The five parts of Nero (keep-onscreen, nero-tiling, nero-layout, nero-workspaces, taskbar) on one Rust core">
</p>

### 1. keep-onscreen

<p align="center">
  <img src="docs/keep-onscreen.png" width="860" alt="Before: a new window sticks out past the edge of the monitor. With keep-onscreen: it is shrunk and moved to fit">
</p>

Every new window fits its monitor. Period. No more half-visible dialogs, no more
windows spawning on the wrong edge of a portrait screen. It measures once on the
first frame, nudges if needed, and never touches the window again.

Also lets you pin password prompts to one specific monitor and kill that annoying
dark overlay GNOME puts on every screen while a prompt is open. This works for GNOME's
own prompts. If another polkit agent (hyprpolkitagent, say) takes over the
administrator prompt at login, that prompt is a normal window and the setting does not
move it.

### 2. nero-tiling

<p align="center">
  <img src="docs/tiling.png" width="860" alt="Nero Tiling: exact placement, fluid drag preview, fill free space, Ctrl-linked resize, keep in work area, layout editor keys">
</p>

Tile layouts per monitor, written for Nero from scratch (it replaces the old
Tiling Shell patch, so all of Nero is MIT now). Tiling that behaves like you
thought it already did:

- **Drop a window, get that tile.** Ctrl + drag. Not a rearrangement. Not a
  suggestion. That tile. Add Alt to cover several tiles.
- **No kidnapping.** Your other windows stay where they are. A new window goes
  into the first free tile (auto-tiling, can be switched off).
- **Snap assistant and edges** — drag to the middle of the top band (10 px) for
  any tile of any layout, to a screen edge for the tile there, to the very top
  to fill the screen (on the main screen: the sides of the top band). Going up
  off a screen into the one above, only the layout bar stops a drag, so you can
  drop it there; pull back and push again to go through, beside the bar it goes
  straight on. Hold Ctrl and the whole top is shut: the window stays on the top
  row, where dropping it fills the screen (coming down onto a screen it stops
  once). Side edges never stop a drag. A browser tab (tested with Brave) crosses
  every edge without stopping, the layout bar and the panels too; only Ctrl still
  shuts the top for it. A maximized window dragged by its title bar gets all of this
  too, also on another screen. The layout pictures are the same size on every
  screen, upright or turned.
- **Fluid drag preview** — a rounded shape that morphs to the largest open space
  around your pointer. Other windows are obstacles, not victims, and they set
  the columns: under a full-width window you get full width. Portrait screens
  only ever split into rows.
- **Fill free space** — Super + right-click and the window grows until it hits
  something. Left, right, up, down. Done.
- **Ctrl-linked resize** — grab an edge while holding Ctrl and every window
  touching that edge moves with it. The whole row breathes together.
- **Layout editor per screen** — Tab switches monitors. Finally. Esc closes the
  editor and drops the edits. Layouts live in the tray icon.
- **Layouts per screen** — in Edit Layouts, the screen numbers under a layout
  pick where it is offered: tall layouts on the vertical screens, wide ones on
  the horizontal ones. The tray, the snap assistant and the window menu show
  each screen only its own.
- **Keys and menus** — Super + arrows moves to the next tile (past the last one,
  the next screen); Super + R puts a screen's windows back into its layout. The
  taskbar right-click menu moves an app to another screen, or keeps it there.
- **Games keep the pointer** — while a game started by Steam has focus, the
  borders its screen shares with other screens stop the pointer, so scrolling
  the map at the screen edge works. Alt-Tab out, or open the Overview, and the
  screens are seamless again. This one has no switch.

Every feature has a switch in its settings window (tray icon gear), plus a Help
page with every mouse and keyboard action. On first start it imports your
layouts from Tiling Shell's settings, if you had those. Don't run both at once.

### 3. nero-layout

<p align="center">
  <img src="docs/layout.png" width="860" alt="The windows on two monitors before a log out, the saved layout.json, and the same windows back in place after the next login">
</p>

Remembers where every window is. Puts them back after login — same monitor, same
spot, same workspace, same stacking order. If an app isn't running yet, it starts
it for you after 15 seconds. A window you drag in the meantime stays where
you put it.

Shut down at 2 AM with 14 windows across 3 monitors? Log back in and they're all
exactly where you left them. That's it. That's the feature.

**Window standby** (off by default; switch it on in nero-layout's settings): the
window menu (right-click the title bar, or Alt+Space) gets *Standby*. The window
then shows a dimmed still picture of itself with a *Standby* badge, and GNOME
stops asking the app to draw it, so a busy chat client or browser window stops
using CPU and GPU on drawing. The app keeps running: sound, calls and downloads
go on. It wakes when you focus it (click it, Alt+Tab, the dock), or, if you pick
that in the settings, only with *Wake from standby* in its window menu. Wayland
windows only: an X11 app draws without asking GNOME, so it has no *Standby* item.

It also puts a small **window API** on the session bus
(`io.github.LudaLunizz.Nero.Windows`): list the windows and monitors, place a
window on a spot of a monitor, focus, maximize, minimize or close it, or put it
in standby and wake it (`Act` with `standby` / `wake`, only while the setting is
on). The
[`nero-mcp`](mcp/README.md) helper puts that API in front of an AI client as an
MCP server (stdio, no network port; closing windows only with `--allow-close`):

```sh
cd mcp && cargo build --release --locked
claude mcp add nero -- "$PWD/target/release/nero-mcp"
```

### 4. nero-workspaces

<p align="center">
  <img src="docs/workspaces.png" width="860" alt="Three monitors: scrolling on the middle one switches it from workspace 2 to 3, the other two stay where they are">
</p>

Every monitor gets its own workspaces. Scroll on a panel — only that monitor
switches. Keyboard shortcut — only the focused monitor switches. Click a window on
a hidden workspace — only its monitor flips.

Three-finger swipe on a touchpad switches just the monitor under your hand. There's
even a scroll speed setting because GNOME still doesn't have one. The scroll speed is
a plugin that stays after Workspaces is turned off or removed: set it back to 100 %
first.

Dash to Panel's window peek (the pointer resting on a preview) works for the
windows on screen. A window on a hidden workspace still shows in its preview but
gets no peek: peeking it flipped workspaces under you and left other windows
see-through.

Your monitors are independent. They should act like it.

### 5. taskbar

<p align="center">
  <img src="docs/taskbar.png" width="860" alt="The taskbar: app grid, one icon per app, the nero sysmon readings, clock; set up with nero taskbar setup">
</p>

A proper taskbar: Dash to Panel at the bottom of every monitor, one icon per app
with window previews, and a built-in system monitor showing CPU, GPU, RAM and
network — all updating every second from a Rust binary.

The Argos buttons can live on a different monitor than your main panel if you want
your status info out of the way. Changed your mind? `nero taskbar undo` puts back
everything setup touched.

### 6. nero-notes

Sticky notes that stay where you put them: each note is a small borderless window
with its own colour, size and spot, on one workspace or all of them, on top if you
want. Ctrl+click puts notes in a group, Ctrl+drag moves the whole group. The text
is saved while you type and encrypted on disk with a key in your GNOME keyring.
Ctrl+Z steps back and Ctrl+Shift+Z (or Ctrl+Y) forward through the last 100 changes
to a note's text and colour; each paste, cut and typed word is a step of its own.
Hold Alt and turn the mouse wheel over a note to make every note more or less
see-through (the same setting as the opacity slider; the notes follow it at once).

An **eye** in the top bar, next to the clock: click it to show every note, or hide
them all (the board stays open); it opens only once a note is really open (not on
the click itself), is crossed out once none is, stays as it is when there is
nothing to show, and is dimmed while the service is stopped; hover it and it says
*Notes by Nero*. Right-click it for a *Notes* and a *Board* switch (show or hide just
that one), *New note*, *Start / Stop / Restart the notes service* and *Settings*. The notes run as the `nero-notes.service` user
service, so they come back after every login.

With Dash to Panel the eye sits in the panel's center box, on the screen you pick in
*Settings* (a connector such as `DP-1`; empty = the primary panel). Dash to Panel
lays out only its own elements, so for *clock | eye | system menu* put the center
box between the date menu and the system menu in its *Position* settings.

**The board** (off until you switch it on in *Settings*): one window with an endless
canvas for pictures, links and text. Click an empty spot to paste what is on the
clipboard right there (a second click with the same clipboard adds nothing), or press
Ctrl+V or drop a file to put it on the board
(a picture becomes a picture, an address a link, anything else a text card);
double-click the background for a new text card. Drag the background or turn the
wheel to move around, Ctrl + wheel to zoom, drag a card by its bar, resize it at its
corner. Text you select in a card is on the clipboard at once, as in a terminal.
Ctrl+Z and Ctrl+Shift+Z (or Ctrl+Y) undo and redo the last 100 changes to the cards
of the column under the mouse: each paste, drop, move or removal is one step (while
you type in a card they undo its text). A removed card's picture or file is kept until
no step needs it; the steps last while the board is open.
Shift + drag on the background draws a square: what it touches is outlined and copied,
its pictures as one picture laid out as on the board, or else the text of its cards
(Ctrl+C copies it again). Right-click for a menu: *Cut*, *Copy*, *Paste*, *Select all*
in a text card, *Copy picture* on a picture, *Copy link* on a link, *Paste here* and
*New text card* on the background. It stays open when the eye hides the notes; its own *Board* switch in the
eye's menu (or its — button) hides it. *Settings* picks its screen (connector, e.g. `DP-3`) and
workspace (0 = the last one; with Nero Workspaces the last one of that screen); it
opens maximized there, keeps out of the taskbar, and you can still move it by its top
bar. Saved and encrypted like the notes (`board.json`, pictures in `board/`): what
you add is saved at once, what you type or move a moment after you stop (not while
the mouse button is down or the wheel turns, so moving around stays smooth; at most
5 s later).

*Columns*: the list at the top right splits the board into 1 to 6 parts of the same
size, side by side or *Stacked* (rows). Each part has its own bar and shows its own
topic (or the main board) with its own scroll and zoom; the wheel scrolls the part
under the mouse, and a paste or drop goes into it. A part you add starts empty, on a
topic of its own (*Column 2*, … — *✏ Rename…* in the topic list names it), so what you
put there is saved and finished into a PDF apart; one that is still empty is removed
with its part. A narrow part folds its buttons into a *…* menu.

*Groups*: Ctrl+click cards (anywhere on them) to put them in a group, as with the
notes; each group has its own colour around its cards. The Ctrl+clicks you make while
holding Ctrl are one group: let go and Ctrl+click again for the next one. To add to a
group later, click one of its cards first (its line gets thicker), then Ctrl+click.
Ctrl+click a card in a group to take it out. Ctrl + drag a card's bar moves its whole
group; a plain drag moves the card alone. *By date* and *Finish: PDF* keep a group
together where its first card falls by date, its cards by date: side by side on the
board, in the PDF as one block with a bar in its colour.

*✏ Draw* opens the drawing panel at the left: click a shape (rounded box, pill, box,
outline, ellipse) to add it, write in it right away (double-click to write again),
drag it to move it and its corner to resize it. Pick a colour (or any colour), one of
the fonts installed on the system and a text size: they go to the next shape and to
the shape you clicked last. Delete or its × removes a shape. A new shape goes under
the one clicked last, as a flow goes. *By date* leaves the shapes where they are, and
*Finish: PDF* puts them in as one picture, as drawn.

*Topics*: the list at the top left keeps named boards apart (*+ New topic…*), each in
its own folder (`topics/<name>/`). Files dropped or pasted are copied in (up to
200 MB; bigger ones become a link). Every card shows the date it was made, which you
can click to correct: for a text, the date on a header line at its top (`Date:`,
`Sent:`, `Verzonden:` … as an e-mail has; set your own labels with
`"date_headers": ["…"]` in settings.json), never a date the text only mentions; for a
file, its own metadata (photo EXIF, PDF creation date), else its file times; else the
moment you pasted it. *By date* lays the board out in date order and back to your own
layout; the arrow next to it switches between rows (➡) and one column top to bottom
(⬇). *Finish: PDF* writes everything by date to `~/Documents/Nero topics/<name>
<date>/`: an HTML page with the pictures and file copies next to it, and the PDF made
from it with `mkpdf` when that is installed (otherwise print the HTML to PDF).

```sh
nero-notes/install.sh             # nero-notes, its user service, the eye extension
nero-notes import-planner         # once: take over the notes of Planner 0.21 and older
```

---

## The Rust thing

<p align="center">
  <img src="docs/architecture.png" width="860" alt="How it works: GNOME Shell sends an event, the extension JS asks the Rust core where the window goes, and moves it there">
</p>

The placement logic, the workspace state machine, the layout engine, the tiling
geometry — it's all Rust, compiled to WebAssembly. GNOME Shell only lets JavaScript
touch windows, so the extensions are thin JS wrappers that ask the core where things
go and carry out what comes back.

The GNOME extensions need no daemon: the core runs in the shell and needs no D-Bus
(only nero-layout's optional window API uses it). Nero Notes runs as its own user
service, and on KDE nero-session does. Synchronous, in-process, and a Rust panic becomes a JS
exception instead of crashing your desktop. If the core is missing or broken, the
extensions fall back to what GNOME does on its own: a password
prompt still opens, a drag still drops.

The goal: every decision in Rust, JS only as the GNOME glue.

---

## Get started

**Quickest:** grab a zip from the [latest release](https://github.com/LudaLunizz/Nero/releases/latest)
(check it against `SHA256SUMS.txt`) and install it as a whole:

```sh
gnome-extensions install --force nero-layout@LudaLunizz.v0.2.48.shell-extension.zip
# log out, log back in, then:
gnome-extensions enable nero-layout@LudaLunizz
```

The `nero` command is not zipped: build it from source as below.

**As a package:** each release since 0.2.11 also has a `.deb` and an
`.rpm` (check them against `SHA256SUMS-packages.txt`). One package holds the `nero`
command and keep-onscreen, nero-tiling, nero-layout and nero-workspaces, installed for every
user in `/usr/share/gnome-shell/extensions`. It needs GNOME Shell 49 or newer
(Ubuntu 25.10, Fedora 43, or newer).

```sh
sudo apt install ./nero_*_amd64.deb      # Debian, Ubuntu, Mint, Pop!_OS
sudo dnf install ./nero-*.x86_64.rpm     # Fedora (zypper install on openSUSE)
# log out, log back in, then enable the parts you want:
gnome-extensions enable nero-layout@LudaLunizz
```

The taskbar extension stays out of the package, because `nero taskbar setup`
puts it in for you. A copy in
`~/.local/share/gnome-shell/extensions` (from a zip or from source) wins over the
packaged one. To build the packages yourself, run `packaging/build-packages.sh`
(needs `dpkg-deb` and/or `rpmbuild`). There's no Flatpak: GNOME Shell only loads
extensions from those two folders, and a Flatpak can't put files there.

**From source:** you need `python3` (`core/build.sh` uses it) and Rust (edition 2024)
with the WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
```

Then pick your parts:

<details>
<summary><b>keep-onscreen</b></summary>

```sh
./core/build.sh
mkdir -p ~/.local/share/gnome-shell/extensions
cp -r keep-onscreen/nero-keep-onscreen@LudaLunizz ~/.local/share/gnome-shell/extensions/
glib-compile-schemas ~/.local/share/gnome-shell/extensions/nero-keep-onscreen@LudaLunizz/schemas
# log out, log back in, then:
gnome-extensions enable nero-keep-onscreen@LudaLunizz
```

</details>

<details>
<summary><b>nero-tiling</b></summary>

```sh
./core/build.sh
./tests/run.sh                            # logic tests (needs gjs)
mkdir -p ~/.local/share/gnome-shell/extensions
cp -r nero-tiling/nero-tiling@LudaLunizz ~/.local/share/gnome-shell/extensions/
glib-compile-schemas ~/.local/share/gnome-shell/extensions/nero-tiling@LudaLunizz/schemas
# log out, log back in, then (switch Tiling Shell off first if you have it):
gnome-extensions enable nero-tiling@LudaLunizz
```

</details>

<details>
<summary><b>nero-layout</b></summary>

```sh
./core/build.sh
mkdir -p ~/.local/share/gnome-shell/extensions
cp -r nero-layout/nero-layout@LudaLunizz ~/.local/share/gnome-shell/extensions/
glib-compile-schemas ~/.local/share/gnome-shell/extensions/nero-layout@LudaLunizz/schemas
# log out, log back in, then:
gnome-extensions enable nero-layout@LudaLunizz
```

Layout saves to `~/.local/state/nero/layout.json` every minute. Set `restore-now`
to `true` to restore without logging out.

</details>

<details>
<summary><b>nero-workspaces</b></summary>

```sh
./core/build.sh
mkdir -p ~/.local/share/gnome-shell/extensions
cp -r nero-workspaces/nero-workspaces@LudaLunizz ~/.local/share/gnome-shell/extensions/
glib-compile-schemas ~/.local/share/gnome-shell/extensions/nero-workspaces@LudaLunizz/schemas
# log out, log back in, then:
gnome-extensions enable nero-workspaces@LudaLunizz
```

</details>

<details>
<summary><b>taskbar</b></summary>

Install [Dash to Panel](https://extensions.gnome.org/extension/1160/dash-to-panel/)
and [Argos](https://extensions.gnome.org/extension/1176/argos/) from
extensions.gnome.org first, then:

```sh
cargo install --path cli --locked
nero taskbar setup                        # taskbar at the bottom + system monitor
nero taskbar setup --monitor DP-1         # same, Argos buttons on DP-1
nero taskbar undo                         # put back what setup changed (settings, dock, script)
```

</details>

---

## Nero on KDE Plasma

Plasma 6.8 or newer, Wayland. The same Nero as a KWin script, in `kde/`. KWin's
JavaScript engine has no WebAssembly, so there the core is plain JavaScript,
checked against the Rust core function by function (`kde/tests/run.sh`). From a
clone, with cargo and kpackagetool6:

```sh
kde/install.sh            # the KWin script and nero-session; an update runs after the next login
nero-notes/install.sh     # optional: the notes, with a tray icon
kde/install.sh --remove   # switch off and remove
```

| On GNOME | On KDE Plasma |
|---|---|
| keep-onscreen | the same, password prompts to a chosen screen too |
| top edge shut with Ctrl | tap Meta+Ctrl+Space while dragging (a KWin script cannot see Ctrl) |
| nero-layout | the same: saved every minute, put back at login, missing apps started; `nero-session save` and `nero-session restore` |
| window API, nero-mcp | the same D-Bus API, served by nero-session |
| nero-workspaces | KDE's own per-monitor desktops, turned on by the installer (4, with the switch OSD) |
| nero-tiling | KWin's tiles (Meta+T edits, Shift+drag drops into one) plus Nero's auto-tiling, Meta+F fills the free space, Meta+Shift+T retiles a screen |
| nero-notes eye | a tray icon |
| taskbar | Plasma's own panel |

Not on KDE yet: the fluid drag preview, spanning tiles, the snap assistant,
Super+arrow tile moves and window standby. Settings are in System Settings >
Window Management > KWin Scripts > Nero; turn Nero off and on to apply them.

---

## Testing without logging out

Try changes in a nested shell so you don't have to relog every time:

```sh
dbus-run-session -- gnome-shell --devkit --wayland
```

Use a separate dconf profile so your real settings stay clean.

---

## Settings

keep-onscreen, nero-tiling, nero-layout, nero-workspaces and nero-notes have a settings window: open it
from the Extensions app (nero-tiling also from its tray icon gear, nero-notes from
the eye's right-click menu: the eye on or off, the screen of the eye, note opacity, show/hide, the service
and starting at login). nero-layout's has only window standby; its layout
keys are gsettings only.

Every extension has gsettings keys for fine-tuning. The detailed reference for each
one — password prompt placement, layout timing, workspace count, scroll cooldown,
touchpad speed, skip lists — is in the source under each extension's schemas.

---

## License

Copyright © 2026 LudaLunizz.

MIT for everything — the Rust core, keep-onscreen, nero-tiling, nero-layout,
nero-workspaces, the CLI and the taskbar setup. The one outside piece,
`notes/vendor/arboard` (arboard 3.7.0 with a one-line fix), keeps its own
MIT / Apache-2.0 licence files.

Contact: hello@ludalunizz.com.
