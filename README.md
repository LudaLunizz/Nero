<p align="center">
  <img src="docs/banner.png" width="860" alt="Nero, a window manager for GNOME: Wayland, GNOME 46 to 50, Rust core">
</p>

<h3 align="center">Your GNOME desktop is broken. You just got used to it.</h3>

<p align="center">
  <a href="https://github.com/LudaLunizz/Nero/releases/latest"><img src="https://img.shields.io/github/v/release/LudaLunizz/Nero?color=ff8a3d&label=release" alt="Latest release"></a>
  <a href="https://github.com/LudaLunizz/Nero/actions/workflows/test.yml"><img src="https://github.com/LudaLunizz/Nero/actions/workflows/test.yml/badge.svg" alt="Tests"></a>
  <img src="https://img.shields.io/badge/GNOME-46%E2%80%9350-6ea8fe" alt="GNOME 46 to 50">
  <img src="https://img.shields.io/badge/core-Rust%20%E2%86%92%20wasm-ff8a3d" alt="Rust core, built to WebAssembly">
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT-5fd08a" alt="MIT license"></a>
</p>

<p align="center">
  <a href="#whats-new-in-0234"><b>What's new</b></a> ·
  <a href="#whats-in-the-box"><b>What's in the box</b></a> ·
  <a href="#the-rust-thing"><b>The Rust thing</b></a> ·
  <a href="#get-started"><b>Get started</b></a> ·
  <a href="#settings"><b>Settings</b></a> ·
  <a href="#license"><b>License</b></a>
</p>

Windows open half off-screen. You tile something and the rest of your layout
explodes. You reboot and spend two minutes dragging everything back where it was.
Your second monitor doesn't get its own workspaces. Your third monitor is basically
a suggestion.

Nero fixes all of that. Six standalone pieces, use whichever ones annoy you the
most — or use them all and wonder why GNOME didn't ship this way.

Wayland. GNOME 46–50. Multi-monitor. Rust core compiled to WebAssembly, running
inside the shell with zero daemons and zero latency. MIT licensed.

---

## What's new in 0.2.34

