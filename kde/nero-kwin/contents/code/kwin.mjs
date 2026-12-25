// Nero on KDE: the glue between KWin and Nero's logic. main.qml calls start()
// with KWin's objects; the decisions are in plain modules (nero.mjs = the core
// functions, edgehold.mjs), so this file only reads what KWin shows and does
// what the logic answers.
import { call } from "./nero.mjs";
import { holdBegin, holdStep } from "./edgehold.mjs";
import * as layout from "./layout.mjs";
import * as tiling from "./tiling.mjs";

// KDE's password prompts, by resourceClass (Wayland app id or X11 class,
// lowercase): polkit, KWallet / ksecretd, GnuPG pinentry, ssh askpass.
const PROMPTS = new Set([
  "org.kde.polkit-kde-authentication-agent-1", "polkit-kde-authentication-agent-1",
  "org.kde.ksecretd", "ksecretd", "org.kde.kwalletd6", "kwalletd6",
  "org.gnupg.pinentry-qt", "pinentry-qt", "pinentry-qt5",
  "org.kde.ksshaskpass", "ksshaskpass",
]);

let env = null; // {workspace, config, dbus, timer, log, qrect, preview, areas}
let cfg = null;
let drag = null; // {w, d: hold state, shut, start: frame}
let dim = "on"; // "off": we unloaded KWin's dimscreen effect; "asking": is it loaded?
const watched = new Map(); // window -> [[signal, handler]]

// A plain copy: QML value types (rect, point) are live references.
const rect = (r) => ({ x: r.x, y: r.y, width: r.width, height: r.height });
const point = (p) => ({ x: p.x, y: p.y });
// Set a window's frame: KWin's rect type only takes a Qt rect (Qt.rect), not a plain object.
const setFrame = (w, r) => { w.frameGeometry = env.qrect(r.x, r.y, r.width, r.height); };

// Every window KWin manages: Workspace.windows is a QML list, copied to an array.
function windows() {
  const list = env.workspace.windows, out = [];
  for (let i = 0; i < list.length; i++) out.push(list[i]);
  return out;
}

function readConfig() {
  const c = env.config;
  cfg = {
    keepOnScreen: !!c("KeepOnScreen", true),
    promptScreen: String(c("PromptScreen", "") || "").trim(),
    promptDim: !!c("PromptDim", true),
    topHold: !!c("TopEdgeHold", true),
    resist: Number(c("HoldResist", 100)),
    autoTile: !!c("AutoTile", true),
  };
}

const windowType = (w) => (w.normalWindow ? "NORMAL" : w.dialog ? (w.modal ? "MODAL_DIALOG" : "DIALOG") : "");

// keep-onscreen: on KDE windowAdded comes after the first frame (Wayland) or
// after manage() placed it (XWayland), the same moment as GNOME's first-frame.
function fit(w) {
  const r = call("koFit", {
    windowType: windowType(w),
    monitor: w.output ? 0 : -1,
    frame: rect(w.frameGeometry),
    workArea: rect(env.workspace.clientArea(env.areas.maximize, w)),
    maximized: w.maximizeMode !== 0,
    fullscreen: w.fullScreen,
  });
  if (r) setFrame(w, r);
}

const isPrompt = (w) => PROMPTS.has(String(w.resourceClass).toLowerCase());

// A password prompt goes to the chosen screen, centred in its work area.
function placePrompt(w) {
  if (!cfg.promptScreen || !isPrompt(w)) return;
  const out = env.workspace.screens.find((o) => o.name === cfg.promptScreen);
  if (!out) return; // not connected now: KDE places it as usual
  if (w.output !== out) env.workspace.sendClientToScreen(w, out);
  const a = env.workspace.clientArea(env.areas.maximize, w), f = w.frameGeometry;
  const width = Math.min(f.width, a.width), height = Math.min(f.height, a.height);
  setFrame(w, { x: Math.round(a.x + (a.width - width) / 2), y: Math.round(a.y + (a.height - height) / 2), width: width, height: height });
}

function on(w, signal, fn) {
  signal.connect(fn);
  watched.get(w).push([signal, fn]);
}

// Held on a top edge going up while shut: the drop fills the screen below.
const shutTop = (dr) => dr.shut && dr.d.edge && dr.d.edge.from === "below";

// The work area of the screen whose top row is edge e.
function lowerArea(e) {
  const out = env.workspace.screens.find((o) => o.geometry.y === e.y && o.geometry.x < e.x2 && o.geometry.x + o.geometry.width > e.x1);
  return out ? rect(env.workspace.clientArea(env.areas.maximize, out, env.workspace.currentDesktop)) : null;
}

