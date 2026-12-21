// Nero Tiling on KDE, on KWin's own custom tiles: Meta+T edits a screen's tiles,
// Shift+drag drops a window into a tile, and dragging a tile border takes the
// windows beside it along (GNOME Nero's Ctrl-drag, layout editor and Ctrl-linked
// resize). Nero adds what KWin lacks, with GNOME Nero's logic: auto-tiling (a new
// window takes the first free tile, the other windows stay where they are), fill
// free space and retile.
import { call } from "./nero.mjs";
import { retileAssign, fillRect } from "./logic.js"; // nero-tiling's, copied in by kde/install.sh

let env = null; // kwin.mjs's env
let k = null; // kwin.mjs's helpers: rect, windows, setFrame
let cfg = null; // () => kwin.mjs's settings

// Windows tiling takes part in: normal, top-level, resizable app windows (as on GNOME).
const tileable = (w) => w.normalWindow && !w.transient && !w.skipTaskbar && w.resizeable;
const busy = (w) => w.minimized || w.maximizeMode !== 0 || w.fullScreen;
const sameOutput = (w, o) => !!w.output && w.output.name === o.name;
const onDesktop = (w, d) => w.onAllDesktops || w.desktops.some((x) => x.id === d.id);
// per-monitor desktops: each screen has its own current one
const desktopOf = (o) => env.workspace.currentDesktopForScreen(o) || env.workspace.currentDesktop;

// The leaf tiles of a screen's layout on its current desktop, in layout order.
function leaves(o) {
  const out = [];
  const walk = (t) => {
    if (t.tiles.length) t.tiles.forEach(walk);
    else out.push(t);
  };
  const root = env.workspace.rootTile(o, desktopOf(o));
  if (root) walk(root);
  return out;
}

const rects = (tiles) => tiles.map((t) => k.rect(t.absoluteGeometry));

// Frames of the other visible tileable windows on this screen and desktop.
function othersOn(o, w) {
  const d = desktopOf(o);
  return k.windows()
    .filter((x) => x !== w && !x.deleted && sameOutput(x, o) && onDesktop(x, d) && tileable(x) && !busy(x))
    .map((x) => k.rect(x.frameGeometry));
}

function untile(w) {
  if (w.tile) w.tile.unmanage(w);
}

export function start(e, helpers, settings) {
  env = e;
  k = helpers;
  cfg = settings;
}

export function stop() {
  env = null;
}

// A new window goes into the first tile no other window covers; none free: it
// stays where KDE put it.
export function added(w) {
  if (!cfg().autoTile || !tileable(w) || busy(w) || w.tile || !w.output) return;
  const tiles = leaves(w.output);
  if (!tiles.length) return;
  const free = call("freeTiles", rects(tiles), othersOn(w.output, w));
  if (free.length) tiles[free[0]].manage(w);
}

// The active window grows into the empty space around it, up to other windows or
// the screen edge (GNOME Nero: Super + right-click).
export function fill() {
  const w = env.workspace.activeWindow;
  if (!w || !tileable(w) || busy(w) || !w.output) return;
  // KWin's tile padding insets every tile on each side: 2 * padding between tiles,
  // padding to the screen edge; fill keeps the same gaps
  const root = env.workspace.rootTile(w.output, desktopOf(w.output));
  const pad = Number(root && root.padding) || 0;
  const r = fillRect(k.rect(w.frameGeometry), othersOn(w.output, w),
    k.rect(env.workspace.clientArea(env.areas.maximize, w)), 2 * pad, 0);
  if (!(r.width > 0 && r.height > 0)) return;
  untile(w);
  k.setFrame(w, r);
}

// Every window on the screen under the pointer (its current desktop) goes back
// into a tile of that screen's layout, the top one first.
export function retile() {
  const o = env.workspace.screenAt(env.workspace.cursorPos);
  if (!o) return;
  const tiles = leaves(o);
  if (!tiles.length) return;
  const d = desktopOf(o);
  const wins = env.workspace.stackingOrder
    .filter((w) => !w.deleted && sameOutput(w, o) && onDesktop(w, d) && !w.minimized && tileable(w) && !w.fullScreen)
    .reverse();
  retileAssign(rects(tiles), wins.map((w) => k.rect(w.frameGeometry))).forEach((i, n) => {
    if (i < 0) return;
    const w = wins[n];
    if (w.maximizeMode !== 0) w.setMaximize(false, false);
    tiles[i].manage(w);
  });
}