**Window standby: put a window to sleep so it stops drawing** (#189, PR #190).

- Off by default: switch it on in nero-layout's settings (a new settings window).
- Then pick **Standby** in a window's menu (Alt+Space). The window shows a
  dimmed still picture and the app stops drawing (Wayland apps only); the app
  itself keeps running.
- It wakes when it gets the focus or you click it, or only with
  **Wake from standby** in the window menu if you set wake-up to manual.
- The window D-Bus API can do it too (`Act` with `standby` / `wake`).

[Release notes 0.2.34](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.34)

### In 0.2.33

**A full code review: fixes across tiling, notes and taskbar setup** (#186, PR #187).

- Tiling: new windows and drop targets keep the inner gap, tiles stay inside
  a work area with an odd size, and a crossing line's group no longer moves
  along when you drag a line.
- Notes: a board switch or item delete stops when the save fails (nothing is
  lost), the key check only counts real notes and boards, and the extension
  keeps your `date_headers` setting.
- `nero taskbar setup` / `undo`: the system monitor follows `XDG_CONFIG_HOME`,
  Dash to Panel works from distro packages, and setup again after an undo
  works.

[Release notes 0.2.33](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.33)

### In 0.2.32

**The notes board out of the way, and an eye that always answers** (#182 #183, PR #184).

- The board has no taskbar icon, opens maximized and goes on the last
  workspace by default (with Nero Workspaces: the last one of its screen).
- The eye's menu has a *Notes* and a *Board* switch; a click on the eye shows
  or hides both, and it is crossed out only when neither is open.
- The eye no longer gets stuck when the board is on another workspace, and a
  hidden board closes at once instead of after 2-3 s.

[Release notes 0.2.32](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.32)

### In 0.2.31

**The top-edge stop only with Ctrl, and lighter board files** (#178 #179, PR #180).

- A plain window drag crosses a screen's top edge without stopping. Hold Ctrl
  (also mid-drag) and it stops once on that screen's top row, above the
  layout; drop it there to fill the screen.
- Nero Notes encrypts and decrypts files in place: adding a board file needs
  about two times its size in memory instead of three, opening one about one
  time instead of two. Stored files keep the same format.

[Release notes 0.2.31](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.31)

### In 0.2.30

**A board in Nero Notes** (#175, PR #176).

- One window with an endless canvas for pictures, links, text and files, saved
  and encrypted like the notes. Paste with a click or Ctrl+V, drop files,
  double-click for a text card; drag to pan, Ctrl + wheel to zoom.
- Topics keep boards apart, every card carries a date, *By date* sorts them and
  *Finish: PDF* writes a topic out by date.
- Off by default: switch it on in the notes *Settings*, which also pick its
  screen and workspace. The eye shows and hides it with the notes.

[Release notes 0.2.30](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.30)

### In 0.2.29

**The notes eye shows the true state at the true time** (#172, PR #173).

- The eye opens only once a note is really on screen and shuts when the last
  one has gone; it no longer flips on the click and then puts itself right.
- When there is nothing to show, the eye stays as it is and says so.
- A quick second click no longer starts the notes twice.

[Release notes 0.2.29](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.29)

### In 0.2.28

**A window API, and an MCP server for it** (#169, PR #170).

- nero-layout puts a small window API on the session bus
  (`io.github.LudaLunizz.Nero.Windows`): list the windows and monitors, place a
  window on a spot of a monitor, focus, maximize, minimize or close it.
- [`nero-mcp`](mcp/README.md) puts that API in front of an AI client as an MCP
  server (stdio, no network port; closing windows only with `--allow-close`).
  Build it from source: `cd mcp && cargo build --release --locked`.

[Release notes 0.2.28](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.28)

### In 0.2.27

**Every drag stops once at a screen's top edge, and the top no longer lags** (#165 #166, PR #167).

- Drag any window (maximized or not, tiled or not) across the top edge of a
  screen, down onto it or up off it: it stops once on that screen's top row so
  you can drop it there to maximize. Pull back 10 px and push again to go
  through. Side edges never stop.
- Dragging near the top of a screen is smoother: each screen's layouts and
  snap assistant are worked out once per drag instead of on every tick.

[Release notes 0.2.27](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.27)

### In 0.2.26

**The notes eye tells you what it is** (#162, PR #163).

- Hover the eye in the top bar and it says *Notes by Nero* (below the eye, or
  above it when the panel is at the bottom of the screen).

[Release notes 0.2.26](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.26)

### In 0.2.25

**The notes follow opacity at once, Alt + wheel on a note, and a tidier eye** (#158 #159, PR #160).

- Open notes follow the opacity setting the moment it changes (they used to
  take a second or two).
- Hold Alt and turn the mouse wheel over a note: every note gets more or less
  see-through, also when that note is not the active window.
- The eye's icon changes the moment you click it; its right-click menu opens on
  GNOME 50; with the budsd extension it sits right next to the headphones
  button; and it is narrower in the top bar.

[Release notes 0.2.25](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.25)

### In 0.2.24

**Dropping a window in the top band on your main screen maximizes it, no more F11** (#155, PR #156).

- The band keeps its size, but a drop now maximizes the window on the screen
  under the pointer (taskbar and title bar stay), the same as on your other
  screens. It no longer goes F11 fullscreen.

[Release notes 0.2.24](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.24)

### In 0.2.23

**A maximized window drags into layouts, and the layout pictures are one size** (#151 #152, PR #153).

- Dragging a maximized window by its title bar (Discord, any app) now gets the
  snap assistant, the edges and Ctrl-drag, also on another screen, and drops
  into the tile you pick. Before, Nero ignored the drag.
- The layout pictures in the snap assistant, the window menu and the tray are
  one 16:9 size on every screen (142x80 and 64x36), no longer tall on a turned
  (portrait) screen or wider on a 7" one.

[Release notes 0.2.23](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.23)

### In 0.2.22

**The taskbar stays visible, and a drag stops once at the screen below** (#147 #148, PR #149).

- A window saved full screen comes back maximized at login, so it no longer
  hides the taskbar on its screen. `nero taskbar setup` also turns Dash to
  Panel's auto-hide off.
- Dragging a window down from the screen above stops once at the top of the
  screen below, so you can drop it there full screen. Pull back up and push
  again to go through.
- The snap assistant opens from a 10 px band in the middle of the top edge
  (was 54 px) and closes when the drag leaves for another screen.

[Release notes 0.2.22](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.22)

### In 0.2.21

**A cleanup of the GNOME-side JavaScript** (#144, PR #145). No new features.

- An unreadable autostart entry is skipped with a log line (nero-layout), an
  unreadable saved-layouts list counts as none (Nero Tiling settings), and the
  scroll-speed plugin folder is created without hiding errors other than
  "already exists" (nero-workspaces).
- Bare `true`/`false` arguments are named in the code, and the few places that
  deliberately ignore an error say why.

[Release notes 0.2.21](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.21)

### In 0.2.20

**Fixes for the notes and for dragging** (#136, PR #137; #138 #139, PR #140; #141, PR #142).

- **nero-notes:** a new note opens whole on the screen nearest the pointer
  (from a bottom-bar eye it opened half off the screen); Show right after Hide
  brings the notes back; the eye's right-click menu opens on GNOME 50 and falls
  back to a plain click on GNOME 46–48; `nero-notes new --at X,Y`.
- **nero-tiling:** dragging a fullscreen window out of fullscreen gets the snap
  assistant and tile drop again; on a turned (portrait) screen the layout
  pictures are as big as on a landscape one.

[Release notes 0.2.20](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.20)

### In 0.2.19

**Layouts per screen, and the eye where you want it** (#131, PR #132; #133, PR #134).

- **Layouts per screen:** in Edit Layouts, the screen numbers under a layout
  pick which screens offer it. Tall layouts on the vertical screens, wide ones
  on the horizontal ones; the tray, the snap assistant and the window menu show
  each screen only its own.
- **The notes eye on your screen:** with Dash to Panel the eye sits between the
  clock and the system menu, on the screen you name in nero-notes' settings
  (a connector like DP-1; empty = the main panel).

[Release notes 0.2.19](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.19)

### In 0.2.18

**Sticky notes move into Nero** (#128, PR #129).

- **nero-notes:** a new part. Sticky notes run as their own small service,
  each note its own window, encrypted on disk (the key lives in the GNOME
  keyring; `nero-notes recovery-code` prints a code to get back in if the
  keyring entry is ever lost).
- **An eye in the top bar:** left click shows or hides all notes; right click
  opens a menu to make a note, or start, stop or restart the notes service.
- **Settings:** show or hide the eye, note opacity, the service buttons and
  start at login.
- **Coming from Planner?** `nero-notes import-planner` brings your notes over.
- The notes service is built from source (`nero-notes/install.sh`); it is not
  in the `.deb` / `.rpm` yet.

[Release notes 0.2.18](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.18)

### In 0.2.17

**The top band on your main screen goes full screen** (#122, #123, PR #124;
#125, #126).

- **A band, not a line:** on the main screen, drop a window anywhere in the
  snap assistant's band at the top and it goes full screen like F11 (no bar,
  no title bar). On the other screens the very top still maximizes.
- **Right screen:** the window fills the screen under your pointer, not the
  one its middle happened to be on.
- **Help page** in nero-tiling's settings now lists the top-edge fill.
- **README:** the nested-shell test line works on GNOME 49 and newer
  (`--devkit`), and it says which parts have a settings window.

[Release notes 0.2.17](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.17)

### In 0.2.16

**nero-tiling joins Nero, and all of Nero is MIT now** (#118, #119, PR #120).

- **nero-tiling:** tile layouts per monitor, written from scratch for Nero.
  Ctrl + drag drops a window into that tile (add Alt to cover several), the
  snap assistant at the top, edge snapping, Super + right-click fill, Ctrl
  linked resize, Super + arrows, Super + R, a layout editor per screen, and a
  settings window where every feature has its own switch. It imports your
  layouts from Tiling Shell's settings once. See
  [What's in the box](#2-nero-tiling).
- **The Tiling Shell patch is gone.** nero-tiling replaces it, so Nero no
  longer changes another project's extension and holds no GPL code. Switch
  Tiling Shell off before you turn nero-tiling on.
- **Zip and packages:** nero-tiling has its own release zip and is in the
  `.deb` and `.rpm`.

[Release notes 0.2.16](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.16)

### In 0.2.15

One fix (#115, PR #116): scrolling on the taskbar switches workspaces on every
screen again.

- **Every panel:** Dash to Panel's app-icon strip took every scroll over it, so
  only a panel without app icons switched its monitor's workspace. Nero now
  gets the scroll first.
- **App icons too:** scrolling over an app icon switches that monitor's
  workspace instead of cycling the app's windows.
- **serde_json 1.0.157** in the core and the `nero` command (RUSTSEC-2026-0649,
  RUSTSEC-2026-0650).

[Release notes 0.2.15](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.15)

### In 0.2.14

One look fix (#112, PR #113): the network speeds in the `nero sysmon` panel line
now sit still.

- **Download and upload** are both right-aligned in a fixed three-character slot,
  so the readings next to them no longer shift when traffic starts or stops.
- **Idle shows `0.0`** instead of `0`, the same shape as `0.4`.
- **Even gaps:** two spaces before download, between the two speeds, and after
  upload.

[Release notes 0.2.14](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.14)

### In 0.2.13

A cleanup release (#109, PR #110): the code linter (`cargo deslopfy`) now reports
nothing in the core and the `nero` command, and nothing you use changes shape.

- **`nero taskbar undo`** now reports an unreadable system-monitor script instead
  of skipping it quietly; a script that is simply not there is still fine.
- **Core:** the free-space fit no longer takes a work-area it never read (the
  extensions may still send one, it is ignored), and a damaged line in
  `/proc/stat` is skipped instead of counting as zero.
- **Tests:** the command's tests use their own scratch folder and clean up after
  themselves, also when a test fails.

[Release notes 0.2.13](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.13)

### In 0.2.12

Two fixes from a code review (#105, PR #106):

- **`nero taskbar undo`** keeps going when one step fails (for example a deleted
  backup). Before, the rest stayed undone and the undo was stuck. A failed step
  is listed, and a second undo tries it again.
- **Layouts:** when a window's saved monitor isn't connected, the restore still
  puts back maximized, fullscreen, always-on-top and minimized. Only the move to
  that monitor is skipped.

[Release notes 0.2.12](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.12)

### In 0.2.11

**Packages.** Each release now also has a `.deb` and an `.rpm` (#102, PR #103).
They hold the `nero` command plus keep-onscreen, nero-layout and nero-workspaces
for every user, so you no longer need Rust for the command. See
[Get started](#get-started). The code is the same as in 0.2.10.

[Release notes 0.2.11](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.11)

### In 0.2.10

Twenty bug fixes from two review rounds (#95, #96, PR #97; #98, #99, PR #100).
Nothing you rely on changed. The ones you may notice:

- **`nero sysmon`** no longer doubles network speeds on bridges and VLANs, and a
  failing `nvidia-smi` falls through to the AMD card instead of showing nothing.
- **Workspaces:** a saved workspace past the configured count lands on the last
  one, and a move key without a monitor changes nothing.
- **Layouts:** a closed window is saved even while terminal and browser titles
  keep changing.
- **`apply.sh --install`** swaps the new Tiling Shell in only after the copy
  worked, so a failed copy no longer leaves a half-copied one.

[Release notes 0.2.10](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.10) ·
[0.2.9](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.9) ·
[0.2.8](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.8)

### In 0.2.5

**The drag preview follows your windows.** Hold the tiling key while you drag,
and the target now takes its columns from the windows already on screen:

- **A full-width window above or below?** The target is full width too, not one
  of your layout's columns.
- **Two half windows on top?** The space below splits right where they do.
- **Nothing placed yet?** Your layout's tiles decide, like before.
- **Portrait screens never get columns.** The target is always full width; only
  the layout's rows divide it.

[Release notes 0.2.5](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.5)

### In 0.2.2

A full code review, every finding fixed. Nothing you rely on changed. Only the
bugs are gone:

- **`nero taskbar undo` really undoes.** Dash to Panel settings, Ubuntu Dock, your
  old Argos script, the split extension: all of it goes back, even if you ran
  setup twice.
- **The drag preview never covers a window**, not even with the pointer exactly on
  a window's edge.
- **A plain drag stays plain.** No tiling key, no snap: the windows next to it are
  left alone.
- **A broken core can't lock you out.** Password prompts always open; every
  extension falls back to plain GNOME and switches off cleanly.
- **One Esc, one step** in the layout editor: the dialog first, then the editor.

[Release notes](https://github.com/LudaLunizz/Nero/releases/tag/v0.2.2)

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
dark overlay GNOME puts on every screen while a prompt is open.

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
  to fill the screen (on the main screen: the sides of the top band). Hold Ctrl
  and any window dragged across a screen's top edge, down onto it or up off it,
  stops once on that screen's top row, above the layout, where dropping it fills
  the screen; pull back and push again to go through. Without Ctrl a drag never
  stops. Side edges never stop a drag. A maximized window dragged by its title bar gets all of this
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
- **Layout editor per screen** — Tab switches monitors. Finally. Esc backs out
  one step at a time. Layouts live in the tray icon.
- **Layouts per screen** — in Edit Layouts, the screen numbers under a layout
  pick where it is offered: tall layouts on the vertical screens, wide ones on
  the horizontal ones. The tray, the snap assistant and the window menu show
  each screen only its own.
- **Keys and menus** — Super + arrows moves to the next tile (past the last one,
  the next screen); Super + R puts a screen's windows back into its layout. The
  taskbar right-click menu moves an app to another screen, or keeps it there.

Every feature has a switch in its settings window (tray icon gear), plus a Help
page with every mouse and keyboard action. On first start it imports your
layouts from Tiling Shell's settings, if you had those. Don't run both at once.

### 3. nero-layout

<p align="center">
  <img src="docs/layout.png" width="860" alt="The windows on two monitors before a log out, the saved layout.json, and the same windows back in place after the next login">
</p>

Remembers where every window is. Puts them back after login — same monitor, same
spot, same workspace, same stacking order. If an app isn't running yet, it starts
it for you after 15 seconds.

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
even a scroll speed setting because GNOME still doesn't have one.

Your monitors are independent. They should act like it.

### 5. taskbar

<p align="center">
  <img src="docs/taskbar.png" width="860" alt="The taskbar: app grid, one icon per app, the nero sysmon readings, clock; set up with nero taskbar setup">
</p>

A proper taskbar: Dash to Panel at the bottom of every monitor, one icon per app
with window previews, and a built-in system monitor showing CPU, GPU, RAM, network,
and your Claude Code usage — all updating every second from a Rust binary.

The Argos buttons can live on a different monitor than your main panel if you want
your status info out of the way. Changed your mind? `nero taskbar undo` puts back
everything setup touched.

### 6. nero-notes

Sticky notes that stay where you put them: each note is a small borderless window
with its own colour, size and spot, on one workspace or all of them, on top if you
want. Ctrl+click puts notes in a group, Ctrl+drag moves the whole group. The text
is saved while you type and encrypted on disk with a key in your GNOME keyring.
Hold Alt and turn the mouse wheel over a note to make every note more or less
see-through (the same setting as the opacity slider; the notes follow it at once).

An **eye** in the top bar, next to the clock: click it to show every note and the
board, or hide them all; it opens only once a note or the board is really open (not
on the click itself), is crossed out once neither is, stays as it is when there is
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
double-click the background for a new text card. Drag the background to pan,
Ctrl + wheel to zoom, drag a card by its bar, resize it at its corner. The eye shows
and hides it with the notes. *Settings* picks its screen (connector, e.g. `DP-3`) and
workspace (0 = the last one; with Nero Workspaces the last one of that screen); it
opens maximized there, keeps out of the taskbar, and you can still move it by its top
bar. Saved
and encrypted like the notes (`board.json`, pictures in `board/`).

*Topics*: the list at the top left keeps named boards apart (*+ New topic…*), each in
its own folder (`topics/<name>/`). Files dropped or pasted are copied in (up to
200 MB; bigger ones become a link). Every card shows the date it was made, which you
can click to correct: for a text, the date on a header line at its top (`Date:`,
`Sent:`, `Verzonden:` … as an e-mail has; set your own labels with
`"date_headers": ["…"]` in settings.json), never a date the text only mentions; for a
file, its own metadata (photo EXIF, PDF creation date), else its file times; else the
moment you pasted it. *By date* lays the board out in date order and back to your own
layout. *Finish: PDF* writes everything by date to `~/Documents/Nero topics/<name>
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

No daemon. The core needs no D-Bus (only nero-layout's optional window API uses it). Synchronous, in-process, and a Rust panic becomes a JS
exception instead of crashing your desktop. If the core is missing or broken, the
extensions fall back to what GNOME does on its own: a password
prompt still opens, a drag still drops.

The goal: every decision in Rust, JS only as the GNOME glue.

---

## Get started

**Quickest:** grab a zip from the [latest release](https://github.com/LudaLunizz/Nero/releases/latest)
(check it against `SHA256SUMS.txt`) and install it as a whole:

```sh
gnome-extensions install --force nero-layout@LudaLunizz.v0.2.24.shell-extension.zip
# log out, log back in, then:
gnome-extensions enable nero-layout@LudaLunizz
```

The `nero` command is not zipped: build it from source as below.

**As a package:** each release since 0.2.11 also has a `.deb` and an
`.rpm` (check them against `SHA256SUMS-packages.txt`). One package holds the `nero`
command and keep-onscreen, nero-tiling, nero-layout and nero-workspaces, installed for every
user in `/usr/share/gnome-shell/extensions`. It needs GNOME Shell 46 or newer
(Ubuntu 24.04, Fedora 40, or newer).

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

**From source:** you need Rust (edition 2024) with the WebAssembly target:

```sh
rustup target add wasm32-unknown-unknown
```

Then pick your parts:

<details>
<summary><b>keep-onscreen</b></summary>

```sh
./core/build.sh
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

## Testing without logging out

Try changes in a nested shell so you don't have to relog every time:

```sh
dbus-run-session -- gnome-shell --devkit --wayland    # GNOME 49 and newer
dbus-run-session -- gnome-shell --nested --wayland    # GNOME 46 to 48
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

MIT for everything — the Rust core, keep-onscreen, nero-tiling, nero-layout,
nero-workspaces, the CLI and the taskbar setup.