function watch(w) {
  if (watched.has(w) || !(w.normalWindow || w.dialog)) return;
  watched.set(w, []);
  on(w, w.interactiveMoveResizeStarted, () => {
    drag = w.move && cfg.topHold ? { w: w, d: holdBegin(env.workspace.screens.map((o) => rect(o.geometry)), rect(w.frameGeometry)), shut: false, start: rect(w.frameGeometry) } : null;
  });
  // The window is not held during the drag: on Wayland KWin puts it back under
  // the pointer on every commit of the app (XdgToplevelWindow::handleRoleCommit),
  // so a held window flickers between screens. KWin's own edge barrier pauses the
  // pointer; Nero shows where the window lands (env.preview) and puts it there on drop.
  on(w, w.interactiveMoveResizeStepped, (g) => {
    if (!drag || drag.w !== w) return;
    const r = holdStep(drag.d, rect(g), point(env.workspace.cursorPos), { shut: drag.shut, bar: null, resist: cfg.resist });
    const show = r && (shutTop(drag) ? lowerArea(drag.d.edge) : r);
    if (show) env.preview.show(show);
    else if (drag.outline) env.preview.hide();
    drag.outline = !!show;
  });
  on(w, w.interactiveMoveResizeFinished, () => {
    if (!drag || drag.w !== w) return;
    const d = drag.d, fill = shutTop(drag), start = drag.start;
    if (drag.outline) env.preview.hide();
    drag = null;
    // Escape: KWin put the window back where the drag started, so it stays there
    // (one that was in a tile gets its frame back later, but its tile at once)
    const f = w.frameGeometry;
    if (!d.rect || w.tile || (f.x === start.x && f.y === start.y && f.width === start.width && f.height === start.height)) return;
    setFrame(w, d.rect);
    // a shut drag held on the top row fills the screen (GNOME's Ctrl-drag, user 18 Dec)
    if (fill && w.maximizable) w.setMaximize(true, true);
  });
}

function added(w) {
  try {
    if (cfg.keepOnScreen) fit(w);
    placePrompt(w);
  } catch (e) {
    env.log(`nero: new window ${w.resourceClass}: ${e}`);
  }
  watch(w);
  layout.added(w);
  // a prompt keeps the place placePrompt or KDE gave it
  if (!layout.restoring() && !isPrompt(w)) tryLog("auto-tiling", () => tiling.added(w));
}

function tryLog(what, fn) {
  try {
    fn();
  } catch (e) {
    env.log(`nero: ${what}: ${e}`);
  }
}

function removed(w) {
  watched.delete(w); // its signals go with it
  if (drag && drag.w === w) drag = null;
  layout.removed(w);
}

// Off unloads KWin's dimscreen effect only if it is loaded, and on loads only what
// Nero unloaded: a user who switched it off in KDE keeps it off.
function setDim(want) {
  const effect = (method, done) => env.dbus("org.kde.KWin", "/Effects", "org.kde.kwin.Effects", method, ["dimscreen"], done);
  if (!want && dim === "on") {
    dim = "asking";
    effect("isEffectLoaded", (r) => {
      if (dim !== "asking") return; // switched on again meanwhile
      if (r && r[0]) { effect("unloadEffect"); dim = "off"; }
      else dim = "on";
    });
  } else if (want && dim !== "on") {
    if (dim === "off") effect("loadEffect");
    dim = "on";
  }
}

export function start(e) {
  env = e;
  readConfig();
  windows().forEach(watch);
  env.workspace.windowAdded.connect(added);
  env.workspace.windowRemoved.connect(removed);
  setDim(cfg.promptDim);
  // at login the scripts start before KWin has loaded its effects: ask once more
  const mine = env;
  env.timer(10000, false, () => { if (env === mine) setDim(cfg.promptDim); });
  const helpers = { rect: rect, windows: windows, setFrame: setFrame };
  layout.start(env, helpers);
  tiling.start(env, helpers, () => cfg);
  env.log(`nero: started, screens ${env.workspace.screens.map((o) => o.name).join(" ")}`);
}

export function stop() {
  if (!env) return;
  layout.stop();
  tiling.stop();
  env.workspace.windowAdded.disconnect(added);
  env.workspace.windowRemoved.disconnect(removed);
  for (const list of watched.values())
    for (const [signal, fn] of list) {
      try { signal.disconnect(fn); } catch (err) { /* the window is already gone */ }
    }
  watched.clear();
  setDim(true);
  drag = null;
  env = null;
}

export function reconfigure() {
  readConfig();
  setDim(cfg.promptDim);
  layout.reconfigure();
}

// The "Nero: shut the top edge" shortcut, tapped during a drag: KDE's stand-in
// for holding Ctrl on GNOME (a script cannot see modifiers). Taps toggle.
// The "Nero: fill free space" and "Nero: retile the screen" shortcuts.
export const fill = () => tryLog("fill free space", tiling.fill);
export const retile = () => tryLog("retile", tiling.retile);

export function shutKey() {
  if (drag) drag.shut = !drag.shut;
}
